//! IdP の群の人（Cognito の `ListUsersInGroup`）。区分の画面が、人を選ぶ一覧と「群に居ない」の印に使い、
//! 付ける前に相手が組の群に居るかを確かめるのにも使う。任意の人を引く口は出さない。
//!
//! 手元の IdP（Floci）は署名を見ないので、署名の形だけの `Authorization`（[`FAKE_SIGV4`]）を付けて、backchannel の
//! origin の `/` に送る。本物の IdP（IAM の役割と SigV4 の署名）は v0.1.0 に入れない。
use serde_json::{Value, json};

/// `ListUsersInGroup` に付ける、署名の形だけの `Authorization`（Floci は署名を見ない）。
pub const FAKE_SIGV4: &str = "AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/cognito-idp/aws4_request, SignedHeaders=host, Signature=0";

/// 1 つの群で続けて引く頁の数の上限（1 頁は IdP の既定の 60 人まで）。
const MAX_PAGES: usize = 20;

/// 群の人 1 人。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// IdP の利用者の id（主体は `user:idp/<sub>`）。
    pub sub: String,
    /// 表示の名（IdP の `Username`）。
    pub username: String,
}

/// 群の人を引く係。
#[derive(Clone, Debug)]
pub struct Idp {
    endpoint: String,
    pool: String,
    http: reqwest::Client,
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
        }
    }

    /// 群（`idp:` を外した名）の人をみな引く（同じ人は 1 度だけ。名の順）。
    pub async fn members(&self, groups: &[&str]) -> Result<Vec<Member>, String> {
        let mut found: Vec<Member> = Vec::new();
        for group in groups {
            let mut next: Option<String> = None;
            for page in 0.. {
                if page == MAX_PAGES {
                    tracing::warn!(group, "群の人が多すぎる（続きは引かない）");
                    break;
                }
                let mut body = json!({ "UserPoolId": self.pool, "GroupName": group });
                if let Some(token) = &next {
                    body["NextToken"] = json!(token);
                }
                let answer = self.call(&body).await?;
                for user in answer["Users"].as_array().into_iter().flatten() {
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
                next = answer["NextToken"]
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

    async fn call(&self, body: &Value) -> Result<Value, String> {
        let response = self
            .http
            .post(&self.endpoint)
            .header("content-type", "application/x-amz-json-1.1")
            .header(
                "x-amz-target",
                "AWSCognitoIdentityProviderService.ListUsersInGroup",
            )
            .header("authorization", FAKE_SIGV4)
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| format!("IdP の群の一覧に届かない: {e}"))?;
        let status = response.status();
        let answer: Value = response
            .json()
            .await
            .map_err(|e| format!("IdP の群の一覧の答えを読めない（{status}）: {e}"))?;
        let kind = answer["__type"].as_str().unwrap_or("");
        if !status.is_success() && kind.ends_with("ResourceNotFoundException") {
            // 無い群（か、無いプール）。人の居ない群として扱い、記録に残す。
            tracing::warn!(
                group = body["GroupName"].as_str().unwrap_or(""),
                pool = %self.pool,
                "IdP に群が無い（人の居ない群として扱う）"
            );
            return Ok(json!({ "Users": [] }));
        }
        if !status.is_success() {
            return Err(format!(
                "IdP が群の一覧を断った（{status} {kind}: {}）",
                body["GroupName"].as_str().unwrap_or("")
            ));
        }
        Ok(answer)
    }
}
