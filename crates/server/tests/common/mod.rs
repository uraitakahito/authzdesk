//! 試験の道具: authzdesk の Router を直に呼ぶ。
// 試験ごとに使う物が違う。
#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

pub mod fake;
pub mod idp;
#[allow(unused_imports)]
pub use fake::app;

pub async fn send(router: &Router, request: Request) -> (StatusCode, HeaderMap, String) {
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        parts.status,
        parts.headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

/// host の browser からの `GET`。
pub fn get(path: &str) -> Request {
    with_host("GET", path, "127.0.0.1:8805")
}

pub fn with_host(method: &str, path: &str, host: &str) -> Request {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host)
        .body(Body::empty())
        .unwrap()
}

/// 誤りの答えの型の名（header `X-Amzn-Errortype`）。
pub fn error_type(headers: &HeaderMap) -> &str {
    headers
        .get("x-amzn-errortype")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}
