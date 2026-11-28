//! IdP の群の人（Cognito の `ListUsersInGroup`）。区分の画面が、人を選ぶ一覧と「群に居ない」の印に使い、
//! 付ける前に相手が組の群に居るかを確かめるのにも使う。任意の人を引く口は出さない。
//!
//! 手元の IdP（Floci）は署名を見ないので、署名の形だけの `Authorization`（[`FAKE_SIGV4`]）を付けて、backchannel の
//! origin の `/` に送る。本物の IdP（IAM の役割と SigV4 の署名）は v0.1.0 に入れない。
//!
//! 初めに 1 度、`DescribeUserPool` でプールが在るかを見る（プールの id の誤りを、みなの「群に居ない」に化けさせない）。
//! IdP がその操作を持たない（`UnsupportedOperation`）時は、記録に残して確かめを飛ばす。
//! 群の人が [`MAX_PAGES`] 頁を越えたら、打ち切らずに誤りにする（打ち切った先の人が「群に居ない」に化けるため）。
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::sync::OnceCell;

/// `ListUsersInGroup` に付ける、署名の形だけの `Authorization`（Floci は署名を見ない）。
pub const FAKE_SIGV4: &str = "AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/cognito-idp/aws4_request, SignedHeaders=host, Signature=0";

/// 1 つの群で続けて引く頁の数の上限（1 頁は IdP の既定の 60 人まで）。
pub const MAX_PAGES: usize = 20;

/// 群の人 1 人。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// IdP の利用者の id（主体は `user:idp/<sub>`）。
    pub sub: String,
    /// 表示の名（IdP の `Username`）。
    pub username: String,
}

/// 群の人を引けない訳。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdpError {
    /// 群の人が [`MAX_PAGES`] 頁を越えた。
    TooMany,
    /// プールが無い（設定のプールの id の誤り）。
    NoPool,
    /// IdP に届かない・断られた（訳。記録だけに出す）。
    Unavailable(String),
}

impl std::fmt::Display for IdpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdpError::TooMany => write!(f, "群の人が {MAX_PAGES} 頁を越えた"),
            IdpError::NoPool => f.write_str("IdP にプールが無い"),
            IdpError::Unavailable(why) => f.write_str(why),
        }
    }
}

/// IdP の答え（状態と、JSON の本文と、誤りの型の名）。
struct Answer {
    ok: bool,
    kind: String,
    body: Value,
}

/// 群の人を引く係。
#[derive(Clone, Debug)]
pub struct Idp {
    endpoint: String,
    pool: String,
    http: reqwest::Client,
    /// プールを確かめ終えたか（確かめが済むか、IdP がその操作を持たないと分かれば埋まる）。
    pool_checked: Arc<OnceCell<()>>,
}

impl Idp {
    /// `backchannel` は IdP の頭（API は、その origin の `/` に送る）、`pool` はプールの id。
    pub fn new(backchannel: &str, pool: &str, http: reqwest::Client) -> Self {
        let origin = backchannel
            .find("://")
            .and_then(|at| {
                backchannel[at + 3..]
                    .find('/')
                    .map(|i| &backchannel[..at + 3 + i])
            })
            .unwrap_or(backchannel);
        Self {
            endpoint: format!("{origin}/"),
            pool: pool.to_owned(),
            http,
            pool_checked: Arc::new(OnceCell::new()),
        }
    }

    /// プールが在るかを 1 度だけ見る（無ければ、次の呼び出しでまた見る）。
    async fn check_pool(&self) -> Result<(), IdpError> {
        self.pool_checked
            .get_or_try_init(|| async {
                let answer = self
                    .call("DescribeUserPool", &json!({ "UserPoolId": self.pool }))
                    .await?;
                if answer.ok {
                    return Ok(());
                }
                if answer.kind.ends_with("UnsupportedOperation") {
                    tracing::warn!(
                        pool = %self.pool,
                        "IdP が DescribeUserPool を持たないので、プールが在るかは確かめない"
                    );
                    return Ok(());
                }
                if answer.kind.ends_with("ResourceNotFoundException") {
                    tracing::warn!(pool = %self.pool, "IdP にプールが無い（AUTHZDESK_IDP_USER_POOL_ID）");
                    return Err(IdpError::NoPool);
                }
                Err(IdpError::Unavailable(format!(
                    "IdP がプールの問いを断った（{}）",
                    answer.kind
                )))
            })
            .await
            .map(|_| ())
    }

    /// 群（`idp:` を外した名）の人をみな引く（同じ人は 1 度だけ。名の順）。IdP に無い群は、人の居ない群とする。
    pub async fn members(&self, groups: &[&str]) -> Result<Vec<Member>, IdpError> {
        self.check_pool().await?;
        let mut found: Vec<Member> = Vec::new();
        for group in groups {
            let mut next: Option<String> = None;
            for page in 0.. {
                if page == MAX_PAGES {
                    tracing::warn!(group, pages = MAX_PAGES, "群の人が多すぎる");
                    return Err(IdpError::TooMany);
                }
                let mut body = json!({ "UserPoolId": self.pool, "GroupName": group });
                if let Some(token) = &next {
                    body["NextToken"] = json!(token);
                }
                let answer = self.call("ListUsersInGroup", &body).await?;
                if !answer.ok {
                    if answer.kind.ends_with("ResourceNotFoundException") {
                        // プールは確かめてあるので、無いのは群。人の居ない群として扱い、記録に残す。
                        tracing::warn!(group, "IdP に群が無い（人の居ない群として扱う）");
                        break;
                    }
                    return Err(IdpError::Unavailable(format!(
                        "IdP が群の一覧を断った（{}: {group}）",
                        answer.kind
                    )));
                }
                for user in answer.body["Users"].as_array().into_iter().flatten() {
                    let username = user["Username"].as_str().unwrap_or("");
                    let sub = user["Attributes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|a| a["Name"] == "sub")
                        .and_then(|a| a["Value"].as_str());
                    if let Some(sub) = sub
                        && !found.iter().any(|m| m.sub == sub)
                    {
                        found.push(Member {
                            sub: sub.to_owned(),
                            username: if username.is_empty() { sub } else { username }.to_owned(),
                        });
                    }
                }
                next = answer.body["NextToken"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned);
                if next.is_none() {
                    break;
                }
            }
        }
        found.sort_by(|a, b| (&a.username, &a.sub).cmp(&(&b.username, &b.sub)));
        Ok(found)
    }

    /// Cognito の JSON の API を 1 つ呼ぶ。
    async fn call(&self, operation: &str, body: &Value) -> Result<Answer, IdpError> {
        let response = self
            .http
            .post(&self.endpoint)
            .header("content-type", "application/x-amz-json-1.1")
            .header(
                "x-amz-target",
                format!("AWSCognitoIdentityProviderService.{operation}"),
            )
            .header("authorization", FAKE_SIGV4)
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| IdpError::Unavailable(format!("IdP の {operation} に届かない: {e}")))?;
        let status = response.status();
        let body: Value = response.json().await.map_err(|e| {
            IdpError::Unavailable(format!(
                "IdP の {operation} の答えを読めない（{status}）: {e}"
            ))
        })?;
        Ok(Answer {
            ok: status.is_success(),
            kind: body["__type"].as_str().unwrap_or("").to_owned(),
            body,
        })
    }
}
