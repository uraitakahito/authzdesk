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

/// 照らし直しが見る「未」の行の、置いてからの長さの下限（書き込みの時間切れより長く。書いている途中の行を決めない）。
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
        }
    }

    /// 人 `by`（`user:idp/<sub>`）が、区分 `area` の `relation`（viewer・editor）を `subject` に付ける・外す。
    #[allow(clippy::unused_async)]
    pub async fn change(
        &self,
        op: Op,
        by: &str,
        area: &str,
        relation: &str,
        subject: &str,
    ) -> Result<Settled, GrantError> {
        // まだ空の実装（段 3 の試験の後に足す）。
        let _ = (&self.db, &self.decider, &self.tuples);
        let _ = (op, by, area, relation, subject);
        Err(GrantError::Unavailable("まだ無い".to_owned()))
    }

    /// 記録に「未」を置いてから OpenFGA に書き、決める（登録の命令の `manager add|remove` も、ここを通る）。
    pub async fn record_and_write(
        &self,
        op: Op,
        by: &str,
        tuple: &Tuple,
    ) -> Result<Settled, GrantError> {
        // まだ空の実装（段 3 の試験の後に足す）。
        let _ = (&self.db, &self.decider, &self.tuples);
        let _ = (op, by, tuple, Settled::Done, Settled::Unchanged);
        Err(GrantError::Unavailable("まだ無い".to_owned()))
    }

    async fn correct(&self, id: i64, op: Op, tuple: &Tuple) -> Result<(), GrantError> {
        let _ = (id, op, tuple);
        Ok(())
    }

    /// 置いてから `min_age` より長い「未」の行を、OpenFGA の tuple の在る無しで決める。決めた行の数を返す。
    pub async fn reconcile(&self, min_age: Duration) -> Result<usize, String> {
        let _ = min_age;
        Ok(0)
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
