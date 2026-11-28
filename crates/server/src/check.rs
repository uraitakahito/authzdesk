//! 判定の決まり: 区分がその使い手のか・背圧（受け入れの件数と、OpenFGA に同時に訊く件数）・要求ごとの締め切り。
//!
//! - 受け入れ: 一括は件数で数え、上限を越えれば待たずに断る（[`Refusal::Overloaded`]）。
//! - OpenFGA の枠: 同時に訊く件数で数える（一括は件数ぶんを 1 度に取る）。空くまで待つが、締め切りの内だけ。
//! - 締め切り: 受けてから（枠の待ちと OpenFGA の答えの待ちの両方を含む）。枠の待ちで尽きれば Overloaded、
//!   OpenFGA の答えの待ちで尽きれば [`Refusal::Unavailable`]。使い手の時間切れ（2 秒）より短くする。
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;
use tokio::time::Instant;

use crate::decider::{Answer, Decider, Question};

/// 受け入れの件数の上限の既定。
pub const MAX_INFLIGHT: u32 = 256;
/// OpenFGA に同時に訊く件数の上限の既定（一括の 50 件より大きくする。小さいと一括が入れない）。
pub const OPENFGA_CONCURRENCY: u32 = 100;
/// 要求ごとの締め切りの既定（受けてから）。
pub const DEADLINE: Duration = Duration::from_millis(1500);

/// 背圧と締め切りの設定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_inflight: u32,
    pub openfga_concurrency: u32,
    pub deadline: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_inflight: MAX_INFLIGHT,
            openfga_concurrency: OPENFGA_CONCURRENCY,
            deadline: DEADLINE,
        }
    }
}

/// 問い 1 つの結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Allowed(bool),
    /// 資格の使い手のでない区分。
    ForeignArea,
    /// OpenFGA が、この問いに答えなかった。
    Unavailable,
}

/// 問いの全体を断る訳（503）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// 混んでいる（受け入れの上限を越えた・OpenFGA の枠を締め切りまでに取れなかった）。
    Overloaded,
    /// OpenFGA に届かない・締め切りまでに答えが来ない。
    Unavailable,
}

/// 判定の係。
#[derive(Clone)]
pub struct Checker {
    decider: Arc<dyn Decider>,
    admission: Arc<Semaphore>,
    openfga: Arc<Semaphore>,
    limits: Limits,
}

impl std::fmt::Debug for Checker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checker")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl Checker {
    /// 背圧と締め切りの設定。
    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn new(decider: Arc<dyn Decider>, limits: Limits) -> Self {
        Self {
            decider,
            admission: Arc::new(Semaphore::new(limits.max_inflight as usize)),
            openfga: Arc::new(Semaphore::new(limits.openfga_concurrency as usize)),
            limits,
        }
    }

    /// 人の画面の問い（サインインした人が、どの区分を管理するか）に答える。使い手の資格に依らないので、区分の使い手で
    /// 分けない。受け入れの件数・OpenFGA の枠・締め切りは、判定の API と同じ物を使う。問いは 50 件までにして渡す。
    pub async fn decide_for_person(
        &self,
        questions: &[Question],
        deadline: Instant,
    ) -> Result<Vec<Outcome>, Refusal> {
        let count = u32::try_from(questions.len()).map_err(|_| Refusal::Overloaded)?;
        let _admitted = self
            .admission
            .clone()
            .try_acquire_many_owned(count)
            .map_err(|_| Refusal::Overloaded)?;
        if questions.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .ask(questions, deadline, true)
            .await?
            .into_iter()
            .map(Outcome::from)
            .collect())
    }

    /// 使い手 `app` の問いに答える。答えは問いと同じ順。
    /// 締め切り（[`Limits::deadline`]）は、要求を受けた所（資格の層）で決めて渡す（資格を引く待ちも含める）。
    /// `batch` は一括の道から来た問いか（件数に依らず、OpenFGA の一括の道で訊く）。
    pub async fn decide(
        &self,
        app: &str,
        questions: &[Question],
        deadline: Instant,
        batch: bool,
    ) -> Result<Vec<Outcome>, Refusal> {
        let count = u32::try_from(questions.len()).map_err(|_| Refusal::Overloaded)?;
        // 受け入れ: 待たない。
        let _admitted = self
            .admission
            .clone()
            .try_acquire_many_owned(count)
            .map_err(|_| Refusal::Overloaded)?;

        // よその使い手の区分は、OpenFGA に訊かない。
        let mine: Vec<usize> = (0..questions.len())
            .filter(|&i| authzdesk_core::area::app_of(&questions[i].area) == Some(app))
            .collect();
        // castlist から役割を引いて渡すのは、柵の使い手を足す時（まだ支えていない）。誰が訊いているかを、要求ごとに 1 行残す。
        let actors = mine
            .iter()
            .filter(|&&i| questions[i].subject.starts_with("actor:"))
            .count();
        if actors > 0 {
            tracing::info!(
                app,
                actors,
                "actor の問い（役割はまだ渡さないので false になる）"
            );
        }
        let mut outcomes = vec![Outcome::ForeignArea; questions.len()];
        if mine.is_empty() {
            return Ok(outcomes);
        }
        let asked: Vec<Question> = mine.iter().map(|&i| questions[i].clone()).collect();

        let answers = self.ask(&asked, deadline, batch).await?;
        for (&i, answer) in mine.iter().zip(answers) {
            outcomes[i] = Outcome::from(answer);
        }
        Ok(outcomes)
    }

    /// OpenFGA に訊く（枠を件数ぶん取り、締め切りの内だけ待つ）。答えは問いと同じ順・同じ数。
    async fn ask(
        &self,
        asked: &[Question],
        deadline: Instant,
        batch: bool,
    ) -> Result<Vec<Answer>, Refusal> {
        // OpenFGA の枠: 件数ぶんを 1 度に取る。締め切りの内だけ待つ。
        let need = u32::try_from(asked.len()).map_err(|_| Refusal::Overloaded)?;
        let _slot =
            tokio::time::timeout_at(deadline, self.openfga.clone().acquire_many_owned(need))
                .await
                .map_err(|_| Refusal::Overloaded)?
                .map_err(|_| Refusal::Unavailable)?;

        let answers = tokio::time::timeout_at(deadline, self.decider.decide(asked, batch))
            .await
            .map_err(|_| Refusal::Unavailable)?
            .map_err(|e| {
                tracing::warn!(code = %e.code, error = %e.message, "OpenFGA に届かない");
                Refusal::Unavailable
            })?;
        if answers.len() != asked.len() {
            tracing::warn!(
                want = asked.len(),
                got = answers.len(),
                "OpenFGA の答えの数が問いと合わない"
            );
            return Err(Refusal::Unavailable);
        }
        Ok(answers)
    }
}

impl From<Answer> for Outcome {
    fn from(answer: Answer) -> Self {
        match answer {
            Answer::Allowed(allowed) => Outcome::Allowed(allowed),
            Answer::Unavailable => Outcome::Unavailable,
        }
    }
}
