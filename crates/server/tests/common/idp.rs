//! 偽の IdP（同じ process の中に、127.0.0.1 の空いた port で立てる）。discovery・JWKS・token の取り替え・
//! Cognito の `ListUsersInGroup` に答える。RSA の鍵は試験の中で作る（repo に鍵を置かない）。
//!
//! issuer（token の `iss` とブラウザが行く頭）は [`ISSUER`]（名を引けない名）で、server が行く backchannel は
//! 偽の本当の口（`http://127.0.0.1:<port>/pool`）。discovery が返す token と JWKS の道は issuer の頭なので、
//! server が backchannel に読み替えなければ届かない。
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use axum::Router;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use rsa::PrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::traits::PublicKeyParts;
use serde_json::{Value, json};
use sha2::Digest as _;

/// token の `iss` と、ブラウザが行く認可の道の頭（名は引けない。server が行けば落ちる）。
pub const ISSUER: &str = "http://idp.example:4566/pool";
/// authzdesk の client。
pub const CLIENT_ID: &str = "authzdesk-test-client";
/// 群の人を引くプール。
pub const POOL: &str = "us-east-1_test";
/// ブラウザが authzdesk に来る頭。
pub const PUBLIC_URL: &str = "http://127.0.0.1:8805";
/// `ListUsersInGroup` に付く、署名の形だけの `Authorization`（Floci は署名を見ない）。
pub const FAKE_SIGV4: &str = "AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/cognito-idp/aws4_request, SignedHeaders=host, Signature=0";

/// 試験の鍵（作るのは遅いので、試験の binary ごとに 3 つだけ作る）。
pub static KEYS: LazyLock<[PrivateKey; 3]> = LazyLock::new(|| {
    use rsa::Generate as _;
    [
        PrivateKey::generate(),
        PrivateKey::generate(),
        PrivateKey::generate(),
    ]
});

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// JWT を作る（頭と中身をそのまま、RS256 で署名する）。
pub fn sign(header: &Value, claims: &Value, key: &PrivateKey) -> String {
    let input = format!(
        "{}.{}",
        b64(header.to_string().as_bytes()),
        b64(claims.to_string().as_bytes())
    );
    let signer = rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new(key.clone());
    let signature = signer.sign(input.as_bytes());
    format!("{input}.{}", b64(&signature.to_vec()))
}

/// 署名の無い JWT（`alg: none`）。
pub fn unsigned(claims: &Value, kid: &str) -> String {
    format!(
        "{}.{}.",
        b64(json!({"alg": "none", "kid": kid}).to_string().as_bytes()),
        b64(claims.to_string().as_bytes())
    )
}

/// HS256 の JWT（公開鍵の n を秘密として使う、alg の取り違えの攻め）。
pub fn hs256(claims: &Value, kid: &str, key: &PrivateKey) -> String {
    let input = format!(
        "{}.{}",
        b64(json!({"alg": "HS256", "typ": "JWT", "kid": kid})
            .to_string()
            .as_bytes()),
        b64(claims.to_string().as_bytes())
    );
    let secret = key.to_public_key().n_bytes();
    format!("{input}.{}", b64(&hmac_sha256(&secret, input.as_bytes())))
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&sha2::Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.iter().map(|b| b ^ byte).collect::<Vec<u8>>();
    let inner = sha2::Sha256::new()
        .chain_update(pad(0x36))
        .chain_update(message)
        .finalize();
    sha2::Sha256::new()
        .chain_update(pad(0x5c))
        .chain_update(inner)
        .finalize()
        .to_vec()
}

/// 今の時刻（秒）。
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// 受けられる access token の中身（Cognito の形）。
pub fn access_claims(sub: &str, username: &str) -> Value {
    json!({
        "sub": sub,
        "iss": ISSUER,
        "client_id": CLIENT_ID,
        "token_use": "access",
        "scope": "openid",
        "auth_time": now(),
        "iat": now(),
        "exp": now() + 3600,
        "jti": format!("jti-{}", now()),
        "username": username,
        "cognito:groups": ["acme"],
    })
}

/// 受けられる access token（鍵 0・kid `k0`）。
pub fn good_token(sub: &str, username: &str) -> String {
    sign(
        &json!({"alg": "RS256", "kid": "k0", "typ": "JWT"}),
        &access_claims(sub, username),
        &KEYS[0],
    )
}

/// 渡した code に、token の取り替えで返す物。
struct Issued {
    challenge: String,
    access_token: String,
}

#[derive(Default)]
pub struct IdpState {
    /// JWKS に出す鍵（kid と、KEYS の番号）。
    pub published: Mutex<Vec<(String, usize)>>,
    codes: Mutex<HashMap<String, Issued>>,
    /// 群の人（群の名 → （Username・sub））。
    pub groups: Mutex<HashMap<String, Vec<(String, String)>>>,
    pub jwks_fetches: AtomicUsize,
    pub discovery_fetches: AtomicUsize,
    pub token_requests: AtomicUsize,
    /// 受けた ListUsersInGroup の header と本文。
    pub list_requests: Mutex<Vec<(HeaderMap, Value)>>,
    /// DescribeUserPool を受けた回数。
    pub describe_calls: AtomicUsize,
    /// DescribeUserPool に UnsupportedOperation を返す（その操作を持たない IdP の形）。
    pub describe_unsupported: std::sync::atomic::AtomicBool,
    /// code の名の数え上げ。
    next_code: AtomicUsize,
}

/// 立てた偽の IdP。
pub struct FakeIdp {
    /// 偽の本当の口（`http://127.0.0.1:<port>`）。
    pub origin: String,
    pub state: Arc<IdpState>,
}

impl FakeIdp {
    /// server が行く頭（backchannel）。
    pub fn backchannel(&self) -> String {
        format!("{}/pool", self.origin)
    }

    /// 認可の道を通った後の形にする: code を出し、取り替えで返す token を結ぶ。
    pub fn issue(&self, challenge: &str, access_token: &str) -> String {
        // 名は数え上げで付ける（取り替えて消した code と同じ名を出さない）。
        let code = format!(
            "code-{}",
            self.state.next_code.fetch_add(1, Ordering::SeqCst)
        );
        self.state.codes.lock().unwrap().insert(
            code.clone(),
            Issued {
                challenge: challenge.to_owned(),
                access_token: access_token.to_owned(),
            },
        );
        code
    }

    /// JWKS に鍵を足す（鍵の替わり）。
    pub fn publish(&self, kid: &str, key: usize) {
        self.state
            .published
            .lock()
            .unwrap()
            .push((kid.to_owned(), key));
    }

    pub fn jwks_fetches(&self) -> usize {
        self.state.jwks_fetches.load(Ordering::SeqCst)
    }
}

/// 偽の IdP を立てる（JWKS には鍵 0 を `k0` で出す）。`groups` は（群・Username・sub）。
pub async fn start(groups: &[(&str, &str, &str)]) -> FakeIdp {
    let state = Arc::new(IdpState::default());
    state.published.lock().unwrap().push(("k0".to_owned(), 0));
    for (group, username, sub) in groups {
        state
            .groups
            .lock()
            .unwrap()
            .entry((*group).to_owned())
            .or_default()
            .push(((*username).to_owned(), (*sub).to_owned()));
    }
    let router = Router::new()
        .route("/pool/.well-known/openid-configuration", get(discovery))
        .route("/pool/.well-known/jwks.json", get(jwks))
        .route("/pool/oauth2/token", post(token))
        .route("/", post(cognito))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    FakeIdp { origin, state }
}

async fn discovery(State(state): State<Arc<IdpState>>) -> Response {
    state.discovery_fetches.fetch_add(1, Ordering::SeqCst);
    JsonReply(json!({
        "issuer": ISSUER,
        "authorization_endpoint": format!("{ISSUER}/oauth2/authorize"),
        "token_endpoint": format!("{ISSUER}/oauth2/token"),
        "jwks_uri": format!("{ISSUER}/.well-known/jwks.json"),
        "response_types_supported": ["code"],
        "code_challenge_methods_supported": ["S256"],
    }))
    .into_response()
}

async fn jwks(State(state): State<Arc<IdpState>>) -> Response {
    state.jwks_fetches.fetch_add(1, Ordering::SeqCst);
    let keys: Vec<Value> = state
        .published
        .lock()
        .unwrap()
        .iter()
        .map(|(kid, i)| {
            let public = KEYS[*i].to_public_key();
            json!({
                "kty": "RSA",
                "kid": kid,
                "use": "sig",
                "alg": "RS256",
                "n": b64(&public.n_bytes()),
                "e": b64(&public.e_bytes()),
            })
        })
        .collect();
    JsonReply(json!({ "keys": keys })).into_response()
}

async fn token(
    State(state): State<Arc<IdpState>>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    state.token_requests.fetch_add(1, Ordering::SeqCst);
    let bad = |why: &str| {
        (
            StatusCode::BAD_REQUEST,
            JsonReply(json!({"error": "invalid_grant", "error_description": why})),
        )
            .into_response()
    };
    let field = |name: &str| form.get(name).map(String::as_str).unwrap_or("");
    if field("grant_type") != "authorization_code" {
        return bad("grant_type");
    }
    if field("client_id") != CLIENT_ID {
        return bad("client_id");
    }
    if field("redirect_uri") != format!("{PUBLIC_URL}/auth/callback") {
        return bad("redirect_uri");
    }
    // code は 1 度だけ使える。
    let Some(issued) = state.codes.lock().unwrap().remove(field("code")) else {
        return bad("code");
    };
    let challenge = b64(&sha2::Sha256::digest(field("code_verifier").as_bytes()));
    if challenge != issued.challenge {
        return bad("code_verifier");
    }
    JsonReply(json!({
        "access_token": issued.access_token,
        "id_token": "unused.id.token",
        "token_type": "Bearer",
        "expires_in": 3600,
    }))
    .into_response()
}

/// Cognito の JSON の API（`ListUsersInGroup` だけ。1 頁に 1 人で、NextToken で続ける）。
async fn cognito(
    State(state): State<Arc<IdpState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let fault = |kind: &str| {
        (
            StatusCode::BAD_REQUEST,
            [("content-type", "application/x-amz-json-1.1")],
            json!({"__type": kind, "message": kind}).to_string(),
        )
            .into_response()
    };
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned()
    };
    let Ok(request) = serde_json::from_slice::<Value>(&body) else {
        return fault("SerializationException");
    };
    state
        .list_requests
        .lock()
        .unwrap()
        .push((headers.clone(), request.clone()));
    if header("content-type") != "application/x-amz-json-1.1"
        || header("authorization") != FAKE_SIGV4
    {
        return fault("InvalidSignatureException");
    }
    match header("x-amz-target").as_str() {
        "AWSCognitoIdentityProviderService.ListUsersInGroup" => {}
        "AWSCognitoIdentityProviderService.DescribeUserPool" => {
            state.describe_calls.fetch_add(1, Ordering::SeqCst);
            if state.describe_unsupported.load(Ordering::SeqCst) {
                return fault("UnsupportedOperation");
            }
            if request["UserPoolId"] != POOL {
                return fault("ResourceNotFoundException");
            }
            return (
                [("content-type", "application/x-amz-json-1.1")],
                json!({"UserPool": {"Id": POOL, "Name": "test"}}).to_string(),
            )
                .into_response();
        }
        _ => return fault("UnsupportedOperation"),
    }
    if request["UserPoolId"] != POOL {
        return fault("ResourceNotFoundException");
    }
    let group = request["GroupName"].as_str().unwrap_or("");
    let Some(members) = state.groups.lock().unwrap().get(group).cloned() else {
        return fault("ResourceNotFoundException");
    };
    let at: usize = request["NextToken"]
        .as_str()
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    let users: Vec<Value> = members
        .iter()
        .skip(at)
        .take(1)
        .map(|(username, sub)| {
            json!({
                "Username": username,
                "Attributes": [
                    {"Name": "email", "Value": format!("{username}@example.com")},
                    {"Name": "sub", "Value": sub},
                ],
                "Enabled": true,
                "UserStatus": "CONFIRMED",
            })
        })
        .collect();
    let mut answer = json!({ "Users": users });
    if at + 1 < members.len() {
        answer["NextToken"] = json!((at + 1).to_string());
    }
    (
        [("content-type", "application/x-amz-json-1.1")],
        answer.to_string(),
    )
        .into_response()
}

/// JSON の答え（偽の IdP は axum の json の feature を使わない）。
struct JsonReply(Value);

impl IntoResponse for JsonReply {
    fn into_response(self) -> Response {
        ([("content-type", "application/json")], self.0.to_string()).into_response()
    }
}
