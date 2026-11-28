//! authzdesk の server: 道具（使い手）が権限の判定を訊き、人が画面で付け外しする、権限管理のサービス。
//!
//! 今あるのは: 設定（[`config`]）・入口の守りの層（[`guard`]）・`/healthz`・画面がまだ無いことを書いた入口（`/`）と、
//! 判定の API（`POST /api/check`・`POST /api/check-batch`。資格は [`auth`]、決まりは [`check`]、OpenFGA は [`decider`]）。
//! 付け外しと記録・画面は、段ごとに足す。
mod api;
mod auth;
pub mod check;
pub mod config;
pub mod db;
pub mod decider;
mod errors;
mod generated;
pub mod grants;
mod guard;
pub mod idp;
pub mod oidc;
pub mod registry;
pub mod session;
pub mod ui;

pub use api::App;

use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::middleware;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post_service};

/// 画面の応答に付ける Content-Security-Policy。script と style は、authzdesk 自身が配る file だけを許す（callboard と同じ値）。
/// inline の script・style と JavaScript の `eval` は許さない。form を送れるのは authzdesk 自身へだけ。
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

/// 1 つの問い合わせにかけてよい長さ。過ぎれば 503 `Unavailable` で返す（castlist・pagetray・callboard と同じ）。
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// 本文の上限（axum の既定と同じ 2 MiB）。超えれば 413 `PayloadTooLarge` で返す。
pub const BODY_LIMIT: usize = 2 * 1024 * 1024;

/// 守りの層の設定。
#[derive(Clone)]
pub struct Config {
    /// 1 つの問い合わせにかけてよい長さ（既定は [`REQUEST_TIMEOUT`]。試験は短くする）。
    pub timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            timeout: REQUEST_TIMEOUT,
        }
    }
}

/// 判定の API が使う物（資格の置き場と、判定の係）。
#[derive(Clone, Debug)]
pub struct Service {
    pub db: db::Db,
    pub checker: check::Checker,
    /// 人の画面とサインイン（設定が無ければ None。画面は「サインインが設定されていない」を出す）。
    pub ui: Option<ui::Ui>,
}

/// 動かす Router。
pub fn app(service: Service) -> Router {
    app_with(service, Config::default())
}

/// 動かす Router（守りの層の設定を渡す）。
pub fn app_with(service: Service, config: Config) -> Router {
    let checker = service.checker.clone();
    let checker_batch = service.checker.clone();
    let generated =
        authzdesk_sdk::Authzdesk::builder(authzdesk_sdk::AuthzdeskConfig::builder().build())
            .get_health(api::get_health)
            .check(move |input, app, deadline| api::check(checker.clone(), input, app, deadline))
            .check_batch(move |input, app, deadline| {
                api::check_batch(checker_batch.clone(), input, app, deadline)
            })
            .build()
            .expect("どの操作にも handler がある");
    let generated = generated::Generated::new(generated);
    // 判定の道（POST だけ）を骨に渡し、その前で資格を確かめる。ほかの method・ほかの道・無い道は、手で書いた物が
    // 守りと同じ形で答える（405 errors.method・404 errors.notFound）。
    let api = Router::new()
        .route("/api/check", post_service(generated.clone()))
        .route("/api/check-batch", post_service(generated))
        .route_layer(middleware::from_fn_with_state(
            (service.db.clone(), service.checker.limits().deadline),
            auth::auth,
        ));
    let screens = ui::routes(service.db, service.checker, service.ui);
    Router::new()
        .merge(api)
        .merge(screens)
        .route("/", get(home))
        .route("/healthz", get(healthz))
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(middleware::from_fn(guard::limit))
        .layer(middleware::from_fn_with_state(
            config.timeout,
            guard::timeout,
        ))
        .layer(middleware::from_fn(guard::guard))
        // 一番外に置く。guard が断った答えにも付く。
        .layer(middleware::from_fn(guard::stamp))
}

/// 入口の HTML。画面はまだ無い（inline の script・style は書かない。[`CSP`] が断る）。
const HOME: &str = "<!doctype html>
<html lang=\"ja\">
<head>
<meta charset=\"utf-8\">
<title>authzdesk</title>
</head>
<body>
<h1>authzdesk</h1>
<p>画面はまだ有りません。</p>
</body>
</html>
";

/// `GET /`: 入口。
async fn home() -> Html<&'static str> {
    Html(HOME)
}

/// 無い道: 守りの層と同じ形の誤りで返す。
async fn not_found() -> Response {
    errors::reply(
        StatusCode::NOT_FOUND,
        "NotFound",
        &errors::Text::new("errors.notFound"),
    )
}

/// 在る道に、受けない method で来た: 守りの層と同じ形の誤りで返す（axum が `Allow` を付ける）。
async fn method_not_allowed() -> Response {
    errors::reply(
        StatusCode::METHOD_NOT_ALLOWED,
        "MethodNotAllowed",
        &errors::Text::new("errors.method"),
    )
}

/// `GET /healthz`: authzdesk 自身が生きているか（castlist・pagetray・callboard の `/healthz` と同じ形）。呼ぶ先（OpenFGA）には依らない。
async fn healthz() -> Response {
    let now = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    let body = serde_json::json!({
        "status": "ok",
        "version": authzdesk_core::VERSION,
        "now": now,
    });
    (
        [(header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}
