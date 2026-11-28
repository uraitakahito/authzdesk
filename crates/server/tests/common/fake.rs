//! 偽の判定の係（OpenFGA の代わり）と、試験の service を作る道具。
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use authzdesk::check::{Checker, Limits};
use authzdesk::db::Db;
use authzdesk::decider::{Answer, BoxFuture, Decider, Question, Unreachable};

/// 偽の判定の係。`allowed` の主体と、`allowed_on` の（主体・区分）の組だけを許す（関係は見ない）。遅らせられ、受けた同時の件数の最大を数える。
#[derive(Default)]
pub struct Fake {
    pub allowed: Vec<String>,
    pub allowed_on: Vec<(String, String)>,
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
                        Answer::Allowed(
                            self.allowed.contains(&q.subject)
                                || self
                                    .allowed_on
                                    .iter()
                                    .any(|(s, a)| *s == q.subject && *a == q.area),
                        )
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
        ui: None,
    }
}

/// 偽の判定の係で作った Router（守りの層だけを見る試験など）。
pub async fn app() -> axum::Router {
    authzdesk::app(service(Arc::new(Fake::default()), Limits::default()).await)
}

/// 偽の tuple の置き場（OpenFGA の代わり）。書き込みを遅らせ、落とし、書けたのに誤りを返す（時間切れの形）ことができる。
#[derive(Default)]
pub struct FakeTuples {
    pub set: std::sync::Mutex<std::collections::HashSet<authzdesk::decider::Tuple>>,
    pub write_delay: Duration,
    /// 書き込み（消すも）を落とす（OpenFGA には何も書かない）。
    pub fail_write: std::sync::atomic::AtomicBool,
    /// 書いた後に誤りを返す（OpenFGA には書けたのに、client が時間切れになった形）。
    pub lose_reply: std::sync::atomic::AtomicBool,
    pub writes: AtomicUsize,
    /// この tuple の在る無しを読むと、OpenFGA が問いの誤り（InvalidArgument）を返す形にする。
    pub bad_read: std::sync::Mutex<Option<authzdesk::decider::Tuple>>,
}

impl FakeTuples {
    pub fn has(&self, subject: &str, relation: &str, object: &str) -> bool {
        self.set
            .lock()
            .unwrap()
            .contains(&authzdesk::decider::Tuple {
                subject: subject.to_owned(),
                relation: relation.to_owned(),
                object: object.to_owned(),
            })
    }

    pub fn put(&self, subject: &str, relation: &str, object: &str) {
        self.set.lock().unwrap().insert(authzdesk::decider::Tuple {
            subject: subject.to_owned(),
            relation: relation.to_owned(),
            object: object.to_owned(),
        });
    }

    async fn change(
        &self,
        tuple: &authzdesk::decider::Tuple,
        add: bool,
    ) -> Result<(), Unreachable> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(self.write_delay).await;
        if self.fail_write.load(Ordering::SeqCst) {
            return Err(Unreachable {
                code: "Unavailable".to_owned(),
                message: "偽: 書けない".to_owned(),
            });
        }
        {
            let mut set = self.set.lock().unwrap();
            if add {
                set.insert(tuple.clone());
            } else {
                set.remove(tuple);
            }
        }
        if self.lose_reply.load(Ordering::SeqCst) {
            return Err(Unreachable {
                code: "DeadlineExceeded".to_owned(),
                message: "偽: 書けたが答えが来ない".to_owned(),
            });
        }
        Ok(())
    }
}

impl authzdesk::decider::Tuples for FakeTuples {
    fn exists<'a>(
        &'a self,
        tuple: &'a authzdesk::decider::Tuple,
    ) -> BoxFuture<'a, Result<bool, Unreachable>> {
        Box::pin(async move {
            if self.bad_read.lock().unwrap().as_ref() == Some(tuple) {
                return Err(Unreachable {
                    code: "InvalidArgument".to_owned(),
                    message: "偽: 読めない tuple".to_owned(),
                });
            }
            Ok(self.set.lock().unwrap().contains(tuple))
        })
    }
    fn write<'a>(
        &'a self,
        tuple: &'a authzdesk::decider::Tuple,
    ) -> BoxFuture<'a, Result<(), Unreachable>> {
        Box::pin(self.change(tuple, true))
    }
    fn delete<'a>(
        &'a self,
        tuple: &'a authzdesk::decider::Tuple,
    ) -> BoxFuture<'a, Result<(), Unreachable>> {
        Box::pin(self.change(tuple, false))
    }
    fn read_object<'a>(
        &'a self,
        object: &'a str,
    ) -> BoxFuture<'a, Result<Vec<authzdesk::decider::Tuple>, Unreachable>> {
        Box::pin(async move {
            let mut found: Vec<authzdesk::decider::Tuple> = self
                .set
                .lock()
                .unwrap()
                .iter()
                .filter(|t| t.object == object)
                .cloned()
                .collect();
            found.sort_by(|a, b| (&a.relation, &a.subject).cmp(&(&b.relation, &b.subject)));
            Ok(found)
        })
    }
}
