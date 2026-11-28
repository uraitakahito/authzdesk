//! 使い手の資格を確かめる層（`/api/` の道の前）。`Authorization: Bearer <鍵>` の鍵の hash で表を引き、
//! やめていない資格の使い手を [`App`] として要求に付ける。無い・違う・やめた鍵は 401。
//! 資格は覚えず、問いのたびに引く（やめた鍵は、次の要求から効く）。
//! 要求ごとの締め切りは、ここで始める（資格を引く待ちも含める）。締め切りまでに表を引けなければ 503 `errors.overloaded`。
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::api::{App, Deadline};
use crate::db::Db;
use crate::errors::{Text, reply};

pub async fn auth(
    State((db, limit)): State<(Db, Duration)>,
    mut request: Request,
    next: Next,
) -> Response {
    let deadline = tokio::time::Instant::now() + limit;
    // scheme は大文字と小文字を問わない（RFC 9110）。
    let key = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, key)| key.trim())
        .filter(|k| authzdesk_core::credential::looks_like_key(k));
    let Some(key) = key else {
        return unauthorized();
    };
    let hash = authzdesk_core::credential::key_hash(key);
    match tokio::time::timeout_at(deadline, db.app_for_key_hash(&hash)).await {
        Ok(Ok(Some(app))) => {
            request.extensions_mut().insert(App(app));
            request.extensions_mut().insert(Deadline(deadline));
            next.run(request).await
        }
        Ok(Ok(None)) => unauthorized(),
        // 締め切りまでに表を引けない・接続を待ちきれない（接続が空かない）: 混んでいる（表を読めないのではない）。
        Err(_) | Ok(Err(sqlx::Error::PoolTimedOut)) => reply(
            StatusCode::SERVICE_UNAVAILABLE,
            "Unavailable",
            &Text::new("errors.overloaded"),
        ),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "資格の表を読めない");
            reply(
                StatusCode::SERVICE_UNAVAILABLE,
                "Unavailable",
                &Text::new("errors.storeUnavailable"),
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
