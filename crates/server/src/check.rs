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
    pub fn new(decider: Arc<dyn Decider>, limits: Limits) -> Self {
        Self {
            decider,
            admission: Arc::new(Semaphore::new(limits.max_inflight as usize)),
            openfga: Arc::new(Semaphore::new(limits.openfga_concurrency as usize)),
            limits,
        }
    }

    /// 使い手 `app` の問いに答える。答えは問いと同じ順。
    pub async fn decide(&self, app: &str, questions: &[Question]) -> Result<Vec<Outcome>, Refusal> {
        // まだ空の実装（段 2 の試験の後に足す）。
        let _ = (app, &self.decider, &self.admission, &self.openfga);
        Ok(vec![Outcome::Allowed(false); questions.len()])
}
}
