//! 人のサインイン（OIDC の認可 code ＋ PKCE。public の client で、secret は持たない）。
//!
//! - discovery（`<backchannel>/.well-known/openid-configuration`）から、認可の道（ブラウザが行く。読み替えない）と、
//!   token の道・JWKS の道（server が行く。頭を backchannel に読み替える）を引く。
//! - token の確かめは access token だけ: 署名は RS256 だけ（token の頭の `alg` に従わない）・`iss` が issuer と字で同じ・
//!   期限（時計のずれは [`LEEWAY`] まで許す）・`token_use` が `access`・`client_id` が authzdesk の client・
//!   `sub` が `client_id` と違う（機械の token を断る）。
//! - JWKS は覚え、知らない `kid` の時だけ取り直す（[`JWKS_REFETCH`] に 1 度まで）。
use std::time::Duration;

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

/// OIDC の係。
pub struct Oidc {
    settings: OidcSettings,
}

impl std::fmt::Debug for Oidc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Oidc")
            .field("issuer", &self.settings.issuer)
            .finish_non_exhaustive()
    }
}

impl Oidc {
    pub fn new(settings: OidcSettings, http: reqwest::Client) -> Self {
        let _ = http;
        Self { settings }
    }

    /// ブラウザを送る認可の道（state と PKCE の challenge を付ける）。
    pub async fn authorize_url(&self, state: &str, challenge: &str) -> Result<String, SignInError> {
        let _ = (state, challenge);
        Err(SignInError::Unavailable("まだ".to_owned()))
    }

    /// code を access token に替える。
    pub async fn exchange(&self, code: &str, verifier: &str) -> Result<String, SignInError> {
        let _ = (code, verifier);
        Err(SignInError::Unavailable("まだ".to_owned()))
    }

    /// access token を確かめ、人を返す。
    pub async fn verify(&self, token: &str) -> Result<Person, SignInError> {
        let _ = token;
        Err(SignInError::Rejected("まだ".to_owned()))
    }
}

/// PKCE の challenge（S256: verifier の SHA-256 の base64url・埋め字なし）。
pub fn challenge(verifier: &str) -> String {
    let _ = verifier;
    String::new()
}

/// 推し量れない乱数の字（32 byte の base64url。session の id・state・verifier・CSRF の token）。
pub fn random_token() -> String {
    String::new()
}
