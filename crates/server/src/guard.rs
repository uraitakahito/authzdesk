//! 守りの層。どの道（入口・/healthz・無い道）の前にも、外から順に掛ける（[`crate::app_with`]）:
//!
//! 1. [`stamp`]: どの答えにも型の推し量りを止める header などを付ける（断った答えにも付く）。
//! 2. [`guard`]: `Host`・`Origin`・method で断る。`HEAD` は `GET` と同じに答え、本文を捨てる。
//! 3. [`timeout`]: 答えの頭までに時間がかかりすぎれば 503。
//! 4. [`limit`]: 本文を上限まで読む。超えれば 413。
//!
//! castlist・pagetray・callboard の守りと同じ決まり（authzdesk も browser に画面を出す所なので、同じ守りを自分の入口に持つ）。
//! 違いは 1 つ: authzdesk は自分の画面から付け外しを書く（段 4）ので、書く要求の `Origin` は、
//! authzdesk 自身の origin（`http://<Host>`）だけを受ける。よその origin・`null` は断る。
//! 断る答えは [`reply`] の形。[`guard`] が断った要求は、記録に 1 行残す（問い合わせごとの行は出さない）。
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use http_body_util::{BodyExt, LengthLimitError, Limited};

use crate::errors::{Text, reply};
use crate::{BODY_LIMIT, CSP};

/// host（authzdesk を動かす機械）の中からの要求だけを受ける。
/// - `Host` が 127.0.0.1・localhost でなければ断る（外の site が名前を付け替えて届ける要求を防ぐ）。
/// - `GET`・`HEAD` のほかの要求に `Origin` が付いていて、それが authzdesk 自身の origin（`http://` と `Host` の値）で
///   なければ 403（よその site のページからは書かせない）。`Origin` の無い要求（使い手の process・`curl`）は通す。
///
/// `HEAD` は `GET` にして通し、答えの本文を捨てる（状態と header は `GET` と同じ）。
pub async fn guard(request: Request, next: Next) -> Response {
    // まだ空の実装（段 1a の試験の後に足す）。
    let _ = (same_origin, refused);
    next.run(request).await
}

/// `Origin` が、要求の `Host` から作った authzdesk 自身の origin（`http://<Host>`）と字で同じか。
/// authzdesk は TLS を自分で持たない（host の中の口だけで答える）ので、`https://` は受けない。
fn same_origin(origin: &HeaderValue, host: Option<&HeaderValue>) -> bool {
    let (Ok(origin), Some(Ok(host))) = (origin.to_str(), host.map(HeaderValue::to_str)) else {
        return false;
    };
    origin
        .strip_prefix("http://")
        .is_some_and(|rest| rest.eq_ignore_ascii_case(host))
}

/// 断った要求を、記録に 1 行残す（訳・method・道・`Host`・`Origin`）。問い合わせごとの行は出さないので、
/// 「画面が 403 になる」時に訳を引けるのは、この行だけ。
fn refused(reason: &str, request: &Request) {
    let header = |name| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    tracing::info!(
        reason,
        method = %request.method(),
        path = %request.uri().path(),
        host = header(header::HOST),
        origin = header(header::ORIGIN),
        "refused"
    );
}

/// `limit` の内に答えの頭を返せなければ、503 で返す（待っている物は捨てる）。
pub async fn timeout(State(limit): State<Duration>, request: Request, next: Next) -> Response {
    let _ = (limit, too_slow);
    next.run(request).await
}

/// 時間切れの訳。長さは、秒で割り切れれば秒、ほかは ms（単位が違うので、鍵を分ける）。
fn too_slow(d: Duration) -> Text {
    if d.subsec_nanos() == 0 {
        Text::new("errors.tooSlow.seconds").with_n(d.as_secs())
    } else {
        Text::new("errors.tooSlow.ms").with_n(u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }
}

/// 本文を [`BODY_LIMIT`] まで読んでから通す。超えれば 413 で断る（`Content-Length` の有る無しを問わない）。
pub async fn limit(request: Request, next: Next) -> Response {
    next.run(request).await
}

/// どの答えにも、型の推し量りを止める header と、referrer を送らせない header を付け、画面（HTML）の答えには CSP を付ける。
pub async fn stamp(request: Request, next: Next) -> Response {
    next.run(request).await
}
