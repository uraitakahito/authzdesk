//! 付け外しと、その記録と、記録と OpenFGA を合わせる照らし直し。
//!
//! 1 回の付け外し: 決まりを見る → 記録に「未」の行を置く（OpenFGA に書く前）→ 書く前の在る無しを読む → 書く（消す）→
//! 「済み」（前から在った・無かったなら「変化無し」）にする。OpenFGA に届かなければ「未」のまま残し、照らし直しが決める。
//! 同じ tuple の付け外しは 1 本ずつ（記録の「未」の部分の一意の index。server も命令も同じ道）。
//!
//! 決まりを見る順は、`can_manage` → 関係 → 主体の種類 → 区分の登録（管理していない人に、区分の在る無しを漏らさない）。
//! 付け外しの HTTP の道は段 4（人のサインインの後ろ）で付ける。今は、この関数を試験と命令が呼ぶ。
use std::sync::Arc;
use std::time::Duration;

use crate::db::{Db, PendingError};
use crate::decider::{Answer, Decider, Question, Tuple, Tuples};

/// tuple の読み書き（OpenFGA の Read・Write）の時間切れ。
pub const TUPLE_TIMEOUT: Duration = Duration::from_secs(10);
/// 照らし直しが見る「未」の行の、置いてからの長さの下限。tuple の読み書きの時間切れ（[`TUPLE_TIMEOUT`]）より十分長く
/// する（付け外しは、読み・書き・決めるの 3 つを時間切れの内に終えるか、誤りで終わる。書いている途中の行を決めない）。
pub const RECONCILE_MIN_AGE: Duration = Duration::from_secs(30);
/// 照らし直しの間合いの既定。
pub const RECONCILE_EVERY: Duration = Duration::from_secs(60);

/// 付け外しの向き。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Grant,
    Revoke,
}

impl Op {
    fn as_str(self) -> &'static str {
        match self {
            Op::Grant => "grant",
            Op::Revoke => "revoke",
        }
    }
}

/// 付け外しの結果（記録の行の state と同じ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    /// 付けた・外した。
    Done,
    /// もう付いていた・もう無かった。
    Unchanged,
}

/// 付け外しを断る訳。
#[derive(Debug, PartialEq, Eq)]
pub enum GrantError {
    /// する人が、その区分を管理していない（403）。
    NotManager,
    /// 書いてよくない関係・主体の形（400）。訳。
    Invalid(String),
    /// 区分が登録に無い（404。表と OpenFGA が食い違った時の印）。
    NoSuchArea,
    /// 同じ tuple の付け外しが途中（409）。
    Busy,
    /// OpenFGA か表に届かない（503）。「未」の行は残り、照らし直しが決める。
    Unavailable(String),
}

/// 付け外しの係。
#[derive(Clone)]
pub struct Grants {
    db: Db,
    decider: Arc<dyn Decider>,
    tuples: Arc<dyn Tuples>,
    tuple_timeout: Duration,
}

impl std::fmt::Debug for Grants {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Grants").finish_non_exhaustive()
    }
}

/// 区分に付けてよい関係（`manager`・`tenant`・`app` は登録の命令だけが書く）。
const GRANTABLE: [&str; 2] = ["viewer", "editor"];

impl Grants {
    pub fn new(db: Db, decider: Arc<dyn Decider>, tuples: Arc<dyn Tuples>) -> Self {
        Self {
            db,
            decider,
            tuples,
            tuple_timeout: TUPLE_TIMEOUT,
        }
    }

    /// tuple の読み書きの時間切れを替える（試験が短くする）。
    #[must_use]
    pub fn with_tuple_timeout(mut self, timeout: Duration) -> Self {
        self.tuple_timeout = timeout;
        self
    }

    /// 人 `by`（`user:idp/<sub>`）が、区分 `area` の `relation`（viewer・editor）を `subject` に付ける・外す。
    pub async fn change(
        &self,
        op: Op,
        by: &str,
        area: &str,
        relation: &str,
        subject: &str,
    ) -> Result<Settled, GrantError> {
        // 1. する人が、区分を管理しているか（強い一貫）。
        let asked = [Question {
            subject: by.to_owned(),
            relation: "can_manage".to_owned(),
            area: area.to_owned(),
        }];
        match self.decider.decide(&asked, false).await {
            Ok(answers) if answers == [Answer::Allowed(true)] => {}
            Ok(answers) if answers == [Answer::Allowed(false)] => {
                return Err(GrantError::NotManager);
            }
            Ok(_) => return Err(GrantError::Unavailable("OpenFGA が答えなかった".to_owned())),
            Err(e) => {
                return Err(GrantError::Unavailable(format!(
                    "{}: {}",
                    e.code, e.message
                )));
            }
        }
        // 2. 関係。
        if !GRANTABLE.contains(&relation) {
            return Err(GrantError::Invalid(format!(
                "付け外せる関係は viewer と editor だけ（{relation}）"
            )));
        }
        // 3. 主体の種類（使い手の登録）。
        let app = authzdesk_core::area::app_of(area).unwrap_or("");
        let subjects = self
            .db
            .app_subjects(app)
            .await
            .map_err(|e| GrantError::Unavailable(e.to_string()))?
            .ok_or(GrantError::NoSuchArea)?;
        check_subject(&subjects, subject)?;
        // 4. 区分の登録。
        if !self
            .db
            .area_exists(area)
            .await
            .map_err(|e| GrantError::Unavailable(e.to_string()))?
        {
            return Err(GrantError::NoSuchArea);
        }
        let tuple = Tuple {
            subject: subject.to_owned(),
            relation: relation.to_owned(),
            object: format!("area:{area}"),
        };
        self.record_and_write(op, by, &tuple).await
    }

    /// 記録に「未」を置いてから OpenFGA に書き、決める（登録の命令の `manager add|remove` も、ここを通る）。
    pub async fn record_and_write(
        &self,
        op: Op,
        by: &str,
        tuple: &Tuple,
    ) -> Result<Settled, GrantError> {
        let id = self
            .db
            .insert_pending(
                by,
                op.as_str(),
                &tuple.subject,
                &tuple.relation,
                &tuple.object,
            )
            .await
            .map_err(|e| match e {
                PendingError::Busy => GrantError::Busy,
                PendingError::Db(e) => GrantError::Unavailable(e.to_string()),
            })?;
        let unreachable = |e: crate::decider::Unreachable| {
            tracing::warn!(id, code = %e.code, error = %e.message, "付け外しを OpenFGA に書けない（未のまま。照らし直しが決める）");
            GrantError::Unavailable(format!("{}: {}", e.code, e.message))
        };
        let before = self.tuples.exists(tuple).await.map_err(unreachable)?;
        let changes = match op {
            Op::Grant => !before,
            Op::Revoke => before,
        };
        if changes {
            match op {
                Op::Grant => self.tuples.write(tuple).await,
                Op::Revoke => self.tuples.delete(tuple).await,
            }
            .map_err(unreachable)?;
        }
        let (state, settled) = if changes {
            ("done", Settled::Done)
        } else {
            ("unchanged", Settled::Unchanged)
        };
        let set = self
            .db
            .settle(id, state, None)
            .await
            .map_err(|e| GrantError::Unavailable(e.to_string()))?;
        if !set {
            // 照らしが先に決めた（書いている途中で走った）。もう 1 度読んで、OpenFGA と合う方に直す。
            self.correct(id, op, tuple).await?;
        }
        Ok(settled)
    }

    async fn correct(&self, id: i64, op: Op, tuple: &Tuple) -> Result<(), GrantError> {
        let now = self
            .tuples
            .exists(tuple)
            .await
            .map_err(|e| GrantError::Unavailable(format!("{}: {}", e.code, e.message)))?;
        let state = match (op, now) {
            (Op::Grant, true) | (Op::Revoke, false) => "done",
            _ => "abandoned",
        };
        tracing::warn!(id, state, "照らしが先に決めた行を、書き終えた後に直した");
        self.db
            .correct(
                id,
                state,
                "照らしが先に決めた後に書き終えたので、読み直して直した",
            )
            .await
            .map_err(|e| GrantError::Unavailable(e.to_string()))
    }

    /// 置いてから `min_age` より長い「未」の行を、OpenFGA の tuple の在る無しで決める。決めた行の数を返す。
    pub async fn reconcile(&self, min_age: Duration) -> Result<usize, String> {
        let before = time::OffsetDateTime::now_utc()
            - time::Duration::try_from(min_age).map_err(|e| e.to_string())?;
        let rows = self
            .db
            .stale_pending(&crate::db::stamp(before))
            .await
            .map_err(|e| e.to_string())?;
        let mut settled = 0;
        for row in rows {
            let tuple = Tuple {
                subject: row.subject.clone(),
                relation: row.relation.clone(),
                object: row.object.clone(),
            };
            let exists = self
                .tuples
                .exists(&tuple)
                .await
                .map_err(|e| format!("{}: {}", e.code, e.message))?;
            let state = match (row.op.as_str(), exists) {
                ("grant", true) | ("revoke", false) => "done",
                _ => "abandoned",
            };
            if self
                .db
                .settle(row.id, state, Some("照らし直しで決めた"))
                .await
                .map_err(|e| e.to_string())?
            {
                tracing::info!(id = row.id, state, "照らし直しで決めた");
                settled += 1;
            }
        }
        Ok(settled)
    }
}

/// 主体の形が、使い手の主体の種類に合うか。
pub fn check_subject(subjects: &str, subject: &str) -> Result<(), GrantError> {
    let person = subject.strip_prefix("user:idp/").is_some_and(|sub| {
        !sub.is_empty()
            && sub.len() <= 255
            && sub
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._@+-".contains(&b))
    });
    let role = subject
        .strip_prefix("actor_role:")
        .and_then(|r| r.strip_suffix("#member"))
        .is_some_and(|r| {
            !r.is_empty()
                && r.len() <= 63
                && r.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    match (subjects, person, role) {
        (_, true, _) => Ok(()),
        ("actors", _, true) => Ok(()),
        ("people", _, true) => Err(GrantError::Invalid(
            "この使い手の区分には人（user:idp/…）だけを付けられる（アクターの役割は付けない）"
                .to_owned(),
        )),
        _ => Err(GrantError::Invalid(format!(
            "主体の形が違う（user:idp/<sub> か actor_role:<役割>#member）: {subject}"
        ))),
    }
}
