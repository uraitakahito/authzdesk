//! `GET /healthz`: authzdesk 自身が生きているか。
mod common;

use axum::http::{StatusCode, header};
use common::{get, send};
use serde_json::Value;

#[tokio::test]
async fn healthz_は_ok_とバージョンと今の時刻を_json_で返す() {
    let (status, headers, body) = send(&common::app().await, get("/healthz")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/json"
    );
    let json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["status"], "ok");
    assert_eq!(json["version"], env!("CARGO_PKG_VERSION"));
    let now = json["now"].as_str().unwrap();
    assert!(
        time::OffsetDateTime::parse(now, &time::format_description::well_known::Rfc3339).is_ok(),
        "{now}"
    );
    assert_eq!(json.as_object().unwrap().len(), 3, "{body}");
}
