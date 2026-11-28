//! 守りの層の振る舞い（castlist・pagetray・callboard の守りと同じ決まり）。どの道（入口・/healthz・無い道）の前でも効く。
//! - 断る答えは restJson1 の形（header `X-Amzn-Errortype` と、本文の JSON の `message`・`code`・`values`）。
//!   種類は `Forbidden`（403）・`NotFound`（404）・`MethodNotAllowed`（405）・`PayloadTooLarge`（413）・`Unavailable`（503）。
//! - Host と Origin・書く method・HEAD（GET と同じに答え、本文を捨てる）・本文の上限・時間切れ・どの答えにも付ける header。
mod common;

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use common::{error_type, get, send, with_host};
use serde_json::Value;

/// 断る答えの形: 種類の header・JSON の本文・`message` の字・`code`（字の鍵）と `values`（差し込む値）。`message` と `code` を返す。
fn refused(headers: &HeaderMap, body: &str, kind: &str) -> (String, String) {
    assert_eq!(error_type(headers), kind, "{body}");
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json"),
        "{body}"
    );
    let json: Value = serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"));
    let message = json["message"].as_str().unwrap_or_else(|| panic!("{body}"));
    let code = json["code"].as_str().unwrap_or_else(|| panic!("{body}"));
    assert!(json["values"].is_object(), "{body}");
    assert_eq!(json.as_object().unwrap().len(), 3, "{body}");
    (message.to_owned(), code.to_owned())
}

#[tokio::test]
async fn 外の_host_は_どの道でも_forbidden_の形で断る() {
    let app = common::app().await;
    for path in ["/healthz", "/", "/no/such"] {
        let (status, headers, body) = send(&app, with_host("GET", path, "evil.example")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
        let (message, code) = refused(&headers, &body, "Forbidden");
        assert_eq!(
            message, "Host は 127.0.0.1 か localhost だけを受ける",
            "{path}"
        );
        assert_eq!(code, "errors.host", "{path}");
        // 断った答えにも、型の推し量りを止める header が付く（一番外）。
        assert_eq!(
            headers.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
            "nosniff"
        );
    }
    // 名の頭や後ろが同じだけの Host も断る。
    for host in ["127.0.0.1.evil.example", "localhost.evil.example:8805"] {
        let (status, _, body) = send(&app, with_host("GET", "/healthz", host)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{host}: {body}");
    }
    // Host の無い要求も断る。
    let request = Request::get("/healthz").body(Body::empty()).unwrap();
    let (status, headers, body) = send(&app, request).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    refused(&headers, &body, "Forbidden");
}

#[tokio::test]
async fn localhost_と_127_0_0_1_は_port_を問わず受ける() {
    let app = common::app().await;
    for host in [
        "localhost:8805",
        "127.0.0.1:8805",
        "localhost:9999",
        "127.0.0.1",
        "localhost",
    ] {
        let (status, _, body) = send(&app, with_host("GET", "/healthz", host)).await;
        assert_eq!(status, StatusCode::OK, "{host}: {body}");
    }
}

fn write(method: &str, path: &str, origin: Option<&str>) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "127.0.0.1:8805");
    if let Some(origin) = origin {
        request = request.header(header::ORIGIN, origin);
    }
    request.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn よその_origin_の付いた書く要求は_forbidden_の形で断り_読む要求は通す() {
    let app = common::app().await;
    for method in ["POST", "PUT", "DELETE", "PATCH"] {
        // よその site・port の違う自分の名・https・null（file や sandbox の iframe から）・名の頭が同じだけの物。
        for origin in [
            "http://evil.example",
            "http://127.0.0.1:9999",
            "http://localhost:8805",
            "https://127.0.0.1:8805",
            "null",
            "http://127.0.0.1:8805.evil.example",
        ] {
            for path in ["/", "/healthz", "/no/such"] {
                let (status, headers, body) = send(&app, write(method, path, Some(origin))).await;
                assert_eq!(
                    status,
                    StatusCode::FORBIDDEN,
                    "{method} {path} {origin}: {body}"
                );
                let (message, code) = refused(&headers, &body, "Forbidden");
                assert_eq!(message, "よその site のページからは書けない");
                assert_eq!(code, "errors.origin");
            }
        }
    }
    // 読む要求は、よその Origin でも通す（CORS の header は付けないので、よそのページは答えを読めない）。
    for method in ["GET", "HEAD"] {
        let request = write(method, "/healthz", Some("http://evil.example"));
        assert_eq!(send(&app, request).await.0, StatusCode::OK, "{method}");
    }
}

#[tokio::test]
async fn 自分の_origin_か_origin_の無い書く要求は_守りを通り_道の答えになる() {
    let app = common::app().await;
    // 書く道はまだ無いので、守りを通った要求は、在る道では 405・無い道では 404 の、守りと同じ形の誤りになる。
    for origin in [None, Some("http://127.0.0.1:8805")] {
        for method in ["POST", "PUT", "DELETE", "PATCH"] {
            let (status, headers, body) = send(&app, write(method, "/healthz", origin)).await;
            assert_eq!(
                status,
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {origin:?}: {body}"
            );
            let (message, code) = refused(&headers, &body, "MethodNotAllowed");
            assert_eq!(message, "この道は、この method を受けない");
            assert_eq!(code, "errors.method");
            let allow = headers.get(header::ALLOW).unwrap().to_str().unwrap();
            assert!(allow.contains("GET"), "{allow}");
            assert!(!allow.contains(method), "{allow}");

            let (status, headers, body) = send(&app, write(method, "/no/such", origin)).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {origin:?}: {body}");
            let (message, code) = refused(&headers, &body, "NotFound");
            assert_eq!(message, "その道は無い");
            assert_eq!(code, "errors.notFound");
        }
    }
}

#[tokio::test]
async fn 入口は_題と_サインインが設定されていないことを書いた_html_で_inline_の_script_と_style_は無い()
 {
    let (status, headers, body) = send(&common::app().await, get("/")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "text/html; charset=utf-8"
    );
    assert!(body.contains("<title>authzdesk</title>"), "{body}");
    assert!(body.contains("サインインが設定されていない"), "{body}");
    assert!(!body.contains("<script"), "{body}");
    assert!(!body.contains("<style"), "{body}");
    assert!(!body.contains("style="), "{body}");
}

#[tokio::test]
async fn 無い道は_404() {
    let app = common::app().await;
    for path in ["/no/such", "/healthz/", "/index.html"] {
        let (status, headers, body) = send(&app, get(path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body}");
        refused(&headers, &body, "NotFound");
    }
    // 守りは、無い道の前でも効く。
    let (status, _, _) = send(&app, with_host("GET", "/no/such", "evil.example")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn head_は_get_と同じ状態と_header_で_本文なし() {
    let app = common::app().await;
    // 3 つ目は、本文に今の時刻（/healthz の now）が入るか。時刻の字は長さが替わりうるので、その道では Content-Length が
    // 有ることだけを見て、同じ長さは時刻の無い道で見る。
    for (path, content_type, timed) in [
        ("/healthz", "application/json", true),
        ("/", "text/html; charset=utf-8", false),
    ] {
        let (status, headers, body) = send(&app, with_host("HEAD", path, "127.0.0.1:8805")).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert!(body.is_empty(), "{path}: {body}");
        let (_, get_headers, get_body) = send(&app, get(path)).await;
        assert!(!get_body.is_empty(), "{path}");
        if timed {
            assert!(headers.get(header::CONTENT_LENGTH).is_some(), "{path}");
        } else {
            assert_eq!(
                headers.get(header::CONTENT_LENGTH).unwrap(),
                &get_body.len().to_string(),
                "{path}"
            );
            assert_eq!(
                headers.get(header::CONTENT_LENGTH),
                get_headers.get(header::CONTENT_LENGTH),
                "{path}"
            );
        }
        assert_eq!(
            headers.get(header::CONTENT_TYPE).unwrap(),
            content_type,
            "{path}"
        );
    }
    // 無い道の HEAD も、GET と同じ 404。
    for method in ["HEAD", "GET"] {
        let (status, _, _) = send(&app, with_host(method, "/no/such", "127.0.0.1:8805")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}");
    }
}

#[test]
fn 時間切れは_5_秒_本文の上限は_2_mib() {
    assert_eq!(authzdesk::REQUEST_TIMEOUT, Duration::from_secs(5));
    assert_eq!(authzdesk::BODY_LIMIT, 2 * 1024 * 1024);
    assert_eq!(
        authzdesk::Config::default().timeout,
        authzdesk::REQUEST_TIMEOUT
    );
}

/// 本文の付いた `GET`（書く道はまだ無いので、本文の上限と時間切れは読む道で見る）。
fn get_with(body: Body) -> Request<Body> {
    Request::get("/healthz")
        .header(header::HOST, "127.0.0.1:8805")
        .body(body)
        .unwrap()
}

#[tokio::test]
async fn 上限までの本文は読み_超えた本文は_payload_too_large_の形で断る() {
    let app = common::app().await;
    let body = vec![b' '; authzdesk::BODY_LIMIT];
    let (status, _, answer) = send(&app, get_with(Body::from(body))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    let body = vec![b' '; authzdesk::BODY_LIMIT + 1];
    let (status, headers, answer) = send(&app, get_with(Body::from(body))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{answer}");
    let (message, code) = refused(&headers, &answer, "PayloadTooLarge");
    assert_eq!(message, "本文は 2 MiB まで");
    assert_eq!(code, "errors.tooLarge");
    let json: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(json["values"], serde_json::json!({"n": 2}));
}

/// 長さを前に言わない本文（chunked で送られた物と同じ）。
struct Chunks(VecDeque<Bytes>);

impl http_body::Body for Chunks {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, Self::Error>>> {
        Poll::Ready(self.0.pop_front().map(|b| Ok(http_body::Frame::data(b))))
    }
}

#[tokio::test]
async fn 長さを言わない本文も_上限を超えれば断る() {
    let body = Bytes::from(vec![b' '; authzdesk::BODY_LIMIT + 1]);
    let chunks = Chunks(
        (0..body.len())
            .step_by(64 * 1024)
            .map(|at| body.slice(at..(at + 64 * 1024).min(body.len())))
            .collect(),
    );
    let (status, headers, answer) = send(&common::app().await, get_with(Body::new(chunks))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{answer}");
    refused(&headers, &answer, "PayloadTooLarge");
}

/// 決めた長さの間、何も届かない本文（送り手が本文を送り終えない形）。
struct Stalled(Pin<Box<tokio::time::Sleep>>);

impl Stalled {
    fn body(wait: Duration) -> Body {
        Body::new(Self(Box::pin(tokio::time::sleep(wait))))
    }
}

impl http_body::Body for Stalled {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, Self::Error>>> {
        self.0.as_mut().poll(cx).map(|()| None)
    }
}

#[tokio::test]
async fn 時間切れを過ぎた問い合わせは_unavailable_の形で返す() {
    // 試験では時間切れを短くし、本文を 3 秒届かせない（その前に時間切れになる）。長さの字は、秒で割り切れれば秒、ほかは ms。
    for (timeout, word, code, n) in [
        (
            Duration::from_millis(200),
            "200 ms",
            "errors.tooSlow.ms",
            200,
        ),
        (Duration::from_secs(1), "1 秒", "errors.tooSlow.seconds", 1),
    ] {
        let app = authzdesk::app_with(
            common::fake::service(
                std::sync::Arc::new(common::fake::Fake::default()),
                Default::default(),
            )
            .await,
            authzdesk::Config { timeout },
        );
        let started = Instant::now();
        let (status, headers, body) =
            send(&app, get_with(Stalled::body(Duration::from_secs(3)))).await;
        let took = started.elapsed();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        let (message, got) = refused(&headers, &body, "Unavailable");
        assert_eq!(
            message,
            format!("時間がかかりすぎた（{word}）。少し待ってから送り直す")
        );
        assert_eq!(got, code);
        let json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["values"], serde_json::json!({"n": n}));
        assert!(
            took >= timeout && took < Duration::from_millis(2500),
            "本文が届く（3 秒）より前に、時間切れで答える: {took:?}"
        );
    }
}

#[tokio::test]
async fn どの答えにも_nosniff_を付け_画面は_referrer_を同じ_origin_だけに_ほかは_no_referrer_で_画面には_csp_を付ける()
 {
    let app = common::app().await;
    for (path, html) in [("/", true), ("/healthz", false), ("/no/such", false)] {
        let (_, headers, _) = send(&app, get(path)).await;
        assert_eq!(
            headers.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
            "nosniff",
            "{path}"
        );
        // 画面は same-origin（no-referrer だと、ブラウザは同じ origin への form の POST にも Origin: null を付ける）。
        assert_eq!(
            headers.get(header::REFERRER_POLICY).unwrap(),
            if html { "same-origin" } else { "no-referrer" },
            "{path}"
        );
        let csp = headers
            .get(header::CONTENT_SECURITY_POLICY)
            .map(|v| v.to_str().unwrap());
        if html {
            // callboard と同じ値（inline の script・style と eval を許さない・form は自分へだけ）。
            assert_eq!(
                csp,
                Some(
                    "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
                ),
                "{path}"
            );
            assert_eq!(csp, Some(authzdesk::CSP));
        } else {
            assert_eq!(csp, None, "{path}");
        }
    }
}
