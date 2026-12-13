//! 人の画面とサインインの道筋（偽の IdP・偽の判定の係・偽の tuple の置き場）。
//!
//! - サインイン: state と PKCE・token の確かめ（ID token・よその client・機械の token・期限切れ・よその iss・alg none・
//!   HS256・知らない kid を断る）・session の id の替わり・cookie の属性。
//! - 書く道の守り: Origin の必須・Sec-Fetch-Site・CSRF の token（違う・別の session の物）。GET で状態を変えない。
//! - 画面: 管理する区分だけ・管理者でなければ 403・群の人から選ぶ・群に居ない人を付けられない・「群に居ない」の印・
//!   最近の付け外し・inline の script と style が無い。
mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use authzdesk::check::{Checker, Limits};
use authzdesk::config::OidcSettings;
use authzdesk::db::Db;
use authzdesk::grants::Grants;
use authzdesk::registry::Registry;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use common::fake::{Fake, FakeTuples};
use common::idp::{self, CLIENT_ID, FakeIdp, ISSUER, KEYS, POOL, PUBLIC_URL};
use common::send;
use serde_json::json;

const HOST: &str = "127.0.0.1:8805";
const ORIGIN: &str = "http://127.0.0.1:8805";
const AREA: &str = "webcapture/acme/robots-exemptions";
const OBJECT: &str = "area:webcapture/acme/robots-exemptions";
/// 登録してあるが、PM が管理していない区分。
const OTHER: &str = "webcapture/acme/other";
/// 柵の使い手（actors）の区分。
const PAGES: &str = "pagetray/ai/pages";
/// PM は管理者として許されるが、登録に無い区分。
const NOPE: &str = "webcapture/acme/nope";
/// 群の人が、群の一覧を引く頁の数の上限（20 頁）を越える組の区分（偽の IdP は 1 頁に 1 人）。
const BIG: &str = "webcapture/big/x";
/// PM が管理する、多くの区分の最後の 1 つ（入口の試験だけが登録する）。
const BULK_LAST: &str = "webcapture/acme/bulk-119";

/// sub と名（Username）が違う利用者たち（Floci のプールを作り直すと sub が替わる）。
const PM_SUB: &str = "7d1f0c3e-0000-4000-8000-00000000a001";
const ALICE_SUB: &str = "a11ce000-0000-4000-8000-00000000a002";
const BOB_SUB: &str = "b0b00000-0000-4000-8000-00000000a003";
/// よその群（elsewhere）の人。
const CAROL_SUB: &str = "ca401000-0000-4000-8000-00000000a004";

fn person(sub: &str) -> String {
    format!("user:idp/{sub}")
}

struct World {
    router: axum::Router,
    idp: FakeIdp,
    db: Db,
    tuples: Arc<FakeTuples>,
    fake: Arc<Fake>,
}

/// 使い手 webcapture（人だけ。組 acme の群 idp:acme）・pagetray（アクターも。組 ai の群 idp:roster）を登録し、
/// PM を AREA・PAGES・NOPE・BULK_LAST の管理者として許す偽を付けた画面。
async fn world() -> World {
    world_with(Opts::default()).await
}

/// 画面の作りを替える所。
struct Opts {
    limits: Limits,
    pool: &'static str,
    /// server が IdP に行く頭（既定は偽の IdP）。
    backchannel: Option<String>,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            pool: POOL,
            backchannel: None,
        }
    }
}

async fn world_with(opts: Opts) -> World {
    let big: Vec<(String, String)> = (0..21)
        .map(|i| (format!("big-{i:02}"), format!("sub-big-{i:02}")))
        .collect();
    let mut groups: Vec<(&str, &str, &str)> = vec![
        ("acme", "pm", PM_SUB),
        ("acme", "alice", ALICE_SUB),
        ("acme", "bob", BOB_SUB),
        ("elsewhere", "carol", CAROL_SUB),
        ("roster", "pm", PM_SUB),
    ];
    groups.extend(big.iter().map(|(u, s)| ("big", u.as_str(), s.as_str())));
    let idp = idp::start(&groups).await;
    let db = Db::open(":memory:").await.unwrap();
    let pm = person(PM_SUB);
    let fake = Arc::new(Fake {
        allowed_on: [AREA, PAGES, NOPE, BULK_LAST, BIG]
            .iter()
            .map(|a| (pm.clone(), (*a).to_owned()))
            .collect(),
        ..Fake::default()
    });
    let tuples = Arc::new(FakeTuples::default());
    let grants = Grants::new(db.clone(), fake.clone(), tuples.clone());
    let registry = Registry::new(db.clone(), tuples.clone(), grants.clone());
    registry.add_app("webcapture", "people").await.unwrap();
    registry.add_app("pagetray", "actors").await.unwrap();
    registry
        .add_tenant("webcapture/acme", "idp:acme")
        .await
        .unwrap();
    registry
        .add_tenant("pagetray/ai", "idp:roster")
        .await
        .unwrap();
    registry
        .add_tenant("webcapture/big", "idp:big")
        .await
        .unwrap();
    for area in [AREA, OTHER, PAGES, BIG] {
        registry.add_area(area).await.unwrap();
    }
    // 登録が書いた tuple は数えない（試験は、画面からの書き込みだけを数える）。
    tuples.writes.store(0, Ordering::SeqCst);
    let settings = OidcSettings {
        issuer: ISSUER.to_owned(),
        backchannel: opts.backchannel.unwrap_or_else(|| idp.backchannel()),
        client_id: CLIENT_ID.to_owned(),
        public_url: PUBLIC_URL.to_owned(),
        user_pool_id: opts.pool.to_owned(),
    };
    let ui = authzdesk::ui::Ui::new(settings, grants, tuples.clone()).unwrap();
    let service = authzdesk::Service {
        db: db.clone(),
        checker: Checker::new(fake.clone(), opts.limits),
        ui: Some(ui),
    };
    World {
        router: authzdesk::app(service),
        idp,
        db,
        tuples,
        fake,
    }
}

fn request(method: &str, path: &str, cookie: Option<&str>) -> axum::http::request::Builder {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, HOST);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, format!("authzdesk_session={cookie}"));
    }
    builder
}

async fn get(w: &World, path: &str, cookie: Option<&str>) -> (StatusCode, HeaderMap, String) {
    send(
        &w.router,
        request("GET", path, cookie).body(Body::empty()).unwrap(),
    )
    .await
}

/// form の POST（ブラウザが自分の画面から送る形: Origin と Sec-Fetch-Site を付けられる）。
fn form(
    path: &str,
    cookie: Option<&str>,
    origin: Option<&str>,
    fetch_site: Option<&str>,
    fields: &[(&str, &str)],
) -> Request {
    let mut builder = request("POST", path, cookie)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    if let Some(site) = fetch_site {
        builder = builder.header("sec-fetch-site", site);
    }
    let body = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish();
    builder.body(Body::from(body)).unwrap()
}

/// 自分の画面からの form の POST。
async fn post(
    w: &World,
    path: &str,
    cookie: &str,
    fields: &[(&str, &str)],
) -> (StatusCode, HeaderMap, String) {
    send(
        &w.router,
        form(
            path,
            Some(cookie),
            Some(ORIGIN),
            Some("same-origin"),
            fields,
        ),
    )
    .await
}

/// 答えの `Set-Cookie` のうち authzdesk_session の物（属性も含めた字）。
fn set_cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("authzdesk_session="))
        .map(str::to_owned)
}

/// `Set-Cookie` の値（`name=` の後ろから `;` まで）。
fn cookie_value(set_cookie: &str) -> String {
    set_cookie
        .trim_start_matches("authzdesk_session=")
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

fn location(headers: &HeaderMap) -> String {
    headers
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned()
}

/// サインインの始め（`GET /auth/login`）の結果。
struct Login {
    cookie: String,
    set_cookie: String,
    state: String,
    challenge: String,
    query: Vec<(String, String)>,
}

async fn begin(w: &World) -> Login {
    let (status, headers, body) = get(w, "/auth/login", None).await;
    assert!(status.is_redirection(), "{status}: {body}");
    let to = location(&headers);
    // ブラウザが行く認可の道は、issuer の頭のまま（backchannel に読み替えない）。
    let query = to
        .strip_prefix(&format!("{ISSUER}/oauth2/authorize?"))
        .unwrap_or_else(|| panic!("認可の道が issuer の頭でない: {to}"));
    let query: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    let field = |name: &str| {
        query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let set_cookie = set_cookie(&headers).expect("サインイン前の cookie");
    Login {
        cookie: cookie_value(&set_cookie),
        set_cookie,
        state: field("state"),
        challenge: field("code_challenge"),
        query,
    }
}

/// IdP から戻る（`GET /auth/callback`）。IdP が code の取り替えで `token` を返す形にする。
async fn finish(w: &World, login: &Login, token: &str) -> (StatusCode, HeaderMap, String) {
    let code = w.idp.issue(&login.challenge, token);
    get(
        w,
        &format!("/auth/callback?code={code}&state={}", login.state),
        Some(&login.cookie),
    )
    .await
}

/// サインインした人の cookie と CSRF の token。
struct Signed {
    cookie: String,
    csrf: String,
}

fn csrf_of(body: &str) -> String {
    let at = body
        .find(r#"name="csrf" value=""#)
        .unwrap_or_else(|| panic!("CSRF の欄が無い: {body}"));
    let rest = &body[at + r#"name="csrf" value=""#.len()..];
    rest[..rest.find('"').unwrap()].to_owned()
}

/// サインインして、session の cookie だけを返す（入口を開かない）。
async fn sign_in_cookie(w: &World, sub: &str, username: &str) -> String {
    let login = begin(w).await;
    let (status, headers, body) = finish(w, &login, &idp::good_token(sub, username)).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert_eq!(location(&headers), "/");
    cookie_value(&set_cookie(&headers).expect("session の cookie"))
}

async fn sign_in(w: &World, sub: &str, username: &str) -> Signed {
    let cookie = sign_in_cookie(w, sub, username).await;
    let (status, _, body) = get(w, "/", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    Signed {
        csrf: csrf_of(&body),
        cookie,
    }
}

/// サインインしていない画面か（サインインの link が出る）。
fn signed_out(body: &str) -> bool {
    body.contains(r#"<a href="/auth/login""#)
}

fn area_path(area: &str) -> String {
    format!(
        "/area?{}",
        form_urlencoded::Serializer::new(String::new())
            .append_pair("name", area)
            .finish()
    )
}

// --- サインイン ---

#[tokio::test]
async fn 設定が無ければ_サインインが設定されていないと出し_判定の_api_はそのまま動く() {
    let app = common::app().await;
    let (status, headers, body) = send(&app, common::get("/")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        headers
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/html"),
    );
    assert!(body.contains("サインインが設定されていない"), "{body}");
    for path in ["/auth/login", "/area?name=webcapture/acme/x"] {
        let (status, _, body) = send(&app, common::get(path)).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {body}");
        assert!(
            body.contains("サインインが設定されていない"),
            "{path}: {body}"
        );
    }
    // 判定の API は、資格の層がそのまま答える（画面の設定に依らない）。
    let check = Request::post("/api/check")
        .header(header::HOST, HOST)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"subject": "user:idp/x", "relation": "can_view", "area": AREA}).to_string(),
        ))
        .unwrap();
    let (status, _, body) = send(&app, check).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}

#[tokio::test]
async fn サインインは_link_で_認可の道に_state_と_s256_の_pkce_を付ける() {
    let w = world().await;
    let (status, _, body) = get(&w, "/", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // form の submit にすると、IdP への redirect が CSP の form-action 'self' に止められる。
    assert!(signed_out(&body), "{body}");
    assert!(!body.contains(r#"action="/auth/login""#), "{body}");

    let login = begin(&w).await;
    let field = |name: &str| {
        login
            .query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(field("response_type"), Some("code"));
    assert_eq!(field("scope"), Some("openid"));
    assert_eq!(field("client_id"), Some(CLIENT_ID));
    assert_eq!(
        field("redirect_uri"),
        Some(format!("{PUBLIC_URL}/auth/callback").as_str())
    );
    assert_eq!(field("code_challenge_method"), Some("S256"));
    assert!(login.state.len() >= 43, "{}", login.state);
    assert!(login.challenge.len() == 43, "{}", login.challenge);
    // 2 度目は別の state。
    assert_ne!(begin(&w).await.state, login.state);
}

#[tokio::test]
async fn サインインすると_新しい_session_の_id_が出て_cookie_は_httponly_と_samesite_lax() {
    let w = world().await;
    let login = begin(&w).await;
    for attr in ["HttpOnly", "SameSite=Lax", "Path=/", "Max-Age=600"] {
        assert!(login.set_cookie.contains(attr), "{}", login.set_cookie);
    }
    assert!(!login.set_cookie.contains("Secure"), "{}", login.set_cookie);

    let (status, headers, body) = finish(&w, &login, &idp::good_token(PM_SUB, "pm")).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert_eq!(location(&headers), "/");
    let set = set_cookie(&headers).expect("session の cookie");
    for attr in ["HttpOnly", "SameSite=Lax", "Path=/", "Max-Age=28800"] {
        assert!(set.contains(attr), "{set}");
    }
    assert!(!set.contains("Secure"), "{set}");
    let cookie = cookie_value(&set);
    // session fixation を防ぐ: サインイン前の id とは違う id を出し、前の id はもう使えない。
    assert_ne!(cookie, login.cookie);
    assert!(cookie.len() >= 43, "{cookie}");
    let (_, _, body) = get(&w, "/", Some(&login.cookie)).await;
    assert!(signed_out(&body), "{body}");
    let (status, _, _) = finish(&w, &login, &idp::good_token(PM_SUB, "pm")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // 新しい id ではサインインしている（名は username。sub は名と違う）。
    let (_, _, body) = get(&w, "/", Some(&cookie)).await;
    assert!(!signed_out(&body), "{body}");
    assert!(body.contains("pm"), "{body}");
    // token の取り替えは backchannel に読み替えた道に行った（issuer の名は引けない）。
    assert_eq!(w.idp.state.token_requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn state_の違う_callback_と_cookie_の無い_callback_を断る() {
    let w = world().await;
    let login = begin(&w).await;
    let code = w
        .idp
        .issue(&login.challenge, &idp::good_token(PM_SUB, "pm"));
    let (status, headers, body) = get(
        &w,
        &format!("/auth/callback?code={code}&state=forged"),
        Some(&login.cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(set_cookie(&headers).is_none_or(|c| c.contains("Max-Age=0")));
    // 違う state では、サインイン前の行を消さない（よその頁が連れてきても、本物の IdP の戻りは通る）。
    let (status, _, body) = finish(&w, &login, &idp::good_token(PM_SUB, "pm")).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    // 通った後は、もう使えない（1 度だけ）。
    let (status, _, _) = finish(&w, &login, &idp::good_token(PM_SUB, "pm")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // cookie の無い callback（よその頁が、自分の code で連れてきた形）。
    let login = begin(&w).await;
    let code = w
        .idp
        .issue(&login.challenge, &idp::good_token(PM_SUB, "pm"));
    let (status, _, body) = get(
        &w,
        &format!("/auth/callback?code={code}&state={}", login.state),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    // state の違う・cookie の無い戻りでは、token の取り替えに行っていない（行ったのは通った 1 度だけ）。
    assert_eq!(w.idp.state.token_requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn サインイン前の行は_10_分で切れる() {
    let w = world().await;
    let login = begin(&w).await;
    let later = time::OffsetDateTime::now_utc() + time::Duration::minutes(11);
    assert_eq!(
        w.db.delete_expired_sessions(&authzdesk::db::stamp(later))
            .await
            .unwrap(),
        1
    );
    let (status, _, _) = finish(&w, &login, &idp::good_token(PM_SUB, "pm")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn 受けられない_token_を断り_session_を作らない() {
    let w = world().await;
    let rs256 = json!({"alg": "RS256", "kid": "k0", "typ": "JWT"});
    let with = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut claims = idp::access_claims(PM_SUB, "pm");
        change(&mut claims);
        idp::sign(&rs256, &claims, &KEYS[0])
    };
    let cases: Vec<(&str, String)> = vec![
        (
            "ID token",
            with(&|c| {
                c["token_use"] = json!("id");
                c["aud"] = json!(CLIENT_ID);
                c.as_object_mut().unwrap().remove("client_id");
            }),
        ),
        (
            "よその client",
            with(&|c| c["client_id"] = json!("someone-else")),
        ),
        (
            "機械の token（sub が client_id）",
            with(&|c| c["sub"] = json!(CLIENT_ID)),
        ),
        (
            "期限切れ（60 秒のずれより前）",
            with(&|c| c["exp"] = json!(idp::now() - 120)),
        ),
        (
            "よその iss（backchannel の頭）",
            with(&|c| c["iss"] = json!(w.idp.backchannel())),
        ),
        (
            "iss の頭が同じだけ",
            with(&|c| c["iss"] = json!(format!("{ISSUER}x"))),
        ),
        (
            "alg: none",
            idp::unsigned(&idp::access_claims(PM_SUB, "pm"), "k0"),
        ),
        (
            "HS256（公開鍵を秘密に使わせる）",
            idp::hs256(&idp::access_claims(PM_SUB, "pm"), "k0", &KEYS[0]),
        ),
        (
            "頭が RS256 で、知らない鍵の署名",
            idp::sign(&rs256, &idp::access_claims(PM_SUB, "pm"), &KEYS[1]),
        ),
        ("中身を書き替えた", {
            let good = idp::good_token(PM_SUB, "pm");
            let parts: Vec<&str> = good.split('.').collect();
            let forged = idp::good_token(ALICE_SUB, "alice");
            let forged: Vec<&str> = forged.split('.').collect();
            format!("{}.{}.{}", parts[0], forged[1], parts[2])
        }),
        ("token の形でない", "not-a-jwt".to_owned()),
        (
            "まだ効かない（nbf が 60 秒のずれより後）",
            with(&|c| c["nbf"] = json!(idp::now() + 120)),
        ),
        (
            "出した時刻が先（iat が 60 秒のずれより後）",
            with(&|c| c["iat"] = json!(idp::now() + 120)),
        ),
    ];
    for (why, token) in cases {
        let login = begin(&w).await;
        let (status, headers, body) = finish(&w, &login, &token).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{why}: {body}");
        assert!(body.contains("サインインできない"), "{why}: {body}");
        assert!(
            set_cookie(&headers).is_none_or(|c| c.contains("Max-Age=0")),
            "{why}: {headers:?}"
        );
        let (_, _, page) = get(&w, "/", Some(&login.cookie)).await;
        assert!(signed_out(&page), "{why}: {page}");
    }
    // 時計のずれは 60 秒まで許す。
    let login = begin(&w).await;
    let (status, _, body) = finish(&w, &login, &with(&|c| c["exp"] = json!(idp::now() - 30))).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    let login = begin(&w).await;
    let (status, _, body) = finish(
        &w,
        &login,
        &with(&|c| {
            c["nbf"] = json!(idp::now() + 30);
            c["iat"] = json!(idp::now() + 30);
        }),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
}

#[tokio::test]
async fn 知らない_kid_は_jwks_を取り直して通り_それでも無ければ断る_取り直しは_1_分に_1_度まで() {
    let w = world().await;
    sign_in(&w, PM_SUB, "pm").await;
    assert_eq!(w.idp.jwks_fetches(), 1);
    // 覚えた鍵で通る間は、取り直さない。
    sign_in(&w, PM_SUB, "pm").await;
    assert_eq!(w.idp.jwks_fetches(), 1);
    // IdP が鍵を替えた（k1 を足した）。知らない kid なので 1 度取り直して通る。
    w.idp.publish("k1", 1);
    let rotated = idp::sign(
        &json!({"alg": "RS256", "kid": "k1"}),
        &idp::access_claims(PM_SUB, "pm"),
        &KEYS[1],
    );
    let login = begin(&w).await;
    let (status, _, body) = finish(&w, &login, &rotated).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert_eq!(w.idp.jwks_fetches(), 2);
    // JWKS にも無い kid は断る。1 分の内なので、取り直しもしない。
    for _ in 0..2 {
        let unknown = idp::sign(
            &json!({"alg": "RS256", "kid": "k2"}),
            &idp::access_claims(PM_SUB, "pm"),
            &KEYS[2],
        );
        let login = begin(&w).await;
        let (status, _, body) = finish(&w, &login, &unknown).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    }
    assert_eq!(w.idp.jwks_fetches(), 2);
}

#[tokio::test]
async fn 初めの_token_の_kid_が_jwks_に無ければ_1_度だけ取り直して断る() {
    let w = world().await;
    for _ in 0..3 {
        let unknown = idp::sign(
            &json!({"alg": "RS256", "kid": "k2"}),
            &idp::access_claims(PM_SUB, "pm"),
            &KEYS[2],
        );
        let login = begin(&w).await;
        let (status, _, body) = finish(&w, &login, &unknown).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    }
    // 初めに読む 1 度と、知らない kid の取り直しの 1 度だけ。
    assert_eq!(w.idp.jwks_fetches(), 2);
}

#[tokio::test]
async fn サインアウトは_post_で行を消し_自分の入口へ_303_で戻す() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    // Origin の無い・CSRF の違うサインアウトは断る。
    let (status, _, _) = send(
        &w.router,
        form(
            "/auth/logout",
            Some(&s.cookie),
            None,
            None,
            &[("csrf", &s.csrf)],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = post(&w, "/auth/logout", &s.cookie, &[("csrf", "wrong")]).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, _, body) = get(&w, "/", Some(&s.cookie)).await;
    assert!(!signed_out(&body), "{body}");

    let (status, headers, body) = post(&w, "/auth/logout", &s.cookie, &[("csrf", &s.csrf)]).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert_eq!(location(&headers), "/");
    let cleared = set_cookie(&headers).expect("cookie を消す");
    assert!(cleared.contains("Max-Age=0"), "{cleared}");
    let (_, _, body) = get(&w, "/", Some(&s.cookie)).await;
    assert!(signed_out(&body), "{body}");
}

#[tokio::test]
async fn session_は_8_時間で切れ_期限の切れた行は消せる() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    let soon = time::OffsetDateTime::now_utc() + time::Duration::hours(7);
    assert_eq!(
        w.db.delete_expired_sessions(&authzdesk::db::stamp(soon))
            .await
            .unwrap(),
        0
    );
    let (_, _, body) = get(&w, "/", Some(&s.cookie)).await;
    assert!(!signed_out(&body), "{body}");
    let later = time::OffsetDateTime::now_utc() + time::Duration::hours(9);
    assert_eq!(
        w.db.delete_expired_sessions(&authzdesk::db::stamp(later))
            .await
            .unwrap(),
        1
    );
    let (_, _, body) = get(&w, "/", Some(&s.cookie)).await;
    assert!(signed_out(&body), "{body}");
}

// --- 書く道の守り ---

#[tokio::test]
async fn 書く道は_origin_を必須にし_sec_fetch_site_と_csrf_の_token_を照らす() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    let other = sign_in(&w, ALICE_SUB, "alice").await;
    let alice = person(ALICE_SUB);
    let fields = |csrf: &str| {
        vec![
            ("area", AREA.to_owned()),
            ("relation", "viewer".to_owned()),
            ("subject", alice.clone()),
            ("csrf", csrf.to_owned()),
        ]
    };
    let send_form = |origin: Option<&'static str>, site: Option<&'static str>, csrf: String| {
        let fields = fields(&csrf);
        let pairs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        form("/grant", Some(&s.cookie), origin, site, &pairs)
    };
    let cases: Vec<(&str, Request)> = vec![
        (
            "Origin が無い",
            send_form(None, Some("same-origin"), s.csrf.clone()),
        ),
        (
            "よその Origin",
            send_form(
                Some("http://127.0.0.1:8801"),
                Some("same-origin"),
                s.csrf.clone(),
            ),
        ),
        (
            "Sec-Fetch-Site: cross-site",
            send_form(Some(ORIGIN), Some("cross-site"), s.csrf.clone()),
        ),
        (
            "Sec-Fetch-Site: same-site（同じ host の別の口）",
            send_form(Some(ORIGIN), Some("same-site"), s.csrf.clone()),
        ),
        (
            "CSRF の token が違う",
            send_form(Some(ORIGIN), Some("same-origin"), "wrong".to_owned()),
        ),
        (
            "CSRF の token が空",
            send_form(Some(ORIGIN), Some("same-origin"), String::new()),
        ),
        (
            "別の session の CSRF の token",
            send_form(Some(ORIGIN), Some("same-origin"), other.csrf.clone()),
        ),
    ];
    for (why, request) in cases {
        let (status, _, body) = send(&w.router, request).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{why}: {body}");
    }
    // session の無い POST も断る。
    let (status, _, _) = send(
        &w.router,
        form(
            "/grant",
            None,
            Some(ORIGIN),
            Some("same-origin"),
            &[
                ("area", AREA),
                ("relation", "viewer"),
                ("subject", &alice),
                ("csrf", ""),
            ],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(w.tuples.writes.load(Ordering::SeqCst), 0);
    assert!(!w.tuples.has(&alice, "viewer", OBJECT));

    // Sec-Fetch-Site の無い（古いブラウザの）same origin の POST と、正しい token は通る。
    let pairs = fields(&s.csrf);
    let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (status, headers, body) = send(
        &w.router,
        form("/grant", Some(&s.cookie), Some(ORIGIN), None, &pairs),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert_eq!(location(&headers), area_path(AREA));
    assert!(w.tuples.has(&alice, "viewer", OBJECT));
    // 記録の「する人」は、session の sub（名でない）。
    let row = &w.db.log(1).await.unwrap()[0];
    assert_eq!(row.by, person(PM_SUB));
    assert_eq!(row.subject, alice);
    assert_eq!(row.state, "done");
}

#[tokio::test]
async fn get_は状態を変えない() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    w.tuples.put(&person(ALICE_SUB), "viewer", OBJECT);
    let before = w.db.log(100).await.unwrap().len();
    for path in [
        "/".to_owned(),
        area_path(AREA),
        format!(
            "/grant?area={AREA}&relation=viewer&subject={}&csrf={}",
            person(BOB_SUB),
            s.csrf
        ),
        format!(
            "/revoke?area={AREA}&relation=viewer&subject={}&csrf={}",
            person(ALICE_SUB),
            s.csrf
        ),
        format!("/auth/logout?csrf={}", s.csrf),
    ] {
        let (status, _, body) = get(&w, &path, Some(&s.cookie)).await;
        assert!(
            status == StatusCode::OK || status == StatusCode::METHOD_NOT_ALLOWED,
            "{path}: {status} {body}"
        );
    }
    assert_eq!(w.db.log(100).await.unwrap().len(), before);
    assert_eq!(w.tuples.writes.load(Ordering::SeqCst), 0);
    assert!(w.tuples.has(&person(ALICE_SUB), "viewer", OBJECT));
    // サインアウトの GET でも session は消えない。
    let (_, _, body) = get(&w, "/", Some(&s.cookie)).await;
    assert!(!signed_out(&body), "{body}");
}

// --- 画面 ---

#[tokio::test]
async fn 入口は_自分が管理する区分だけを出す() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    let (status, headers, body) = get(&w, "/", Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        headers.get(header::CONTENT_SECURITY_POLICY).unwrap(),
        authzdesk::CSP
    );
    assert!(body.contains(AREA), "{body}");
    assert!(body.contains(PAGES), "{body}");
    assert!(!body.contains(OTHER), "{body}");
    // 名は username（sub と違う）。
    assert!(body.contains("pm"), "{body}");
    assert!(
        body.contains(&format!(
            r#"href="{}""#,
            area_path(AREA).replace('&', "&amp;")
        )),
        "{body}"
    );
    // サインアウトは form の POST（CSRF の token 付き）。
    assert!(body.contains(r#"action="/auth/logout""#), "{body}");

    // 何も管理していない人。
    let a = sign_in(&w, ALICE_SUB, "alice").await;
    let (status, _, body) = get(&w, "/", Some(&a.cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body.contains(AREA), "{body}");
    assert!(body.contains("管理する区分は無い"), "{body}");
}

#[tokio::test]
async fn 入口は_区分が_50_を越えても_50_件ずつ訊いて出す() {
    let w = world().await;
    let registry = Registry::new(
        w.db.clone(),
        w.tuples.clone(),
        Grants::new(w.db.clone(), Arc::new(Fake::default()), w.tuples.clone()),
    );
    for i in 0..120 {
        registry
            .add_area(&format!("webcapture/acme/bulk-{i:03}"))
            .await
            .unwrap();
    }
    let s = sign_in(&w, PM_SUB, "pm").await;
    let calls = w.fake.batch_calls.load(Ordering::SeqCst);
    let (status, _, body) = get(&w, "/", Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(AREA), "{body}");
    assert!(body.contains(BULK_LAST), "{body}");
    assert!(!body.contains("bulk-000"), "{body}");
    // 123 の区分を、50 件までの一括で 3 度に分けて訊く（判定の API と同じ枠を通る）。
    assert_eq!(w.fake.batch_calls.load(Ordering::SeqCst) - calls, 3);
    assert!(w.fake.peak.load(Ordering::SeqCst) <= 50);
}

#[tokio::test]
async fn 管理者でない人は_区分の画面も_form_も_403() {
    let w = world().await;
    let a = sign_in(&w, ALICE_SUB, "alice").await;
    let (status, _, body) = get(&w, &area_path(AREA), Some(&a.cookie)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    // 区分の在る無しを漏らさない（無い区分でも 403）。
    let (status, _, _) = get(&w, &area_path("webcapture/acme/no-such"), Some(&a.cookie)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    for path in ["/grant", "/revoke"] {
        let (status, _, body) = post(
            &w,
            path,
            &a.cookie,
            &[
                ("area", AREA),
                ("relation", "viewer"),
                ("subject", &person(ALICE_SUB)),
                ("csrf", &a.csrf),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }
    // 管理者でも、管理していない区分は 403。
    let s = sign_in(&w, PM_SUB, "pm").await;
    let (status, _, _) = get(&w, &area_path(OTHER), Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(w.tuples.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn サインインしていなければ区分の画面は入口へ戻す_区分の名の形が違えば_400_登録に無ければ_404()
 {
    let w = world().await;
    let (status, headers, _) = get(&w, &area_path(AREA), None).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location(&headers), "/");
    let s = sign_in(&w, PM_SUB, "pm").await;
    for bad in ["Bad/acme/x", "webcapture/acme", "webcapture/_acme/x", ""] {
        let (status, _, body) = get(&w, &area_path(bad), Some(&s.cookie)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
    }
    let (status, _, body) = get(&w, "/area", Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _, body) = get(&w, &area_path(NOPE), Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn 区分の画面は_付いている主体と名と_群に居ない印と_群の人の一覧と_最近の付け外しを出す() {
    let w = world().await;
    w.tuples.put(&person(ALICE_SUB), "viewer", OBJECT);
    w.tuples.put(&person(CAROL_SUB), "editor", OBJECT);
    let s = sign_in(&w, PM_SUB, "pm").await;
    let (status, headers, body) = get(&w, &area_path(AREA), Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        headers.get(header::CONTENT_SECURITY_POLICY).unwrap(),
        authzdesk::CSP
    );
    // 付いている主体: 名（username）と関係。区分の組の tuple（tenant）は主体に出さない。
    assert!(body.contains("alice"), "{body}");
    assert!(body.contains("閲覧"), "{body}");
    assert!(body.contains("編集"), "{body}");
    assert!(!body.contains("tenant:webcapture/acme"), "{body}");
    // carol は組の群（acme）に居ない: 印を 1 つだけ出し、名は分からないので sub を出す。
    assert_eq!(body.matches("群に居ない").count(), 1, "{body}");
    assert!(body.contains(CAROL_SUB), "{body}");
    assert!(!body.contains("carol"), "{body}");
    // 人を足す form: 群の人から選ぶ（sub で送る）。よその群の人は出さない。
    for sub in [PM_SUB, ALICE_SUB, BOB_SUB] {
        assert!(
            body.contains(&format!(r#"value="{}""#, person(sub))),
            "{sub}: {body}"
        );
    }
    assert!(body.contains("bob"), "{body}");
    assert!(
        !body.contains(&format!(r#"<option value="{}""#, person(CAROL_SUB))),
        "{body}"
    );
    assert!(body.contains(r#"action="/grant""#), "{body}");
    assert!(body.contains(r#"action="/revoke""#), "{body}");
    assert!(
        body.contains(&format!(r#"name="csrf" value="{}""#, s.csrf)),
        "{body}"
    );
    // 人だけの使い手の区分には、役割の欄を出さない。
    assert!(!body.contains(r#"name="role""#), "{body}");
    // inline の script・style は無い。CSS は authzdesk が配る file。
    assert!(!body.contains("<script"), "{body}");
    assert!(!body.contains("<style"), "{body}");
    assert!(!body.contains("style="), "{body}");
    assert!(!body.contains(" onclick="), "{body}");
    assert!(
        body.contains(r#"<link rel="stylesheet" href="/static/app.css">"#),
        "{body}"
    );
    // 群の一覧は、署名の形だけの header を付けて backchannel に訊いた。
    let asked = w.idp.state.list_requests.lock().unwrap().clone();
    let (h, b) = asked.last().expect("ListUsersInGroup");
    assert_eq!(h.get("authorization").unwrap(), idp::FAKE_SIGV4);
    assert_eq!(
        h.get("x-amz-target").unwrap(),
        "AWSCognitoIdentityProviderService.ListUsersInGroup"
    );
    assert_eq!(h.get("content-type").unwrap(), "application/x-amz-json-1.1");
    assert_eq!(b["UserPoolId"], POOL);
    assert_eq!(b["GroupName"], "acme");
    // 1 頁 1 人の偽から、続きの頁も引いた（acme の 3 人）。
    assert!(
        asked
            .iter()
            .filter(|(_, b)| b["GroupName"] == "acme")
            .count()
            >= 3
    );
}

#[tokio::test]
async fn 最近の付け外しは_新しい_20_行を出す() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    // よその区分の行は出さない。
    let other =
        w.db.insert_pending(
            "cli:x",
            "grant",
            "user:idp/zzz-other",
            "viewer",
            "area:webcapture/acme/other",
        )
        .await
        .ok()
        .unwrap();
    w.db.settle(other, "done", None).await.unwrap();
    for i in 0..25 {
        let id =
            w.db.insert_pending(
                &person(PM_SUB),
                "grant",
                &format!("user:idp/old-{i:02}"),
                "viewer",
                OBJECT,
            )
            .await
            .ok()
            .unwrap();
        w.db.settle(id, "done", None).await.unwrap();
    }
    let (status, _, body) = post(
        &w,
        "/grant",
        &s.cookie,
        &[
            ("area", AREA),
            ("relation", "editor"),
            ("subject", &person(BOB_SUB)),
            ("csrf", &s.csrf),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    let (_, _, body) = get(&w, &area_path(AREA), Some(&s.cookie)).await;
    assert_eq!(body.matches(r#"<tr class="log">"#).count(), 20, "{body}");
    assert!(body.contains("old-24"), "{body}");
    assert!(!body.contains("old-05"), "{body}");
    assert!(!body.contains("zzz-other"), "{body}");
    assert!(body.contains("済み"), "{body}");
    // 一番新しい行（bob に編集を付けた）は名で出す。
    let recent = &body[body.find(r#"<tr class="log">"#).unwrap()..];
    let first = &recent[..recent.find("</tr>").unwrap()];
    assert!(first.contains("bob"), "{first}");
    assert!(first.contains("編集"), "{first}");
}

#[tokio::test]
async fn 群に居ない人は付けられないが_外せる() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    for subject in [person(CAROL_SUB), person("unknown-sub")] {
        let (status, _, body) = post(
            &w,
            "/grant",
            &s.cookie,
            &[
                ("area", AREA),
                ("relation", "viewer"),
                ("subject", &subject),
                ("csrf", &s.csrf),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{subject}: {body}");
        assert!(body.contains("群に居ない人は付けられない"), "{body}");
    }
    assert_eq!(w.tuples.writes.load(Ordering::SeqCst), 0);
    assert!(w.db.log(10).await.unwrap().is_empty());
    // 群から外れた人を、管理者が手で外す（confirm-8 の ④）。
    w.tuples.put(&person(CAROL_SUB), "viewer", OBJECT);
    let (status, headers, body) = post(
        &w,
        "/revoke",
        &s.cookie,
        &[
            ("area", AREA),
            ("relation", "viewer"),
            ("subject", &person(CAROL_SUB)),
            ("csrf", &s.csrf),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert_eq!(location(&headers), area_path(AREA));
    assert!(!w.tuples.has(&person(CAROL_SUB), "viewer", OBJECT));
    assert_eq!(w.db.log(1).await.unwrap()[0].op, "revoke");
}

#[tokio::test]
async fn 付け外しの誤りは字で出す() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    let try_grant = |relation: &'static str, area: &'static str| {
        let cookie = s.cookie.clone();
        let csrf = s.csrf.clone();
        let w = &w;
        async move {
            post(
                w,
                "/grant",
                &cookie,
                &[
                    ("area", area),
                    ("relation", relation),
                    ("subject", &person(ALICE_SUB)),
                    ("csrf", &csrf),
                ],
            )
            .await
        }
    };
    // 付け外せない関係。
    let (status, _, body) = try_grant("manager", AREA).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.contains("viewer と editor だけ"), "{body}");
    // 区分の名の形。
    let (status, _, _) = try_grant("viewer", "Bad/acme/x").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // 登録に無い区分。
    let (status, _, body) = try_grant("viewer", NOPE).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    // 同じ tuple の付け外しが途中。
    w.db.insert_pending("cli:x", "grant", &person(ALICE_SUB), "viewer", OBJECT)
        .await
        .ok()
        .unwrap();
    let (status, _, body) = try_grant("viewer", AREA).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    // OpenFGA に書けない。
    w.tuples.fail_write.store(true, Ordering::SeqCst);
    let (status, _, body) = try_grant("editor", AREA).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    // 誤りの画面にも、区分の画面へ戻る link がある。
    assert!(
        body.contains(&format!(r#"href="{}""#, area_path(AREA))),
        "{body}"
    );
}

#[tokio::test]
async fn 柵の使い手の区分は_役割の名を打って付けられる() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    let (status, _, body) = get(&w, &area_path(PAGES), Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#"name="role""#), "{body}");
    let (status, _, body) = post(
        &w,
        "/grant",
        &s.cookie,
        &[
            ("area", PAGES),
            ("relation", "viewer"),
            ("role", "tpm"),
            ("csrf", &s.csrf),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert!(
        w.tuples
            .has("actor_role:tpm#member", "viewer", "area:pagetray/ai/pages")
    );
    let (_, _, body) = get(&w, &area_path(PAGES), Some(&s.cookie)).await;
    assert!(body.contains("actor_role:tpm#member"), "{body}");
    assert_eq!(body.matches("群に居ない").count(), 0, "{body}");
    // 人だけの使い手の区分には、役割は付けられない。
    let (status, _, _) = post(
        &w,
        "/grant",
        &s.cookie,
        &[
            ("area", AREA),
            ("relation", "viewer"),
            ("role", "tpm"),
            ("csrf", &s.csrf),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn 画面の_css_は_authzdesk_が配る() {
    let w = world().await;
    let (status, headers, body) = get(&w, "/static/app.css", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/css")
    );
    assert_eq!(body, authzdesk::ui::APP_CSS);
    assert!(body.contains("body"), "{body}");
}

// --- review-15 ---

#[tokio::test]
async fn 画面の頁は_referrer_policy_が_same_origin_で_json_は_no_referrer() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    // no-referrer の頁から送る form には、ブラウザが Origin: null を付け、書く道がみな 403 になる。
    for path in ["/".to_owned(), area_path(AREA)] {
        let (status, headers, body) = get(&w, &path, Some(&s.cookie)).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert_eq!(
            headers.get(header::REFERRER_POLICY).unwrap(),
            "same-origin",
            "{path}"
        );
    }
    // 誤りの画面（HTML）も同じ。
    let (status, headers, _) = get(&w, &area_path(OTHER), Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(headers.get(header::REFERRER_POLICY).unwrap(), "same-origin");
    // JSON の答え（判定の API・守りの誤り）は no-referrer のまま。
    let check = Request::post("/api/check")
        .header(header::HOST, HOST)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let (_, headers, _) = send(&w.router, check).await;
    assert_eq!(headers.get(header::REFERRER_POLICY).unwrap(), "no-referrer");
    let (_, headers, _) = get(&w, "/healthz", None).await;
    assert_eq!(headers.get(header::REFERRER_POLICY).unwrap(), "no-referrer");
    // Origin: null の書く要求は、これまでどおり断る（Origin の照らしは捨てない）。
    let (status, _, _) = send(
        &w.router,
        form(
            "/grant",
            Some(&s.cookie),
            Some("null"),
            Some("same-origin"),
            &[
                ("area", AREA),
                ("relation", "viewer"),
                ("subject", &person(ALICE_SUB)),
                ("csrf", &s.csrf),
            ],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn 入口は_受け入れの枠が足りなければ_混んでいると出す() {
    let w = world_with(Opts {
        limits: Limits {
            max_inflight: 10,
            ..Limits::default()
        },
        ..Opts::default()
    })
    .await;
    let registry = Registry::new(
        w.db.clone(),
        w.tuples.clone(),
        Grants::new(w.db.clone(), Arc::new(Fake::default()), w.tuples.clone()),
    );
    for i in 0..20 {
        registry
            .add_area(&format!("webcapture/acme/many-{i:02}"))
            .await
            .unwrap();
    }
    let cookie = sign_in_cookie(&w, PM_SUB, "pm").await;
    let (status, _, body) = get(&w, "/", Some(&cookie)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(body.contains("混んでいる"), "{body}");
    assert!(!body.contains("届かない"), "{body}");
}

#[tokio::test]
async fn 同じ名の_cookie_が_2_つ来たら_どれも使わない() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    let other = sign_in(&w, ALICE_SUB, "alice").await;
    for cookies in [
        format!(
            "authzdesk_session={}; authzdesk_session={}",
            s.cookie,
            "A".repeat(43)
        ),
        format!(
            "authzdesk_session={}; authzdesk_session={}",
            other.cookie, s.cookie
        ),
    ] {
        let request = Request::get("/")
            .header(header::HOST, HOST)
            .header(header::COOKIE, cookies.clone())
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = send(&w.router, request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(signed_out(&body), "{cookies}: {body}");
    }
    // 1 つなら使う。
    let (_, _, body) = get(&w, "/", Some(&s.cookie)).await;
    assert!(!signed_out(&body), "{body}");
}

#[tokio::test]
async fn 群の人が頁の上限を越えたら_打ち切らずに誤りにする() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    let (status, _, body) = get(&w, &area_path(BIG), Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(body.contains("群の人が多すぎる"), "{body}");
    // 付ける時も「群に居ない」に化けない。
    let (status, _, body) = post(
        &w,
        "/grant",
        &s.cookie,
        &[
            ("area", BIG),
            ("relation", "viewer"),
            ("subject", "user:idp/sub-big-20"),
            ("csrf", &s.csrf),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(!body.contains("群に居ない人は付けられない"), "{body}");
    assert_eq!(w.tuples.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn プールが在るかを_初めに_1_度だけ見る() {
    let w = world().await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    for _ in 0..2 {
        let (status, _, body) = get(&w, &area_path(AREA), Some(&s.cookie)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    assert_eq!(w.idp.state.describe_calls.load(Ordering::SeqCst), 1);
    let asked = w.idp.state.list_requests.lock().unwrap().clone();
    let (h, b) = &asked[0];
    assert_eq!(
        h.get("x-amz-target").unwrap(),
        "AWSCognitoIdentityProviderService.DescribeUserPool"
    );
    assert_eq!(h.get("authorization").unwrap(), idp::FAKE_SIGV4);
    assert_eq!(b["UserPoolId"], POOL);
}

#[tokio::test]
async fn プールの_id_を誤ると_群に人が居ないに化けず_誤りにする() {
    let w = world_with(Opts {
        pool: "us-east-1_wrong",
        ..Opts::default()
    })
    .await;
    let s = sign_in(&w, PM_SUB, "pm").await;
    let (status, _, body) = get(&w, &area_path(AREA), Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(body.contains("プールが無い"), "{body}");
    // 細かい訳（プールの id）は頁に出さず、記録に残す。
    assert!(!body.contains("us-east-1_wrong"), "{body}");
}

#[tokio::test]
async fn idp_が_describe_user_pool_を持たなければ_確かめを飛ばして群を引く() {
    let w = world().await;
    w.idp
        .state
        .describe_unsupported
        .store(true, Ordering::SeqCst);
    let s = sign_in(&w, PM_SUB, "pm").await;
    let (status, _, body) = get(&w, &area_path(AREA), Some(&s.cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("bob"), "{body}");
}

#[tokio::test]
async fn idp_に届かない時の頁は_届かないとだけ出し_細かい訳は出さない() {
    let w = world_with(Opts {
        backchannel: Some("http://127.0.0.1:9/pool".to_owned()),
        ..Opts::default()
    })
    .await;
    let (status, _, body) = get(&w, "/auth/login", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(body.contains("IdP に届かない"), "{body}");
    for detail in ["127.0.0.1:9", "discovery", "openid-configuration"] {
        assert!(!body.contains(detail), "{detail}: {body}");
    }
}
