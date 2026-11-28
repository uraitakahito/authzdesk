//! 人のサインイン（OIDC の認可 code ＋ PKCE。public の client で、secret は持たない）。
//!
//! - discovery（`<backchannel>/.well-known/openid-configuration`）から、認可の道（ブラウザが行く。読み替えない）と、
//!   token の道・JWKS の道（server が行く。頭を backchannel に読み替える）を引く。
//! - token の確かめは access token だけ: 署名は RS256 だけ（token の頭の `alg` に従わない）・`iss` が issuer と字で同じ・
//!   期限（時計のずれは [`LEEWAY`] まで許す）・`token_use` が `access`・`client_id` が authzdesk の client・
//!   `sub` が `client_id` と違う（機械の token を断る）。
//! - JWKS は覚え、知らない `kid` の時だけ取り直す（[`JWKS_REFETCH`] に 1 度まで）。
use std::collections::HashMap;
use std::time::{Duration, Instant};

use base64::Engine as _;
use rsa::signature::Verifier as _;
use serde::Deserialize;
use serde_json::Value;
use sha2::Digest as _;
use tokio::sync::Mutex;

use crate::config::OidcSettings;

/// 期限の時計のずれの許し。
pub const LEEWAY: Duration = Duration::from_secs(60);
/// 知らない `kid` で JWKS を取り直す間合いの下限。
pub const JWKS_REFETCH: Duration = Duration::from_secs(60);

/// サインインした人。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    /// IdP の利用者の id（主体は `user:idp/<sub>`）。
    pub sub: String,
    /// 表示の名（`username`。無ければ sub）。
    pub name: String,
    /// IdP の群（`cognito:groups`）。表示と記録だけに使い、権限には使わない。
    pub groups: Vec<String>,
}

/// サインインを断る訳。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInError {
    /// token が受けられない（訳）。
    Rejected(String),
    /// IdP に届かない・答えが読めない（訳）。
    Unavailable(String),
}

impl std::fmt::Display for SignInError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignInError::Rejected(why) | SignInError::Unavailable(why) => f.write_str(why),
        }
    }
}

fn rejected(why: impl Into<String>) -> SignInError {
    SignInError::Rejected(why.into())
}

fn unavailable(why: impl Into<String>) -> SignInError {
    SignInError::Unavailable(why.into())
}

/// discovery の答え（使う欄だけ）。
#[derive(Deserialize)]
struct Discovery {
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: Option<String>,
}

/// discovery から引いた道。
#[derive(Clone)]
struct Endpoints {
    /// ブラウザが行く（読み替えない）。
    authorize: String,
    /// server が行く（backchannel に読み替えた）。
    token: String,
    jwks: String,
}

/// 覚えた JWKS。
#[derive(Default)]
struct Jwks {
    keys: HashMap<String, rsa::PublicKey>,
    loaded: bool,
    /// 知らない kid で取り直した時刻。
    refetched_at: Option<Instant>,
}

/// OIDC の係。
pub struct Oidc {
    settings: OidcSettings,
    http: reqwest::Client,
    endpoints: Mutex<Option<Endpoints>>,
    jwks: Mutex<Jwks>,
}

impl std::fmt::Debug for Oidc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Oidc")
            .field("issuer", &self.settings.issuer)
            .finish_non_exhaustive()
    }
}

/// `scheme://authority` と、その後ろ（path から）に分ける。
fn split_origin(url: &str) -> Option<(&str, &str)> {
    let after = url.find("://")? + 3;
    Some(match url[after..].find('/') {
        Some(i) => url.split_at(after + i),
        None => (url, ""),
    })
}

impl Oidc {
    pub fn new(settings: OidcSettings, http: reqwest::Client) -> Self {
        Self {
            settings,
            http,
            endpoints: Mutex::new(None),
            jwks: Mutex::new(Jwks::default()),
        }
    }

    /// discovery が返した server の行く道を、backchannel の頭に読み替える（issuer の頭なら issuer の所を、
    /// issuer と同じ origin の道なら origin を替える。別の origin の道は替えない）。container の中からは、issuer の名（host の口）が自分を指すため。
    fn backchannel_url(&self, url: &str) -> String {
        let s = &self.settings;
        if let Some(rest) = url.strip_prefix(&s.issuer)
            && (rest.is_empty() || rest.starts_with('/') || rest.starts_with('?'))
        {
            return format!("{}{rest}", s.backchannel);
        }
        // issuer と同じ origin の道だけを替える（本物の Cognito の token の道のように、別の origin に在る道は替えない）。
        match (
            split_origin(url),
            split_origin(&s.issuer),
            split_origin(&s.backchannel),
        ) {
            (Some((from, path)), Some((issuer, _)), Some((origin, _))) if from == issuer => {
                format!("{origin}{path}")
            }
            _ => url.to_owned(),
        }
    }

    /// discovery を引く（引けたら覚える。引けなければ、次の要求でまた引く）。
    async fn endpoints(&self) -> Result<Endpoints, SignInError> {
        let mut held = self.endpoints.lock().await;
        if let Some(e) = held.as_ref() {
            return Ok(e.clone());
        }
        let url = format!(
            "{}/.well-known/openid-configuration",
            self.settings.backchannel
        );
        let response = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| unavailable(format!("IdP の discovery に届かない（{url}）: {e}")))?;
        if !response.status().is_success() {
            return Err(unavailable(format!(
                "IdP の discovery が {} を返した（{url}）",
                response.status()
            )));
        }
        let d: Discovery = response
            .json()
            .await
            .map_err(|e| unavailable(format!("IdP の discovery を読めない: {e}")))?;
        let jwks = d
            .jwks_uri
            .unwrap_or_else(|| format!("{}/.well-known/jwks.json", self.settings.issuer));
        let e = Endpoints {
            authorize: d.authorization_endpoint,
            token: self.backchannel_url(&d.token_endpoint),
            jwks: self.backchannel_url(&jwks),
        };
        *held = Some(e.clone());
        Ok(e)
    }

    /// ブラウザを送る認可の道（state と PKCE の challenge を付ける）。
    pub async fn authorize_url(&self, state: &str, challenge: &str) -> Result<String, SignInError> {
        let endpoints = self.endpoints().await?;
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.settings.client_id)
            .append_pair("redirect_uri", &self.settings.redirect_uri())
            .append_pair("scope", "openid")
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256")
            .finish();
        let join = if endpoints.authorize.contains('?') {
            '&'
        } else {
            '?'
        };
        Ok(format!("{}{join}{query}", endpoints.authorize))
    }

    /// code を access token に替える。
    pub async fn exchange(&self, code: &str, verifier: &str) -> Result<String, SignInError> {
        let endpoints = self.endpoints().await?;
        let body = form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("client_id", &self.settings.client_id)
            .append_pair("code", code)
            .append_pair("redirect_uri", &self.settings.redirect_uri())
            .append_pair("code_verifier", verifier)
            .finish();
        let response = self
            .http
            .post(&endpoints.token)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|e| unavailable(format!("IdP の token の道に届かない: {e}")))?;
        let status = response.status();
        if status.is_client_error() {
            return Err(rejected(format!("IdP が code を受けなかった（{status}）")));
        }
        if !status.is_success() {
            return Err(unavailable(format!(
                "IdP の token の道が {status} を返した"
            )));
        }
        let answer: Value = response
            .json()
            .await
            .map_err(|e| unavailable(format!("IdP の token の答えを読めない: {e}")))?;
        answer["access_token"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| rejected("IdP の答えに access token が無い"))
    }

    /// JWKS を読む（RS256 の署名の鍵だけ）。
    async fn fetch_jwks(&self, url: &str) -> Result<HashMap<String, rsa::PublicKey>, SignInError> {
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| unavailable(format!("IdP の JWKS に届かない: {e}")))?;
        if !response.status().is_success() {
            return Err(unavailable(format!(
                "IdP の JWKS が {} を返した",
                response.status()
            )));
        }
        let jwks: Value = response
            .json()
            .await
            .map_err(|e| unavailable(format!("IdP の JWKS を読めない: {e}")))?;
        let mut keys = HashMap::new();
        for key in jwks["keys"].as_array().into_iter().flatten() {
            let field = |name: &str| key[name].as_str();
            if field("kty") != Some("RSA")
                || field("use").is_some_and(|u| u != "sig")
                || field("alg").is_some_and(|a| a != "RS256")
            {
                continue;
            }
            let (Some(kid), Some(n), Some(e)) = (field("kid"), field("n"), field("e")) else {
                continue;
            };
            let (Ok(n), Ok(e)) = (decode(n), decode(e)) else {
                continue;
            };
            let public = rsa::PublicKey::new(
                rsa::BoxedUint::from_be_slice_vartime(&n),
                rsa::BoxedUint::from_be_slice_vartime(&e),
            );
            match public {
                Ok(public) => {
                    keys.insert(kid.to_owned(), public);
                }
                Err(e) => tracing::warn!(kid, error = %e, "JWKS の鍵を読めない（飛ばす）"),
            }
        }
        Ok(keys)
    }

    /// kid の鍵。覚えた JWKS に無ければ、間合いの内に 1 度だけ取り直す。
    async fn key(&self, kid: &str) -> Result<Option<rsa::PublicKey>, SignInError> {
        let url = self.endpoints().await?.jwks;
        let mut jwks = self.jwks.lock().await;
        if !jwks.loaded {
            jwks.keys = self.fetch_jwks(&url).await?;
            jwks.loaded = true;
        }
        if let Some(key) = jwks.keys.get(kid) {
            return Ok(Some(key.clone()));
        }
        if jwks
            .refetched_at
            .is_none_or(|at| at.elapsed() >= JWKS_REFETCH)
        {
            jwks.refetched_at = Some(Instant::now());
            tracing::info!(kid, "知らない kid なので JWKS を取り直す");
            jwks.keys = self.fetch_jwks(&url).await?;
        }
        Ok(jwks.keys.get(kid).cloned())
    }

    /// access token を確かめ、人を返す。
    pub async fn verify(&self, token: &str) -> Result<Person, SignInError> {
        let parts: Vec<&str> = token.split('.').collect();
        let [head, body, signature] = parts.as_slice() else {
            return Err(rejected("token の形でない"));
        };
        let header: Value = decode(head)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| rejected("token の頭を読めない"))?;
        // 受ける算法は RS256 だけ（頭の alg に従って none・HS256 で確かめることはしない）。
        if header["alg"] != "RS256" {
            return Err(rejected("署名の算法は RS256 だけを受ける"));
        }
        let kid = header["kid"]
            .as_str()
            .ok_or_else(|| rejected("token の頭に kid が無い"))?;
        let key = self
            .key(kid)
            .await?
            .ok_or_else(|| rejected(format!("JWKS に無い鍵（kid {kid}）")))?;
        let signature = decode(signature)
            .ok()
            .and_then(|b| rsa::pkcs1v15::Signature::try_from(b.as_slice()).ok())
            .ok_or_else(|| rejected("token の署名を読めない"))?;
        rsa::pkcs1v15::VerifyingKey::<sha2::Sha256>::new(key)
            .verify(format!("{head}.{body}").as_bytes(), &signature)
            .map_err(|_| rejected("token の署名が合わない"))?;
        let claims: Value = decode(body)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| rejected("token の中身を読めない"))?;
        self.check_claims(&claims)
    }

    /// token の中身の決まり。
    fn check_claims(&self, claims: &Value) -> Result<Person, SignInError> {
        let s = &self.settings;
        if claims["iss"].as_str() != Some(s.issuer.as_str()) {
            return Err(rejected("token の iss が issuer と違う"));
        }
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let leeway = i64::try_from(LEEWAY.as_secs()).unwrap_or(i64::MAX);
        match claims["exp"].as_i64() {
            Some(exp) if exp.saturating_add(leeway) >= now => {}
            Some(_) => return Err(rejected("token の期限が切れている")),
            None => return Err(rejected("token に期限が無い")),
        }
        // まだ効かない token（nbf）・先の時刻に出した token（iat）を断る（時計のずれは同じだけ許す）。
        for (name, why) in [
            ("nbf", "token がまだ効かない（nbf）"),
            ("iat", "token の出した時刻が先（iat）"),
        ] {
            if claims[name]
                .as_i64()
                .is_some_and(|t| t > now.saturating_add(leeway))
            {
                return Err(rejected(why));
            }
        }
        if claims["token_use"] != "access" {
            return Err(rejected("access token でない（ID token は受けない）"));
        }
        if claims["client_id"].as_str() != Some(s.client_id.as_str()) {
            return Err(rejected("よその client の token"));
        }
        let sub = claims["sub"]
            .as_str()
            .ok_or_else(|| rejected("token に sub が無い"))?;
        if sub == s.client_id {
            return Err(rejected("機械の token（sub が client）は受けない"));
        }
        let shape = !sub.is_empty()
            && sub.len() <= 255
            && sub
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._@+-".contains(&b));
        if !shape {
            return Err(rejected("token の sub の形が違う"));
        }
        let name = claims["username"]
            .as_str()
            .filter(|n| !n.is_empty())
            .unwrap_or(sub)
            .to_owned();
        let groups = claims["cognito:groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| g.as_str().map(str::to_owned))
            .collect();
        Ok(Person {
            sub: sub.to_owned(),
            name,
            groups,
        })
    }
}

fn decode(part: &str) -> Result<Vec<u8>, base64::DecodeError> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(part)
}

fn encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// PKCE の challenge（S256: verifier の SHA-256 の base64url・埋め字なし）。
pub fn challenge(verifier: &str) -> String {
    encode(&sha2::Sha256::digest(verifier.as_bytes()))
}

/// 推し量れない乱数の字（32 byte の base64url。session の id・state・verifier・CSRF の token）。
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    encode(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oidc(issuer: &str, backchannel: &str) -> Oidc {
        Oidc::new(
            OidcSettings {
                issuer: issuer.to_owned(),
                backchannel: backchannel.to_owned(),
                client_id: "client".to_owned(),
                public_url: "http://127.0.0.1:8805".to_owned(),
                user_pool_id: "pool".to_owned(),
            },
            reqwest::Client::new(),
        )
    }

    #[test]
    fn 読み替えるのは_issuer_と同じ_origin_の道だけ() {
        let o = oidc("http://127.0.0.1:4566/pool", "http://floci:4566/pool");
        // issuer の頭で始まる道は、issuer の所を backchannel に替える。
        assert_eq!(
            o.backchannel_url("http://127.0.0.1:4566/pool/oauth2/token"),
            "http://floci:4566/pool/oauth2/token"
        );
        // issuer と同じ origin の、ほかの path の道は、origin だけを替える。
        assert_eq!(
            o.backchannel_url("http://127.0.0.1:4566/oauth2/token"),
            "http://floci:4566/oauth2/token"
        );
        // 別の origin の道（本物の Cognito の token の道など）は替えない。
        for other in [
            "https://acme.auth.us-east-1.amazoncognito.com/oauth2/token",
            "http://127.0.0.1:4567/pool/oauth2/token",
            "https://127.0.0.1:4566/pool/oauth2/token",
        ] {
            assert_eq!(o.backchannel_url(other), other);
        }
        // backchannel が既定（issuer と同じ）なら、別の origin の道を issuer の origin に替えない。
        let same = oidc(
            "https://cognito-idp.us-east-1.amazonaws.com/us-east-1_x",
            "https://cognito-idp.us-east-1.amazonaws.com/us-east-1_x",
        );
        let token = "https://acme.auth.us-east-1.amazoncognito.com/oauth2/token";
        assert_eq!(same.backchannel_url(token), token);
    }
}
