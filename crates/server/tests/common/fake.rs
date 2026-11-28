//! 偽の判定の係（OpenFGA の代わり）と、試験の service を作る道具。
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use authzdesk::check::{Checker, Limits};
use authzdesk::db::Db;
use authzdesk::decider::{Answer, BoxFuture, Decider, Question, Unreachable};

/// 偽の判定の係。`allowed` の主体だけを許す。遅らせられ、受けた同時の件数の最大を数える。
#[derive(Default)]
pub struct Fake {
    pub allowed: Vec<String>,
    pub delay: Duration,
    pub fail: bool,
    pub now: AtomicUsize,
    pub peak: AtomicUsize,
    pub calls: AtomicUsize,
    /// 一括の道（BatchCheck）で訊かれた回数。
    pub batch_calls: AtomicUsize,
    /// 一括の答えの、この番号を unavailable にする（OpenFGA が項目の誤りを返した形）。
    pub unavailable_at: Option<usize>,
}

impl Decider for Fake {
    fn decide<'a>(
        &'a self,
        questions: &'a [Question],
        batch: bool,
    ) -> BoxFuture<'a, Result<Vec<Answer>, Unreachable>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if batch {
                self.batch_calls.fetch_add(1, Ordering::SeqCst);
            }
            let now = self.now.fetch_add(questions.len(), Ordering::SeqCst) + questions.len();
            self.peak.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(self.delay).await;
            self.now.fetch_sub(questions.len(), Ordering::SeqCst);
            if self.fail {
                return Err(Unreachable {
                    code: "Unavailable".to_owned(),
                    message: "偽: 届かない".to_owned(),
                });
            }
            Ok(questions
                .iter()
                .enumerate()
                .map(|(i, q)| {
                    if Some(i) == self.unavailable_at {
                        Answer::Unavailable
                    } else {
                        Answer::Allowed(self.allowed.contains(&q.subject))
                    }
                })
                .collect())
        })
    }
}

/// 試験の service（memory の上の DB と、偽の判定の係）。
pub async fn service(fake: Arc<Fake>, limits: Limits) -> authzdesk::Service {
    authzdesk::Service {
        db: Db::open(":memory:").await.unwrap(),
        checker: Checker::new(fake, limits),
    }
}

/// 偽の判定の係で作った Router（守りの層だけを見る試験など）。
pub async fn app() -> axum::Router {
    authzdesk::app(service(Arc::new(Fake::default()), Limits::default()).await)
}
