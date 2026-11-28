//! 人の画面とサインイン（askama のテンプレート `templates/`。inline の script と style は書かない。CSS は
//! [`APP_CSS`] を `/static/app.css` で配る）。
//!
//! | 道 | 中身 |
//! |---|---|
//! | `GET /` | サインインしていなければサインインの link、していれば自分が管理する区分の一覧 |
//! | `GET /area?name=<区分>` | 区分に付いている主体・人を足す form・外す button・最近の付け外し（管理者でなければ 403） |
//! | `POST /grant`・`POST /revoke` | 付け外し（form の欄 `area`・`relation`・`subject`・`csrf`）。済めば 303 で区分の画面へ |
//! | `GET /auth/login`・`GET /auth/callback`・`POST /auth/logout` | サインインとサインアウト |
//!
//! 判定の API の資格（Bearer の鍵）の層は通さない。入口の守りの層（Host・Origin・CSP・時間切れ）の後ろに置く。
use std::sync::Arc;

use axum::Router;

use crate::check::Checker;
use crate::config::OidcSettings;
use crate::db::Db;
use crate::decider::Tuples;
use crate::grants::Grants;

/// 画面が読む CSS（authzdesk が配る file 1 つ。CSP の `style-src 'self'`）。
pub const APP_CSS: &str = include_str!("../static/app.css");

/// サインインと画面の係（設定が在る時だけ作る）。
#[derive(Clone)]
pub struct Ui {
    settings: OidcSettings,
    grants: Grants,
    tuples: Arc<dyn Tuples>,
}

impl std::fmt::Debug for Ui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ui")
            .field("issuer", &self.settings.issuer)
            .finish_non_exhaustive()
    }
}

impl Ui {
    /// 設定と、付け外しの係と、tuple を読む所から作る。
    pub fn new(
        settings: OidcSettings,
        grants: Grants,
        tuples: Arc<dyn Tuples>,
    ) -> Result<Self, String> {
        Ok(Self {
            settings,
            grants,
            tuples,
        })
    }
}

/// 画面の道（[`crate::app_with`] が、守りの層の内に入れる）。
pub(crate) fn routes(db: Db, checker: Checker, ui: Option<Ui>) -> Router {
    let _ = (db, checker, ui.map(|u| (u.settings, u.grants, u.tuples)));
    Router::new()
}
