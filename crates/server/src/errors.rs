//! 画面でない答えの誤りの形。
use axum::http::{HeaderName, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// 断る訳の字（鍵と、差し込む数）。日本語の字は、鍵の字（[`ja`]）の `{{n}}` に数を入れた物。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    key: &'static str,
    n: Option<u64>,
}

impl Text {
    pub const fn new(key: &'static str) -> Self {
        Self { key, n: None }
    }

    /// 字の鍵。
    pub const fn key(&self) -> &'static str {
        self.key
    }

    /// 字の `{{n}}` に入れる数。
    pub const fn n(&self) -> Option<u64> {
        self.n
    }

    /// 字の `{{n}}` に入れる数を付ける。
    pub const fn with_n(mut self, n: u64) -> Self {
        self.n = Some(n);
        self
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = ja(self.key);
        match self.n {
            Some(n) => f.write_str(&text.replace("{{n}}", &n.to_string())),
            None => f.write_str(text),
        }
    }
}

/// 鍵の日本語の字（callboard の同じ鍵の字と同じ。`errors.origin`・`errors.method`・`errors.notFound` と、
/// 資格・判定の鍵は authzdesk の物）。
fn ja(key: &'static str) -> &'static str {
    match key {
        "errors.host" => "Host は 127.0.0.1 か localhost だけを受ける",
        "errors.origin" => "よその site のページからは書けない",
        "errors.method" => "この道は、この method を受けない",
        "errors.notFound" => "その道は無い",
        "errors.unauthorized" => "資格（Authorization: Bearer <使い手の鍵>）が無いか、違う",
        "errors.foreignArea" => "この資格の使い手の区分でない",
        "errors.overloaded" => "混んでいる。少し待ってから送り直す",
        "errors.unavailable" => "判定の係（OpenFGA）に届かない。少し待ってから送り直す",
        "errors.storeUnavailable" => "資格の表を読めない。少し待ってから送り直す",
        "errors.tooSlow.seconds" => "時間がかかりすぎた（{{n}} 秒）。少し待ってから送り直す",
        "errors.tooSlow.ms" => "時間がかかりすぎた（{{n}} ms）。少し待ってから送り直す",
        "errors.tooLarge" => "本文は {{n}} MiB まで",
        "errors.unreadableBody" => "本文を読めない",
        _ => key,
    }
}

/// 守りの層が返す誤りの答え。castlist・pagetray・callboard の誤りと同じ restJson1 の形にする:
/// header `X-Amzn-Errortype` に型の名（`kind`）、本文は JSON の `{"message":…,"code":…,"values":{…}}`。
/// `message` は日本語の字、`code` はその字の鍵、`values` は差し込む値。
pub fn reply(status: StatusCode, kind: &'static str, message: &Text) -> Response {
    let values = match message.n {
        Some(n) => serde_json::json!({ "n": n }),
        None => serde_json::json!({}),
    };
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (HeaderName::from_static("x-amzn-errortype"), kind),
        ],
        serde_json::json!({
            "message": message.to_string(),
            "code": message.key,
            "values": values,
        })
        .to_string(),
    )
        .into_response()
}
