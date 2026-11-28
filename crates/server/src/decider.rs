//! 判定を訊く所。本物は OpenFGA（[`OpenFga`]）、試験は偽の物に差し替える（[`Decider`]）。
//!
//! 毎回 `HIGHER_CONSISTENCY` で訊く（R1。答えを覚えない）。一括は OpenFGA の `BatchCheck` を 1 回呼ぶ。
use std::future::Future;
use std::pin::Pin;

use openfga_client::client::{
    BatchCheckItem, BatchCheckRequest, CheckRequest, CheckRequestTupleKey, ConsistencyPreference,
    OpenFgaServiceClient, ReadAuthorizationModelRequest, ReadRequest, ReadRequestTupleKey,
    TupleKey, TupleKeyWithoutCondition, WriteRequest, WriteRequestDeletes, WriteRequestWrites,
};
use openfga_client::tonic;
use openfga_client::tonic::service::interceptor::InterceptedService;
use openfga_client::tonic::transport::Channel;

/// 問い 1 つ（主体・関係・区分の名）。主体は `user:idp/<sub>` か `actor:<UUID>`、区分の名は `area:` を付けない字。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub subject: String,
    pub relation: String,
    pub area: String,
}

/// 問い 1 つの答え。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Allowed(bool),
    /// OpenFGA が、この問いに答えなかった（一括の項目の誤り）。
    Unavailable,
}

/// OpenFGA に届かない・答えが来ない・誤りを返した（問いの全体）。`code` は gRPC の code の名（記録で分ける）。
#[derive(Debug)]
pub struct Unreachable {
    pub code: String,
    pub message: String,
}

impl Unreachable {
    fn from_status(status: &tonic::Status) -> Self {
        Self {
            code: format!("{:?}", status.code()),
            message: status.message().to_owned(),
        }
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// 判定を訊く所。答えは問いと同じ順・同じ数。`batch` は一括の道（`/api/check-batch`）から来た問いか
/// （一括は、件数に依らず OpenFGA の一括の道で訊き、項目の誤りを項目に写す）。
pub trait Decider: Send + Sync + 'static {
    fn decide<'a>(
        &'a self,
        questions: &'a [Question],
        batch: bool,
    ) -> BoxFuture<'a, Result<Vec<Answer>, Unreachable>>;
}

/// tuple 1 つ（主体・関係・物）。物は型を付けた字（`area:…`・`tenant:…`）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tuple {
    pub subject: String,
    pub relation: String,
    pub object: String,
}

/// tuple を読み書きする所（付け外しと登録と照らし直しが使う）。本物は OpenFGA、試験は偽の物。
pub trait Tuples: Send + Sync + 'static {
    /// 在るか（強い一貫で読む）。
    fn exists<'a>(&'a self, tuple: &'a Tuple) -> BoxFuture<'a, Result<bool, Unreachable>>;
    /// 書く（もう在っても誤りにしない）。
    fn write<'a>(&'a self, tuple: &'a Tuple) -> BoxFuture<'a, Result<(), Unreachable>>;
    /// 消す（もう無くても誤りにしない）。
    fn delete<'a>(&'a self, tuple: &'a Tuple) -> BoxFuture<'a, Result<(), Unreachable>>;
    /// 物（`area:…`）に付いている tuple をみな読む（強い一貫で読む。区分の画面が使う）。
    fn read_object<'a>(&'a self, object: &'a str)
    -> BoxFuture<'a, Result<Vec<Tuple>, Unreachable>>;
}

type Client = OpenFgaServiceClient<InterceptedService<Channel, Bearer>>;

/// OpenFGA につなぐ時間の上限。
pub const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// 物の tuple を読む頁の数の上限（1 頁 100 件）。
pub const READ_OBJECT_PAGES: usize = 50;
/// 起きる時に model を読む時間の上限。
pub const START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// OpenFGA の鍵を、要求ごとに `authorization: Bearer <鍵>` で付ける。鍵が無ければ付けない。
#[derive(Clone)]
pub struct Bearer(Option<tonic::metadata::MetadataValue<tonic::metadata::Ascii>>);

impl tonic::service::Interceptor for Bearer {
    fn call(
        &mut self,
        mut request: tonic::Request<()>,
    ) -> Result<tonic::Request<()>, tonic::Status> {
        if let Some(value) = &self.0 {
            request
                .metadata_mut()
                .insert("authorization", value.clone());
        }
        Ok(request)
    }
}

/// 本物の OpenFGA（gRPC）。
#[derive(Clone)]
pub struct OpenFga {
    client: Client,
    store_id: String,
    model_id: String,
}

impl std::fmt::Debug for OpenFga {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 鍵は出さない。
        f.debug_struct("OpenFga")
            .field("store_id", &self.store_id)
            .field("model_id", &self.model_id)
            .finish_non_exhaustive()
    }
}

impl OpenFga {
    /// つなぐ（つなぐのは最初の問いの時）。`token` は OpenFGA の鍵（無ければ付けない）。
    pub fn new(
        url: &str,
        store_id: &str,
        model_id: &str,
        token: Option<&str>,
    ) -> Result<Self, String> {
        let channel = Channel::from_shared(url.to_owned())
            .map_err(|e| format!("OpenFGA の URL が読めない: {e}"))?
            // つなぐのに時間の上限を付ける（口が開いたまま答えない相手で、止まり続けないため）。
            .connect_timeout(CONNECT_TIMEOUT)
            .connect_lazy();
        let bearer = match token {
            Some(token) => Some(
                format!("Bearer {token}")
                    .parse()
                    .map_err(|_| "OpenFGA の鍵に使えない字がある".to_owned())?,
            ),
            None => None,
        };
        Ok(Self {
            client: OpenFgaServiceClient::with_interceptor(channel, Bearer(bearer)),
            store_id: store_id.to_owned(),
            model_id: model_id.to_owned(),
        })
    }

    /// 起きる時に、store と model が在るかを見る（無ければ起きない）。
    /// 待つのは [`START_TIMEOUT`] まで（口が開いたまま答えない相手で、起きも止まりもしない形にしない）。
    pub async fn ensure_model(&self) -> Result<(), String> {
        let mut client = self.client.clone();
        let read = client.read_authorization_model(ReadAuthorizationModelRequest {
            store_id: self.store_id.clone(),
            id: self.model_id.clone(),
        });
        tokio::time::timeout(START_TIMEOUT, read)
            .await
            .map_err(|_| {
                format!(
                    "OpenFGA の model を {} 秒の内に読めない（store {}・model {}。口が答えない）",
                    START_TIMEOUT.as_secs(),
                    self.store_id,
                    self.model_id
                )
            })?
            .map(|_| ())
            .map_err(|e| {
                format!(
                    "OpenFGA の model を読めない（store {}・model {}）: {}",
                    self.store_id,
                    self.model_id,
                    e.message()
                )
            })
    }

    fn tuple(question: &Question) -> CheckRequestTupleKey {
        CheckRequestTupleKey {
            user: question.subject.clone(),
            relation: question.relation.clone(),
            object: format!("area:{}", question.area),
        }
    }

    async fn check(&self, question: &Question) -> Result<Vec<Answer>, Unreachable> {
        let response = self
            .client
            .clone()
            .check(CheckRequest {
                store_id: self.store_id.clone(),
                tuple_key: Some(Self::tuple(question)),
                authorization_model_id: self.model_id.clone(),
                consistency: ConsistencyPreference::HigherConsistency as i32,
                ..Default::default()
            })
            .await
            .map_err(|e| Unreachable::from_status(&e))?;
        Ok(vec![Answer::Allowed(response.into_inner().allowed)])
    }

    async fn batch_check(&self, questions: &[Question]) -> Result<Vec<Answer>, Unreachable> {
        use openfga_client::client::batch_check_single_result::CheckResult;
        // 答えは correlation_id を鍵にした map で返るので、項目の番号を入れて、番号で並べ直す。
        let checks = questions
            .iter()
            .enumerate()
            .map(|(i, q)| BatchCheckItem {
                tuple_key: Some(Self::tuple(q)),
                correlation_id: i.to_string(),
                ..Default::default()
            })
            .collect();
        let response = self
            .client
            .clone()
            .batch_check(BatchCheckRequest {
                store_id: self.store_id.clone(),
                checks,
                authorization_model_id: self.model_id.clone(),
                consistency: ConsistencyPreference::HigherConsistency as i32,
            })
            .await
            .map_err(|e| Unreachable::from_status(&e))?;
        let mut result = response.into_inner().result;
        Ok((0..questions.len())
            .map(
                |i| match result.remove(&i.to_string()).and_then(|r| r.check_result) {
                    Some(CheckResult::Allowed(allowed)) => Answer::Allowed(allowed),
                    // 項目の誤り・map に無い番号は、その項目の unavailable。
                    Some(CheckResult::Error(_)) | None => Answer::Unavailable,
                },
            )
            .collect())
    }
}

impl Decider for OpenFga {
    fn decide<'a>(
        &'a self,
        questions: &'a [Question],
        batch: bool,
    ) -> BoxFuture<'a, Result<Vec<Answer>, Unreachable>> {
        Box::pin(async move {
            match questions {
                [] => Ok(Vec::new()),
                // 1 件の check の道は、一括でない問いだけ（一括は件数に依らず一括の道で訊き、項目の誤りを項目に写す）。
                [one] if !batch => self.check(one).await,
                many => self.batch_check(many).await,
            }
        })
    }
}

impl OpenFga {
    async fn write_request(
        &self,
        writes: Option<WriteRequestWrites>,
        deletes: Option<WriteRequestDeletes>,
    ) -> Result<(), Unreachable> {
        self.client
            .clone()
            .write(WriteRequest {
                store_id: self.store_id.clone(),
                authorization_model_id: self.model_id.clone(),
                writes,
                deletes,
            })
            .await
            .map(|_| ())
            .map_err(|e| Unreachable::from_status(&e))
    }
}

impl Tuples for OpenFga {
    fn exists<'a>(&'a self, tuple: &'a Tuple) -> BoxFuture<'a, Result<bool, Unreachable>> {
        Box::pin(async move {
            let response = self
                .client
                .clone()
                .read(ReadRequest {
                    store_id: self.store_id.clone(),
                    tuple_key: Some(ReadRequestTupleKey {
                        user: tuple.subject.clone(),
                        relation: tuple.relation.clone(),
                        object: tuple.object.clone(),
                    }),
                    page_size: Some(1),
                    consistency: ConsistencyPreference::HigherConsistency as i32,
                    ..Default::default()
                })
                .await
                .map_err(|e| Unreachable::from_status(&e))?;
            Ok(!response.into_inner().tuples.is_empty())
        })
    }

    fn write<'a>(&'a self, tuple: &'a Tuple) -> BoxFuture<'a, Result<(), Unreachable>> {
        Box::pin(self.write_request(
            Some(WriteRequestWrites {
                tuple_keys: vec![TupleKey {
                    user: tuple.subject.clone(),
                    relation: tuple.relation.clone(),
                    object: tuple.object.clone(),
                    condition: None,
                }],
                on_duplicate: "ignore".to_owned(),
            }),
            None,
        ))
    }

    fn read_object<'a>(
        &'a self,
        object: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Tuple>, Unreachable>> {
        Box::pin(async move {
            // 頁（100 件）を続けて読む。区分の画面に出す数なので、上限（[`READ_OBJECT_PAGES`] 頁）で止める。
            let mut found = Vec::new();
            let mut token = String::new();
            for _ in 0..READ_OBJECT_PAGES {
                let response = self
                    .client
                    .clone()
                    .read(ReadRequest {
                        store_id: self.store_id.clone(),
                        tuple_key: Some(ReadRequestTupleKey {
                            object: object.to_owned(),
                            ..Default::default()
                        }),
                        page_size: Some(100),
                        continuation_token: token,
                        consistency: ConsistencyPreference::HigherConsistency as i32,
                    })
                    .await
                    .map_err(|e| Unreachable::from_status(&e))?
                    .into_inner();
                found.extend(response.tuples.into_iter().filter_map(|t| {
                    t.key.map(|k| Tuple {
                        subject: k.user,
                        relation: k.relation,
                        object: k.object,
                    })
                }));
                if response.continuation_token.is_empty() {
                    return Ok(found);
                }
                token = response.continuation_token;
            }
            tracing::warn!(
                object,
                pages = READ_OBJECT_PAGES,
                "物の tuple が多すぎる（続きは読まない）"
            );
            Ok(found)
        })
    }

    fn delete<'a>(&'a self, tuple: &'a Tuple) -> BoxFuture<'a, Result<(), Unreachable>> {
        Box::pin(self.write_request(
            None,
            Some(WriteRequestDeletes {
                tuple_keys: vec![TupleKeyWithoutCondition {
                    user: tuple.subject.clone(),
                    relation: tuple.relation.clone(),
                    object: tuple.object.clone(),
                }],
                on_missing: "ignore".to_owned(),
            }),
        ))
    }
}
