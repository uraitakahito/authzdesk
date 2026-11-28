//! 登録（使い手・組・区分・組の管理者・資格の鍵）。登録の命令（binary `authzdesk`）が呼ぶ。
//!
//! 組と区分は、OpenFGA に先に書き（もう在っても誤りにしない）、それから表に足す。表に在っても OpenFGA を書くので、
//! 途中で落ちた後の流し直しで、両方に在るようになる。同じ物を 2 度足しても誤りにしない。
use std::sync::Arc;

use crate::db::Db;
use crate::decider::{Tuple, Tuples};
use crate::grants::{GrantError, Grants, Op, Settled, check_subject};

/// 登録を断る訳。
#[derive(Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// 名や値の形が違う・前の登録と食い違う（命令の使い方の誤り）。
    Invalid(String),
    /// 前に要る登録が無い（使い手の無い組・組の無い区分）。
    Missing(String),
    /// 同じ tuple の付け外しが途中。
    Busy,
    /// DB か OpenFGA に届かない。
    Unavailable(String),
}

/// 登録した結果。
#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    New,
    AlreadyThere,
}

/// 登録の係。
pub struct Registry {
    db: Db,
    tuples: Arc<dyn Tuples>,
    grants: Grants,
}

/// 使い手の名・区分の名の 1 節（定義の pattern と同じ。core の 1 か所で見る）。
fn segment(s: &str) -> bool {
    authzdesk_core::area::valid_segment(s)
}

/// 組の名の節（`.` と `_` で始めない。定義の区分の名の pattern と同じ）。
fn tenant_segment(s: &str) -> bool {
    authzdesk_core::area::valid_tenant_segment(s)
}

fn db_err(e: sqlx::Error) -> RegistryError {
    RegistryError::Unavailable(e.to_string())
}

fn fga_err(e: crate::decider::Unreachable) -> RegistryError {
    RegistryError::Unavailable(format!("OpenFGA: {}: {}", e.code, e.message))
}

/// OpenFGA に tuple を書く（時間切れを付ける。付け外しと同じ長さ）。
async fn write_tuple(tuples: &dyn Tuples, tuple: &Tuple) -> Result<(), RegistryError> {
    tokio::time::timeout(crate::grants::TUPLE_TIMEOUT, tuples.write(tuple))
        .await
        .map_err(|_| {
            RegistryError::Unavailable(format!(
                "OpenFGA: {} 秒で書けない",
                crate::grants::TUPLE_TIMEOUT.as_secs()
            ))
        })?
        .map_err(fga_err)
}

impl Registry {
    pub fn new(db: Db, tuples: Arc<dyn Tuples>, grants: Grants) -> Self {
        Self { db, tuples, grants }
    }

    /// 使い手を足す（`subjects` は `people`・`actors`）。
    pub async fn add_app(&self, app: &str, subjects: &str) -> Result<Added, RegistryError> {
        if !segment(app) {
            return Err(RegistryError::Invalid(format!(
                "使い手の名の形が違う（英小文字・数字・-）: {app}"
            )));
        }
        if !["people", "actors"].contains(&subjects) {
            return Err(RegistryError::Invalid(format!(
                "--subjects は people か actors: {subjects}"
            )));
        }
        match self.db.add_app(app, subjects).await.map_err(db_err)? {
            None => Ok(Added::New),
            Some(have) if have == subjects => Ok(Added::AlreadyThere),
            Some(have) => Err(RegistryError::Invalid(format!(
                "使い手 {app} は、もう --subjects {have} で在る"
            ))),
        }
    }

    /// 組を足す（`tenant` は `<使い手>/<組>`、`groups` は `idp:<群>` を `,` で区切った字）。
    pub async fn add_tenant(&self, tenant: &str, groups: &str) -> Result<Added, RegistryError> {
        let Some((app, name)) = tenant.split_once('/') else {
            return Err(RegistryError::Invalid(format!(
                "組の名は <使い手>/<組>: {tenant}"
            )));
        };
        if !segment(app) || !tenant_segment(name) {
            return Err(RegistryError::Invalid(format!(
                "組の名の形が違う: {tenant}"
            )));
        }
        let groups_ok = !groups.is_empty()
            && groups.split(',').all(|g| {
                g.strip_prefix("idp:").is_some_and(|n| {
                    !n.is_empty()
                        && n.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                })
            });
        if !groups_ok {
            return Err(RegistryError::Invalid(format!(
                "--groups は idp:<群>（, で区切る）: {groups}"
            )));
        }
        if self.db.app_subjects(app).await.map_err(db_err)?.is_none() {
            return Err(RegistryError::Missing(format!(
                "使い手 {app} が無い（先に app add）"
            )));
        }
        if let Some(have) = self.db.tenant_groups(tenant).await.map_err(db_err)?
            && have != groups
        {
            return Err(RegistryError::Invalid(format!(
                "組 {tenant} は、もう --groups {have} で在る"
            )));
        }
        // OpenFGA を先に書く（表に在っても書く。流し直しで欠けを直す）。
        write_tuple(
            self.tuples.as_ref(),
            &Tuple {
                subject: format!("app:{app}"),
                relation: "app".to_owned(),
                object: format!("tenant:{tenant}"),
            },
        )
        .await?;
        match self
            .db
            .add_tenant(tenant, app, groups)
            .await
            .map_err(db_err)?
        {
            None => Ok(Added::New),
            Some(_) => Ok(Added::AlreadyThere),
        }
    }

    /// 区分を足す（`area` は `<使い手>/<組>/<区分>`）。
    pub async fn add_area(&self, area: &str) -> Result<Added, RegistryError> {
        let parts: Vec<&str> = area.split('/').collect();
        let [app, name, leaf] = parts.as_slice() else {
            return Err(RegistryError::Invalid(format!(
                "区分の名は <使い手>/<組>/<区分>: {area}"
            )));
        };
        if !segment(app) || !tenant_segment(name) || !segment(leaf) {
            return Err(RegistryError::Invalid(format!(
                "区分の名の形が違う: {area}"
            )));
        }
        let tenant = format!("{app}/{name}");
        if self
            .db
            .tenant_groups(&tenant)
            .await
            .map_err(db_err)?
            .is_none()
        {
            return Err(RegistryError::Missing(format!(
                "組 {tenant} が無い（先に tenant add）"
            )));
        }
        write_tuple(
            self.tuples.as_ref(),
            &Tuple {
                subject: format!("tenant:{tenant}"),
                relation: "tenant".to_owned(),
                object: format!("area:{area}"),
            },
        )
        .await?;
        if self.db.add_area(area, &tenant).await.map_err(db_err)? {
            Ok(Added::New)
        } else {
            Ok(Added::AlreadyThere)
        }
    }

    /// 組の管理者を付ける・外す（記録に `cli:<by>` で残す）。
    pub async fn set_manager(
        &self,
        op: Op,
        tenant: &str,
        subject: &str,
        by: &str,
    ) -> Result<Settled, RegistryError> {
        if by.is_empty()
            || by.len() > 63
            || !by
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(RegistryError::Invalid(format!(
                "--by の名の形が違う（英数字・.・_・-）: {by}"
            )));
        }
        let app = tenant.split_once('/').map(|(a, _)| a).unwrap_or("");
        if self
            .db
            .tenant_groups(tenant)
            .await
            .map_err(db_err)?
            .is_none()
        {
            return Err(RegistryError::Missing(format!(
                "組 {tenant} が無い（先に tenant add）"
            )));
        }
        let subjects = self
            .db
            .app_subjects(app)
            .await
            .map_err(db_err)?
            .ok_or_else(|| RegistryError::Missing(format!("使い手 {app} が無い")))?;
        check_subject(&subjects, subject).map_err(|e| match e {
            GrantError::Invalid(why) => RegistryError::Invalid(why),
            other => RegistryError::Unavailable(other.to_string()),
        })?;
        let tuple = Tuple {
            subject: subject.to_owned(),
            relation: "manager".to_owned(),
            object: format!("tenant:{tenant}"),
        };
        self.grants
            .record_and_write(op, &format!("cli:{by}"), &tuple)
            .await
            .map_err(|e| match e {
                GrantError::Busy => RegistryError::Busy,
                other => RegistryError::Unavailable(other.to_string()),
            })
    }

    /// 鍵を出す（字は返すだけで、表には hash を置く）。
    pub async fn issue_key(&self, app: &str) -> Result<String, RegistryError> {
        if self.db.app_subjects(app).await.map_err(db_err)?.is_none() {
            return Err(RegistryError::Missing(format!(
                "使い手 {app} が無い（先に app add）"
            )));
        }
        let key = authzdesk_core::credential::new_key();
        self.db
            .add_credential(app, &authzdesk_core::credential::key_hash(&key))
            .await
            .map_err(db_err)?;
        Ok(key)
    }
}
