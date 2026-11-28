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
    // まだ空の実装（段 2 の試験の後に足す）。
    let _ = (db, unauthorized);
    request.extensions_mut().insert(App(String::new()));
    next.run(request).await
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
