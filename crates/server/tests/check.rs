//! 判定の API の道筋（偽の判定の係）。資格・よその使い手の区分・定義の検査・一括の順と項目の誤り・背圧と締め切り。
//! 本物の OpenFGA に当てる試験は tests/openfga.rs。
mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use authzdesk::check::Limits;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use common::fake::{Fake, service};
use common::{error_type, send};
use serde_json::{Value, json};

const APP: &str = "webcapture";
const AREA: &str = "webcapture/acme/robots-exemptions";
const ALICE: &str = "user:idp/alice";

/// 資格を 1 つ足した Router と、その鍵。
async fn setup(fake: Arc<Fake>, limits: Limits) -> (axum::Router, authzdesk::Service, String) {
    let service = service(fake, limits).await;
    let key = authzdesk_core::credential::new_key();
    service
        .db
        .add_credential(APP, &authzdesk_core::credential::key_hash(&key))
        .await
        .unwrap();
    (authzdesk::app(service.clone()), service, key)
}

fn allowing(subjects: &[&str]) -> Fake {
    Fake {
        allowed: subjects.iter().map(|s| (*s).to_owned()).collect(),
        ..Fake::default()
    }
}

fn post(path: &str, body: &Value, key: Option<&str>) -> Request<Body> {
    let mut request = Request::post(path)
        .header(header::HOST, "127.0.0.1:8805")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(key) = key {
        request = request.header(header::AUTHORIZATION, format!("Bearer {key}"));
    }
    request.body(Body::from(body.to_string())).unwrap()
}

fn question(subject: &str, relation: &str, area: &str) -> Value {
    json!({"subject": subject, "relation": relation, "area": area})
}

async fn call(
    app: &axum::Router,
    path: &str,
    body: &Value,
    key: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let (status, headers, text) = send(app, post(path, body, key)).await;
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, headers, json)
}

#[tokio::test]
async fn 資格が無い_違う_やめた鍵は_401() {
    let (app, service, key) = setup(Arc::new(allowing(&[ALICE])), Limits::default()).await;
    let body = question(ALICE, "can_view", AREA);
    let other = authzdesk_core::credential::new_key();
    for (name, auth) in [
        ("無い", None),
        ("形が違う", Some("nope".to_owned())),
        ("表に無い", Some(other)),
    ] {
        let (status, headers, json) = call(&app, "/api/check", &body, auth.as_deref()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{name}: {json}");
        assert_eq!(error_type(&headers), "Unauthorized", "{name}");
        assert_eq!(json["code"], "errors.unauthorized", "{name}");
        assert_eq!(headers.get(header::WWW_AUTHENTICATE).unwrap(), "Bearer");
    }
    // Bearer でない書き方も断る。
    let request = Request::post("/api/check")
        .header(header::HOST, "127.0.0.1")
        .header(header::AUTHORIZATION, format!("Basic {key}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    assert_eq!(send(&app, request).await.0, StatusCode::UNAUTHORIZED);

    // やめた鍵は、次の要求から 401（資格を覚えない）。
    assert_eq!(
        call(&app, "/api/check", &body, Some(&key)).await.0,
        StatusCode::OK
    );
    assert!(
        service
            .db
            .revoke_credential(&authzdesk_core::credential::key_hash(&key))
            .await
            .unwrap()
    );
    let (status, _, json) = call(&app, "/api/check", &body, Some(&key)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{json}");
    // 一括の道も同じ。
    let batch = json!({"checks": [body]});
    assert_eq!(
        call(&app, "/api/check-batch", &batch, Some(&key)).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn 許す主体は_true_ほかは_false() {
    let (app, _, key) = setup(Arc::new(allowing(&[ALICE])), Limits::default()).await;
    for relation in ["can_view", "can_edit", "can_manage"] {
        let (status, _, json) = call(
            &app,
            "/api/check",
            &question(ALICE, relation, AREA),
            Some(&key),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json, json!({"allowed": true}));
        let (status, _, json) = call(
            &app,
            "/api/check",
            &question("user:idp/bob", relation, AREA),
            Some(&key),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json, json!({"allowed": false}));
    }
}

#[tokio::test]
async fn よその使い手の区分は_403_で_openfga_に訊かない() {
    let fake = Arc::new(allowing(&[ALICE]));
    let (app, _, key) = setup(fake.clone(), Limits::default()).await;
    let (status, headers, json) = call(
        &app,
        "/api/check",
        &question(ALICE, "can_view", "pagetray/ai/pages"),
        Some(&key),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{json}");
    assert_eq!(error_type(&headers), "Forbidden");
    assert_eq!(json["code"], "errors.foreignArea");
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn 定義に合わない問いは_400_区分の名は_251_字まで() {
    let (app, _, key) = setup(Arc::new(allowing(&[ALICE])), Limits::default()).await;
    // 63 + 1 + 123 + 1 + 63 = 251 字（OpenFGA の object の上限 256 から area: の 5 字を引いた長さ）。
    let longest = format!("{}/{}/{}", "a".repeat(63), "b".repeat(123), "c".repeat(63));
    assert_eq!(longest.len(), 251);
    let (status, _, json) = call(
        &app,
        "/api/check",
        &question(ALICE, "can_view", &longest),
        Some(&key),
    )
    .await;
    // 区分の頭は aaa… なので、よその使い手の区分（403）。定義の検査は通った。
    assert_eq!(status, StatusCode::FORBIDDEN, "{json}");
    let too_long = format!("{}/{}/{}", "a".repeat(63), "b".repeat(124), "c".repeat(63));
    assert_eq!(too_long.len(), 252);
    for (name, body) in [
        ("252 字の区分", question(ALICE, "can_view", &too_long)),
        ("元の関係", question(ALICE, "viewer", AREA)),
        ("主体の形", question("alice", "can_view", AREA)),
        (
            "組が . で始まる",
            question(ALICE, "can_view", "webcapture/../x"),
        ),
        ("区分の名の形", question(ALICE, "can_view", "webcapture")),
    ] {
        let (status, headers, json) = call(&app, "/api/check", &body, Some(&key)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {json}");
        assert_eq!(error_type(&headers), "ValidationException", "{name}");
    }
}

#[tokio::test]
async fn 一括は問いの順に答え_よその区分と答えの無い項目は項目の誤り() {
    let fake = Arc::new(Fake {
        allowed: vec![ALICE.to_owned()],
        // 訊いた中の 3 つ目（下の 4 つ目の問い）を、OpenFGA が答えなかった形にする。
        unavailable_at: Some(2),
        ..Fake::default()
    });
    let (app, _, key) = setup(fake.clone(), Limits::default()).await;
    let batch = json!({"checks": [
        question(ALICE, "can_view", AREA),
        question("user:idp/bob", "can_view", AREA),
        question(ALICE, "can_view", "pagetray/ai/pages"),
        question(ALICE, "can_edit", AREA),
        question(ALICE, "can_view", AREA),
    ]});
    let (status, _, json) = call(&app, "/api/check-batch", &batch, Some(&key)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(
        json["results"],
        json!([
            {"allowed": true},
            {"allowed": false},
            {"error": {"code": "errors.foreignArea", "message": "この資格の使い手の区分でない"}},
            {"error": {"code": "errors.unavailable", "message": "判定の係（OpenFGA）に届かない。少し待ってから送り直す"}},
            {"allowed": true},
        ])
    );
    // よその区分は訊かないので、OpenFGA に行ったのは 4 件を 1 回。
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    assert_eq!(fake.peak.load(Ordering::SeqCst), 4);

    for (name, body) in [
        ("空", json!({"checks": []})),
        (
            "51 件",
            json!({"checks": vec![question(ALICE, "can_view", AREA); 51]}),
        ),
    ] {
        let (status, _, json) = call(&app, "/api/check-batch", &body, Some(&key)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {json}");
    }
    let (status, _, _) = call(
        &app,
        "/api/check-batch",
        &json!({"checks": vec![question(ALICE, "can_view", AREA); 50]}),
        Some(&key),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

/// 同時に送り、答えの状態と code と、かかった時間を返す。
async fn together(
    app: &axum::Router,
    key: &str,
    bodies: Vec<(&'static str, Value)>,
) -> Vec<(StatusCode, String, Duration)> {
    let tasks: Vec<_> = bodies
        .into_iter()
        .map(|(path, body)| {
            let app = app.clone();
            let key = key.to_owned();
            tokio::spawn(async move {
                let started = Instant::now();
                let (status, _, json) = call(&app, path, &body, Some(&key)).await;
                (
                    status,
                    json["code"].as_str().unwrap_or("").to_owned(),
                    started.elapsed(),
                )
            })
        })
        .collect();
    let mut out = Vec::new();
    for task in tasks {
        out.push(task.await.unwrap());
    }
    out
}

fn count(results: &[(StatusCode, String, Duration)], status: StatusCode, code: &str) -> usize {
    results
        .iter()
        .filter(|(s, c, _)| *s == status && c == code)
        .count()
}

#[tokio::test]
async fn 受け入れの上限を越えた問いは_待たずに_overloaded_で_openfga_の枠は件数で越えない() {
    let fake = Arc::new(Fake {
        allowed: vec![ALICE.to_owned()],
        delay: Duration::from_millis(300),
        ..Fake::default()
    });
    let limits = Limits {
        max_inflight: 4,
        openfga_concurrency: 2,
        deadline: Duration::from_millis(1500),
    };
    let (app, _, key) = setup(fake.clone(), limits).await;
    let results = together(
        &app,
        &key,
        vec![("/api/check", question(ALICE, "can_view", AREA)); 6],
    )
    .await;
    assert_eq!(count(&results, StatusCode::OK, ""), 4, "{results:?}");
    assert_eq!(
        count(
            &results,
            StatusCode::SERVICE_UNAVAILABLE,
            "errors.overloaded"
        ),
        2,
        "{results:?}"
    );
    // 断った物は待たない。
    for (status, _, took) in &results {
        if *status == StatusCode::SERVICE_UNAVAILABLE {
            assert!(*took < Duration::from_millis(200), "{took:?}");
        }
    }
    // 偽の OpenFGA が同時に受けた件数は、枠の 2 を越えない。
    assert_eq!(fake.peak.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn 一括は件数で数える() {
    let fake = Arc::new(Fake {
        allowed: vec![ALICE.to_owned()],
        delay: Duration::from_millis(400),
        ..Fake::default()
    });
    let limits = Limits {
        max_inflight: 50,
        openfga_concurrency: 50,
        deadline: Duration::from_millis(1500),
    };
    let (app, _, key) = setup(fake.clone(), limits).await;
    let results = together(
        &app,
        &key,
        vec![
            (
                "/api/check-batch",
                json!({"checks": vec![question(ALICE, "can_view", AREA); 50]}),
            ),
            ("/api/check", question(ALICE, "can_view", AREA)),
        ],
    )
    .await;
    // 一括の 50 件で受け入れが埋まるので、後から来た 1 件は混んでいる。どちらが先に入るかは決まらないので、数で見る。
    assert_eq!(count(&results, StatusCode::OK, ""), 1, "{results:?}");
    assert_eq!(
        count(
            &results,
            StatusCode::SERVICE_UNAVAILABLE,
            "errors.overloaded"
        ),
        1,
        "{results:?}"
    );
    assert!(fake.peak.load(Ordering::SeqCst) <= 50);
}

#[tokio::test]
async fn openfga_の答えが締め切りを過ぎれば_締め切りの内に_503_unavailable() {
    let fake = Arc::new(Fake {
        allowed: vec![ALICE.to_owned()],
        delay: Duration::from_secs(3),
        ..Fake::default()
    });
    let limits = Limits {
        deadline: Duration::from_millis(500),
        ..Limits::default()
    };
    let (app, _, key) = setup(fake, limits).await;
    let started = Instant::now();
    let (status, _, json) = call(
        &app,
        "/api/check",
        &question(ALICE, "can_view", AREA),
        Some(&key),
    )
    .await;
    let took = started.elapsed();
    // 403 でも false でもなく、判定できなかった。
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{json}");
    assert_eq!(json["code"], "errors.unavailable");
    assert!(
        took < Duration::from_millis(900),
        "締め切りの内に返らない: {took:?}"
    );
}

#[tokio::test]
async fn openfga_の枠を締め切りまでに取れなければ_overloaded() {
    // 枠を持つ側の締め切りを、待つ側より遅くして、待つ側が枠の待ちで尽きる形を作る（道を通すと締め切りが同じ長さになるので、
    // 判定の係を直に呼ぶ）。
    let fake = Arc::new(Fake {
        allowed: vec![ALICE.to_owned()],
        delay: Duration::from_millis(1500),
        ..Fake::default()
    });
    let checker = authzdesk::check::Checker::new(
        fake,
        Limits {
            openfga_concurrency: 1,
            ..Limits::default()
        },
    );
    let q = vec![authzdesk::decider::Question {
        subject: ALICE.to_owned(),
        relation: "can_view".to_owned(),
        area: AREA.to_owned(),
    }];
    let holder = {
        let checker = checker.clone();
        let q = q.clone();
        tokio::spawn(async move {
            checker
                .decide(
                    APP,
                    &q,
                    tokio::time::Instant::now() + Duration::from_secs(3),
                    false,
                )
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    let started = Instant::now();
    let waiter = checker
        .decide(
            APP,
            &q,
            tokio::time::Instant::now() + Duration::from_millis(300),
            false,
        )
        .await;
    assert_eq!(waiter, Err(authzdesk::check::Refusal::Overloaded));
    assert!(
        started.elapsed() < Duration::from_millis(600),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        holder.await.unwrap(),
        Ok(vec![authzdesk::check::Outcome::Allowed(true)])
    );
}

#[tokio::test]
async fn openfga_に届かなければ_503_unavailable() {
    let fake = Arc::new(Fake {
        fail: true,
        ..Fake::default()
    });
    let (app, _, key) = setup(fake, Limits::default()).await;
    let (status, headers, json) = call(
        &app,
        "/api/check",
        &question(ALICE, "can_view", AREA),
        Some(&key),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{json}");
    assert_eq!(error_type(&headers), "Unavailable");
    assert_eq!(json["code"], "errors.unavailable");
    let batch = json!({"checks": [question(ALICE, "can_view", AREA)]});
    let (status, _, json) = call(&app, "/api/check-batch", &batch, Some(&key)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{json}");
    assert_eq!(json["code"], "errors.unavailable");
}

#[tokio::test]
async fn 資格の表が塞がっていても_締め切りの内に_503_overloaded() {
    let fake = Arc::new(allowing(&[ALICE]));
    let limits = Limits {
        deadline: Duration::from_millis(300),
        ..Limits::default()
    };
    let (app, service, key) = setup(fake, limits).await;
    // memory の上の DB は接続が 1 本なので、それを握って資格を引けなくする。
    let held = service.db.hold().await;
    let started = Instant::now();
    let (status, headers, json) = call(
        &app,
        "/api/check",
        &question(ALICE, "can_view", AREA),
        Some(&key),
    )
    .await;
    let took = started.elapsed();
    drop(held);
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{json}");
    assert_eq!(error_type(&headers), "Unavailable");
    assert_eq!(json["code"], "errors.overloaded");
    assert!(
        took < Duration::from_millis(600),
        "締め切りの内に返らない: {took:?}"
    );
}

#[tokio::test]
async fn 既定の締め切りでも_接続を待ちきれなければ_overloaded() {
    // 既定の締め切り（1.5 秒）では、接続の待ち（500 ms）が先に尽きる。それも混んでいる扱い（表を読めないのではない）。
    let (app, service, key) = setup(Arc::new(allowing(&[ALICE])), Limits::default()).await;
    let held = service.db.hold().await;
    let started = Instant::now();
    let (status, _, json) = call(
        &app,
        "/api/check",
        &question(ALICE, "can_view", AREA),
        Some(&key),
    )
    .await;
    let took = started.elapsed();
    drop(held);
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{json}");
    assert_eq!(json["code"], "errors.overloaded");
    assert!(took < Duration::from_millis(1500), "{took:?}");
}

#[tokio::test]
async fn 一括は自分の区分の問いが_1_つでも_一括の道で訊く() {
    let fake = Arc::new(allowing(&[ALICE]));
    let (app, _, key) = setup(fake.clone(), Limits::default()).await;
    let batch = json!({"checks": [
        question(ALICE, "can_view", "pagetray/ai/pages"),
        question(ALICE, "can_view", AREA),
    ]});
    let (status, _, json) = call(&app, "/api/check-batch", &batch, Some(&key)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(fake.batch_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    // 1 件の check は、一括の道を通らない。
    let (status, _, _) = call(
        &app,
        "/api/check",
        &question(ALICE, "can_view", AREA),
        Some(&key),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fake.batch_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn 判定の道は_post_だけで_ほかの_method_は守りと同じ形の_405() {
    let (app, _, key) = setup(Arc::new(allowing(&[ALICE])), Limits::default()).await;
    for path in ["/api/check", "/api/check-batch"] {
        for method in ["GET", "PUT", "DELETE"] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header(header::HOST, "127.0.0.1:8805")
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .body(Body::empty())
                .unwrap();
            let (status, headers, text) = send(&app, request).await;
            assert_eq!(
                status,
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path}: {text}"
            );
            assert_eq!(error_type(&headers), "MethodNotAllowed", "{method} {path}");
            let json: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(json["code"], "errors.method");
            assert!(
                headers
                    .get(header::ALLOW)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .contains("POST")
            );
        }
    }
}

#[tokio::test]
async fn bearer_の字は大文字と小文字を問わない() {
    let (app, _, key) = setup(Arc::new(allowing(&[ALICE])), Limits::default()).await;
    for scheme in ["bearer", "BEARER", "Bearer"] {
        let request = Request::post("/api/check")
            .header(header::HOST, "127.0.0.1")
            .header(header::AUTHORIZATION, format!("{scheme} {key}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(question(ALICE, "can_view", AREA).to_string()))
            .unwrap();
        assert_eq!(send(&app, request).await.0, StatusCode::OK, "{scheme}");
    }
}
