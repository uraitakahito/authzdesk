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

/// 使い手の名・区分の名の 1 節（英小文字・数字・-。63 字まで）。
fn segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
}

/// 組の名の節（`.` で始めない。英数字・.・_・-。123 字まで。定義の区分の名の pattern と同じ）。
fn tenant_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 123
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn db_err(e: sqlx::Error) -> RegistryError {
    RegistryError::Unavailable(e.to_string())
}

fn fga_err(e: crate::decider::Unreachable) -> RegistryError {
    RegistryError::Unavailable(format!("OpenFGA: {}: {}", e.code, e.message))
}

impl Registry {
    pub fn new(db: Db, tuples: Arc<dyn Tuples>, grants: Grants) -> Self {
        Self { db, tuples, grants }
    }

    /// 使い手を足す（`subjects` は `people`・`actors`）。
    pub async fn add_app(&self, app: &str, subjects: &str) -> Result<Added, RegistryError> {
        // まだ空の実装（段 3 の試験の後に足す）。
        let _ = (&self.db, &self.tuples, &self.grants);
        Err(RegistryError::Unavailable("まだ無い".to_owned()))
    }

    /// 組を足す（`tenant` は `<使い手>/<組>`、`groups` は `idp:<群>` を `,` で区切った字）。
    pub async fn add_tenant(&self, tenant: &str, groups: &str) -> Result<Added, RegistryError> {
        // まだ空の実装（段 3 の試験の後に足す）。
        let _ = (&self.db, &self.tuples, &self.grants);
        Err(RegistryError::Unavailable("まだ無い".to_owned()))
    }

    /// 区分を足す（`area` は `<使い手>/<組>/<区分>`）。
    pub async fn add_area(&self, area: &str) -> Result<Added, RegistryError> {
        // まだ空の実装（段 3 の試験の後に足す）。
        let _ = (&self.db, &self.tuples, &self.grants);
        Err(RegistryError::Unavailable("まだ無い".to_owned()))
    }

    /// 組の管理者を付ける・外す（記録に `cli:<by>` で残す）。
    pub async fn set_manager(
        &self,
        op: Op,
        tenant: &str,
        subject: &str,
        by: &str,
    ) -> Result<Settled, RegistryError> {
        // まだ空の実装（段 3 の試験の後に足す）。
        let _ = (&self.db, &self.tuples, &self.grants);
        Err(RegistryError::Unavailable("まだ無い".to_owned()))
    }

    /// 鍵を出す（字は返すだけで、表には hash を置く）。
    pub async fn issue_key(&self, app: &str) -> Result<String, RegistryError> {
        // まだ空の実装（段 3 の試験の後に足す）。
        let _ = (&self.db, &self.tuples, &self.grants);
        Err(RegistryError::Unavailable("まだ無い".to_owned()))
    }
}
