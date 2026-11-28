//! 設定（環境変数）。起きる時に 1 度読む。
//!
//! | 名 | 中身 | 既定 |
//! |---|---|---|
//! | `AUTHZDESK_LISTEN` | 待ち受ける所 | `0.0.0.0:8080` |
//! | `AUTHZDESK_DB` | 資格（と、段 3 からの記録）の SQLite の file | `/data/authzdesk.db` |
//! | `AUTHZDESK_OPENFGA_URL` | OpenFGA の gRPC の口（例 `http://openfga:8081`） | 無い（要る） |
//! | `AUTHZDESK_OPENFGA_STORE_ID` | OpenFGA の store の id | 無い（要る） |
//! | `AUTHZDESK_OPENFGA_MODEL_ID` | OpenFGA の model の id | 無い（要る） |
//! | `AUTHZDESK_OPENFGA_TOKEN` | OpenFGA の鍵（preshared key。環境だけに置く） | 無い（付けない） |
//! | `AUTHZDESK_MAX_INFLIGHT` | 受け入れの件数の上限 | 256 |
//! | `AUTHZDESK_OPENFGA_CONCURRENCY` | OpenFGA に同時に訊く件数の上限（50 より大きく） | 100 |
//! | `AUTHZDESK_DEADLINE_MS` | 要求ごとの締め切り（ms。使い手の時間切れより短く） | 1500 |
use std::time::Duration;

use crate::check::Limits;

/// 待ち受ける所の既定（container の中）。
pub const DEFAULT_LISTEN: &str = "0.0.0.0:8080";
/// 置き場の既定（container の中の volume）。
pub const DEFAULT_DB: &str = "/data/authzdesk.db";

/// OpenFGA へのつなぎ方。
#[derive(Clone, PartialEq, Eq)]
pub struct OpenFgaSettings {
    pub url: String,
    pub store_id: String,
    pub model_id: String,
    pub token: Option<String>,
}

impl std::fmt::Debug for OpenFgaSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 鍵は出さない。
        f.debug_struct("OpenFgaSettings")
            .field("url", &self.url)
            .field("store_id", &self.store_id)
            .field("model_id", &self.model_id)
            .field("token", &self.token.as_ref().map(|_| "…"))
            .finish()
    }
}

/// 読んだ設定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub listen: String,
    pub db: String,
    pub openfga: OpenFgaSettings,
    pub limits: Limits,
}

impl Settings {
    /// 環境変数から読む。
    pub fn from_env() -> Result<Self, String> {
        Self::read(|name| std::env::var(name).ok())
    }

    /// 名から値を引く関数で読む（試験は環境変数を使わずに呼ぶ）。空の値は、無いのと同じ。
    pub fn read(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let get = |name: &str| get(name).filter(|v| !v.is_empty());
        let need = |name: &str| get(name).ok_or_else(|| format!("{name} が無い"));
        let number = |name: &str, default: u32, min: u32| -> Result<u32, String> {
            match get(name) {
                None => Ok(default),
                Some(v) => v
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n >= min)
                    .ok_or_else(|| format!("{name} は {min} 以上の数（{v}）")),
            }
        };
        let defaults = Limits::default();
        let limits = Limits {
            max_inflight: number("AUTHZDESK_MAX_INFLIGHT", defaults.max_inflight, 1)?,
            // 一括の 50 件より小さいと、一括が枠を取れない。
            openfga_concurrency: number(
                "AUTHZDESK_OPENFGA_CONCURRENCY",
                defaults.openfga_concurrency,
                50,
            )?,
            deadline: Duration::from_millis(u64::from(number(
                "AUTHZDESK_DEADLINE_MS",
                u32::try_from(defaults.deadline.as_millis()).unwrap_or(u32::MAX),
                1,
            )?)),
        };
        Ok(Self {
            listen: get("AUTHZDESK_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.to_owned()),
            db: get("AUTHZDESK_DB").unwrap_or_else(|| DEFAULT_DB.to_owned()),
            openfga: OpenFgaSettings {
                url: need("AUTHZDESK_OPENFGA_URL")?,
                store_id: need("AUTHZDESK_OPENFGA_STORE_ID")?,
                model_id: need("AUTHZDESK_OPENFGA_MODEL_ID")?,
                token: get("AUTHZDESK_OPENFGA_TOKEN"),
            },
            limits,
        })
    }
}
