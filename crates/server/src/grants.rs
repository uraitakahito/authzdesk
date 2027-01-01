//! 付け外しと、その記録と、記録と OpenFGA を合わせる照らし直し。
//!
//! 1 回の付け外し: 決まりを見る → 記録に「未」の行を置く（OpenFGA に書く前）→ 書く前の在る無しを読む → 書く（消す）→
//! 「済み」（前から在った・無かったなら「変化無し」）にする。OpenFGA に届かなければ「未」のまま残し、照らし直しが決める。
//! 同じ tuple の付け外しは 1 本ずつ（記録の「未」の部分の一意の index。server も命令も同じ道）。
//!
//! 決まりを見る順は、`can_manage` → 関係 → 主体の種類 → 区分の登録（管理していない人に、区分の在る無しを漏らさない）。
//! 付け外しの HTTP の道は画面（ui.rs。人のサインインの後ろ）に在る。
//! 命令（crates/cli）は、管理者の付け外し（manager add|remove）で [`Grants::record_and_write`] を呼ぶ。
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
        // 0. 区分の名の形（定義と同じ形。区分の在る無しは漏らさない）。形の違う名を OpenFGA に送ると、問いの誤りが
        //    「届かない」（送り直せ）に化けるので、先に断る。
        if !authzdesk_core::area::valid(area) {
            return Err(GrantError::Invalid(format!("区分の名の形が違う: {area}")));
        }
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
        let before = match self.exists(tuple).await {
            Ok(b) => b,
            Err(e) => return Err(self.failed(id, op, tuple, None, e).await),
        };
        let changes = match op {
            Op::Grant => !before,
            Op::Revoke => before,
        };
        if changes && let Err(e) = self.write(op, tuple).await {
            return Err(self.failed(id, op, tuple, Some(changes), e).await);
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
            self.correct(id, op, tuple, Some(changes)).await?;
        }
        Ok(settled)
    }

    /// tuple の在る無しを、時間切れを付けて読む。
    async fn exists(&self, tuple: &Tuple) -> Result<bool, String> {
        match tokio::time::timeout(self.tuple_timeout, self.tuples.exists(tuple)).await {
            Ok(Ok(b)) => Ok(b),
            Ok(Err(e)) => Err(format!("{}: {}", e.code, e.message)),
            Err(_) => Err(format!(
                "DeadlineExceeded: {} 秒で読めない",
                self.tuple_timeout.as_secs_f32()
            )),
        }
    }

    /// tuple を、時間切れを付けて書く・消す。
    async fn write(&self, op: Op, tuple: &Tuple) -> Result<(), String> {
        let call = async {
            match op {
                Op::Grant => self.tuples.write(tuple).await,
                Op::Revoke => self.tuples.delete(tuple).await,
            }
        };
        match tokio::time::timeout(self.tuple_timeout, call).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(format!("{}: {}", e.code, e.message)),
            Err(_) => Err(format!(
                "DeadlineExceeded: {} 秒で書けない",
                self.tuple_timeout.as_secs_f32()
            )),
        }
    }

    /// 読み書きが誤った時: 行がまだ「未」なら、そのまま残す（照らし直しが決める）。照らしが先に決めていれば、
    /// 照らしはもう見ないので、ここで読み直して直してから誤りを返す。
    async fn failed(
        &self,
        id: i64,
        op: Op,
        tuple: &Tuple,
        changes: Option<bool>,
        error: String,
    ) -> GrantError {
        tracing::warn!(id, error = %error, "付け外しを OpenFGA に書けない");
        if let Ok(Some(row)) = self.db.log_row(id).await
            && row.state != "pending"
            && let Err(e) = self.correct(id, op, tuple, changes).await
        {
            tracing::warn!(id, error = ?e, "照らしが先に決めた行を、直せなかった");
        }
        GrantError::Unavailable(error)
    }

    /// 照らしが先に決めた行を、OpenFGA の今の在る無しで直す。`changes` は、書く前に読んだ「変える要があったか」
    /// （分かっていれば、要が無かった時は「変化無し」にする）。
    async fn correct(
        &self,
        id: i64,
        op: Op,
        tuple: &Tuple,
        changes: Option<bool>,
    ) -> Result<(), GrantError> {
        let now = self.exists(tuple).await.map_err(GrantError::Unavailable)?;
        let state = match (op, now, changes) {
            (Op::Grant, true, Some(false)) | (Op::Revoke, false, Some(false)) => "unchanged",
            (Op::Grant, true, _) | (Op::Revoke, false, _) => "done",
            _ => "abandoned",
        };
        tracing::warn!(id, state, "照らしが先に決めた行を、書いた側が直した");
        self.db
            .correct(
                id,
                state,
                "照らしが先に決めた後に、書いた側が読み直して直した",
            )
            .await
            .map_err(|e| GrantError::Unavailable(e.to_string()))
    }

    /// 置いてから `min_age` より長い「未」の行を、OpenFGA の tuple の在る無しで決める。決めた行の数を返す。
    /// 読めない行は記録に出して次の行に進む（その行は「未」のまま）。OpenFGA に届かない時だけ、回しを止める。
    pub async fn reconcile(&self, min_age: Duration) -> Result<usize, String> {
        let before = time::OffsetDateTime::now_utc()
            - time::Duration::try_from(min_age).map_err(|e| e.to_string())?;
        let rows = self
            .db
            .stale_pending(&crate::db::stamp(before))
            .await
            .map_err(|e| e.to_string())?;
        let mut settled = 0;
        let mut skipped = 0;
        for row in rows {
            let tuple = Tuple {
                subject: row.subject.clone(),
                relation: row.relation.clone(),
                object: row.object.clone(),
            };
            let exists = match self.exists(&tuple).await {
                Ok(b) => b,
                Err(e) if e.starts_with("Unavailable") || e.starts_with("DeadlineExceeded") => {
                    return Err(format!(
                        "OpenFGA に届かない（{settled} 行を決め、残りは次の回）: {e}"
                    ));
                }
                Err(e) => {
                    tracing::warn!(id = row.id, error = %e, "照らし直しで読めない行（未のまま。次の行へ）");
                    skipped += 1;
                    continue;
                }
            };
            let state = match (row.op.as_str(), exists) {
                ("grant", true) | ("revoke", false) => "done",
                _ => "abandoned",
            };
            if self
                .db
                .settle(
                    row.id,
                    state,
                    Some("照らし直しで、在る無しから決めた（書いたかは分からない）"),
                )
                .await
                .map_err(|e| e.to_string())?
            {
                tracing::info!(id = row.id, state, "照らし直しで決めた");
                settled += 1;
            }
        }
        if skipped > 0 {
            tracing::warn!(settled, skipped, "照らし直しで決められなかった行がある");
        }
        Ok(settled)
    }
}

impl std::fmt::Display for GrantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GrantError::NotManager => f.write_str("その区分を管理していない"),
            GrantError::Invalid(why) | GrantError::Unavailable(why) => f.write_str(why),
            GrantError::NoSuchArea => f.write_str("区分が登録に無い"),
            GrantError::Busy => {
                f.write_str("同じ tuple の付け外しが途中（少し待ってから送り直す）")
            }
        }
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
