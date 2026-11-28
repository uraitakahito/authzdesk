//! 使い手の資格を確かめる層（`/api/` の道の前）。`Authorization: Bearer <鍵>` の鍵の hash で表を引き、
//! やめていない資格の使い手を [`App`] として要求に付ける。無い・違う・やめた鍵は 401。
//! 資格は覚えず、問いのたびに引く（やめた鍵は、次の要求から効く）。
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::api::App;
use crate::db::Db;
use crate::errors::{Text, reply};

pub async fn auth(State(db): State<Db>, mut request: Request, next: Next) -> Response {
    let key = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|k| authzdesk_core::credential::looks_like_key(k));
    let Some(key) = key else {
        return unauthorized();
    };
    match db
        .app_for_key_hash(&authzdesk_core::credential::key_hash(key))
        .await
    {
        Ok(Some(app)) => {
            request.extensions_mut().insert(App(app));
            next.run(request).await
        }
        Ok(None) => unauthorized(),
        Err(e) => {
            tracing::warn!(error = %e, "資格の表を読めない");
            reply(
                StatusCode::SERVICE_UNAVAILABLE,
                "Unavailable",
                &Text::new("errors.unavailable"),
            )
        }
    }
}

fn unauthorized() -> Response {
    let mut response = reply(
        StatusCode::UNAUTHORIZED,
        "Unauthorized",
        &Text::new("errors.unauthorized"),
    );
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        axum::http::HeaderValue::from_static("Bearer"),
    );
    response
}
