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
//! | `AUTHZDESK_MAX_INFLIGHT` | 受け入れの件数の上限（50 以上） | 256 |
//! | `AUTHZDESK_OPENFGA_CONCURRENCY` | OpenFGA に同時に訊く件数の上限（50 より大きく） | 100 |
//! | `AUTHZDESK_RECONCILE_SECS` | 付け外しの記録の「未」を照らし直す間合い（秒） | 60 |
//! | `AUTHZDESK_DEADLINE_MS` | 要求ごとの締め切り（ms。使い手の時間切れより短く。4000 まで） | 1500 |
//! | `AUTHZDESK_OIDC_ISSUER` | 人のサインインの IdP の issuer（token の `iss` と字で照らす。ブラウザが行く認可の道の頭） | 無い（画面のサインインを出さない） |
//! | `AUTHZDESK_OIDC_BACKCHANNEL` | server が IdP に行く頭（discovery・JWKS・token の取り替え・群の一覧） | issuer と同じ |
//! | `AUTHZDESK_OIDC_CLIENT_ID` | IdP に登録した authzdesk の client（public。secret は持たない） | 無い |
//! | `AUTHZDESK_PUBLIC_URL` | ブラウザが authzdesk に来る頭（callback は `<頭>/auth/callback`） | 無い |
//! | `AUTHZDESK_IDP_USER_POOL_ID` | 群の人を引く IdP のプール（Cognito の `ListUsersInGroup`） | 無い |
//!
//! サインインの 5 つ（`AUTHZDESK_OIDC_*`・`AUTHZDESK_PUBLIC_URL`・`AUTHZDESK_IDP_USER_POOL_ID`）は、みな書くか、みな書かない
//! （backchannel だけは書かなくてよい）。みな無ければ、画面は「サインインが設定されていない」を出し、判定の API はそのまま動く。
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

/// 人のサインイン（OIDC）と、群の人を引く IdP の設定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OidcSettings {
    /// token の `iss` と字で照らす値。ブラウザが行く認可の道の頭でもある（末尾の `/` は落とす）。
    pub issuer: String,
    /// server が IdP に行く頭（既定は issuer と同じ。末尾の `/` は落とす）。
    pub backchannel: String,
    pub client_id: String,
    /// ブラウザが authzdesk に来る頭（末尾の `/` は落とす）。
    pub public_url: String,
    pub user_pool_id: String,
}

impl OidcSettings {
    /// IdP に返してもらう所（`<public_url>/auth/callback`）。
    pub fn redirect_uri(&self) -> String {
        format!("{}/auth/callback", self.public_url)
    }
}

/// 読んだ設定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub listen: String,
    pub db: String,
    pub openfga: OpenFgaSettings,
    pub limits: Limits,
    pub reconcile_every: Duration,
    /// 人のサインイン。無ければ画面は「サインインが設定されていない」を出す。
    pub oidc: Option<OidcSettings>,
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
        let number = |name: &str, default: u32, min: u32, max: u32| -> Result<u32, String> {
            match get(name) {
                None => Ok(default),
                Some(v) => v
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(|| {
                        if max == u32::MAX {
                            format!("{name} は {min} 以上の数（{v}）")
                        } else {
                            format!("{name} は {min} 以上 {max} 以下の数（{v}）")
                        }
                    }),
            }
        };
        let defaults = Limits::default();
        let limits = Limits {
            // 一括の 50 件より小さいと、一括がいつも混んでいる扱いになる。
            max_inflight: number(
                "AUTHZDESK_MAX_INFLIGHT",
                defaults.max_inflight,
                50,
                u32::MAX,
            )?,
            // 一括の 50 件より小さいと、一括が枠を取れない。
            openfga_concurrency: number(
                "AUTHZDESK_OPENFGA_CONCURRENCY",
                defaults.openfga_concurrency,
                50,
                u32::MAX,
            )?,
            deadline: Duration::from_millis(u64::from(number(
                "AUTHZDESK_DEADLINE_MS",
                u32::try_from(defaults.deadline.as_millis()).unwrap_or(u32::MAX),
                1,
                // 守りの層の時間切れ（5 秒）より短く（越えると 503 の分けが効かない）。
                4000,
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
            reconcile_every: Duration::from_secs(u64::from(number(
                "AUTHZDESK_RECONCILE_SECS",
                60,
                1,
                u32::MAX,
            )?)),
            oidc: read_oidc(&get)?,
        })
    }
}

/// サインインの設定を読む。みな無ければ None、欠けていれば誤り。
fn read_oidc(get: &impl Fn(&str) -> Option<String>) -> Result<Option<OidcSettings>, String> {
    const NEED: [&str; 4] = [
        "AUTHZDESK_OIDC_ISSUER",
        "AUTHZDESK_OIDC_CLIENT_ID",
        "AUTHZDESK_PUBLIC_URL",
        "AUTHZDESK_IDP_USER_POOL_ID",
    ];
    let backchannel = get("AUTHZDESK_OIDC_BACKCHANNEL");
    let values: Vec<Option<String>> = NEED.iter().map(|name| get(name)).collect();
    if backchannel.is_none() && values.iter().all(Option::is_none) {
        return Ok(None);
    }
    let missing: Vec<&str> = NEED
        .iter()
        .zip(&values)
        .filter(|(_, v)| v.is_none())
        .map(|(name, _)| *name)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "サインインの設定が欠けている（{} が無い。AUTHZDESK_OIDC_*・AUTHZDESK_PUBLIC_URL・AUTHZDESK_IDP_USER_POOL_ID は、みな書くか、みな書かない）",
            missing.join("・")
        ));
    }
    let url = |name: &str, v: String| -> Result<String, String> {
        if v.starts_with("http://") || v.starts_with("https://") {
            Ok(v.trim_end_matches('/').to_owned())
        } else {
            Err(format!("{name} は http:// か https:// で始める（{v}）"))
        }
    };
    let mut values = values.into_iter().flatten();
    let mut next = || values.next().unwrap_or_default();
    let issuer = url(NEED[0], next())?;
    let client_id = next();
    let public_url = url(NEED[2], next())?;
    let user_pool_id = next();
    let backchannel = match backchannel {
        Some(v) => url("AUTHZDESK_OIDC_BACKCHANNEL", v)?,
        None => issuer.clone(),
    };
    Ok(Some(OidcSettings {
        issuer,
        backchannel,
        client_id,
        public_url,
        user_pool_id,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEED: [(&str, &str); 3] = [
        ("AUTHZDESK_OPENFGA_URL", "http://openfga:8081"),
        ("AUTHZDESK_OPENFGA_STORE_ID", "store"),
        ("AUTHZDESK_OPENFGA_MODEL_ID", "model"),
    ];

    fn read(pairs: &[(&str, &str)]) -> Result<Settings, String> {
        Settings::read(|name| {
            pairs
                .iter()
                .chain(NEED.iter())
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn 何も書かなければ既定() {
        let s = read(&[]).unwrap();
        assert_eq!(s.listen, "0.0.0.0:8080");
        assert_eq!(s.db, "/data/authzdesk.db");
        assert_eq!(s.limits, Limits::default());
        assert_eq!(s.limits.max_inflight, 256);
        assert_eq!(s.limits.openfga_concurrency, 100);
        assert_eq!(s.limits.deadline, Duration::from_millis(1500));
        assert_eq!(s.openfga.token, None);
        assert_eq!(s.reconcile_every, Duration::from_secs(60));
        assert_eq!(DEFAULT_LISTEN, "0.0.0.0:8080");
    }

    #[test]
    fn 書いた値を使い_空の値は無いのと同じ() {
        let s = read(&[
            ("AUTHZDESK_LISTEN", "127.0.0.1:18850"),
            ("AUTHZDESK_OPENFGA_TOKEN", "secret"),
            ("AUTHZDESK_MAX_INFLIGHT", "60"),
            ("AUTHZDESK_OPENFGA_CONCURRENCY", "60"),
            ("AUTHZDESK_DEADLINE_MS", "200"),
        ])
        .unwrap();
        assert_eq!(s.listen, "127.0.0.1:18850");
        assert_eq!(s.openfga.token.as_deref(), Some("secret"));
        assert_eq!(s.limits.max_inflight, 60);
        assert_eq!(s.limits.openfga_concurrency, 60);
        assert_eq!(s.limits.deadline, Duration::from_millis(200));
        assert_eq!(
            read(&[("AUTHZDESK_LISTEN", "")]).unwrap().listen,
            "0.0.0.0:8080"
        );
        // 鍵は Debug に出さない。
        assert!(!format!("{s:?}").contains("secret"));
    }

    #[test]
    fn openfga_の_3_つが無ければ起きない_数の誤りも断る() {
        let only = |pairs: &[(&str, &str)]| {
            Settings::read(|name| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| (*v).to_owned())
            })
        };
        assert!(only(&[]).unwrap_err().contains("AUTHZDESK_OPENFGA_URL"));
        assert!(
            read(&[("AUTHZDESK_OPENFGA_CONCURRENCY", "49")])
                .unwrap_err()
                .contains("50 以上")
        );
        assert!(read(&[("AUTHZDESK_MAX_INFLIGHT", "x")]).is_err());
        // 一括の 50 件より小さいと、一括がいつも混んでいる扱いになる。
        assert!(
            read(&[("AUTHZDESK_MAX_INFLIGHT", "49")])
                .unwrap_err()
                .contains("50 以上")
        );
        // 締め切りは、守りの層の時間切れ（5 秒）より短く。
        assert!(read(&[("AUTHZDESK_DEADLINE_MS", "4000")]).is_ok());
        assert!(
            read(&[("AUTHZDESK_DEADLINE_MS", "4001")])
                .unwrap_err()
                .contains("4000 以下")
        );
        assert!(read(&[("AUTHZDESK_DEADLINE_MS", "0")]).is_err());
    }

    const OIDC: [(&str, &str); 4] = [
        (
            "AUTHZDESK_OIDC_ISSUER",
            "http://127.0.0.1:4566/us-east-1_x/",
        ),
        ("AUTHZDESK_OIDC_CLIENT_ID", "client"),
        ("AUTHZDESK_PUBLIC_URL", "http://127.0.0.1:8805/"),
        ("AUTHZDESK_IDP_USER_POOL_ID", "us-east-1_x"),
    ];

    #[test]
    fn サインインの設定が無ければ_none() {
        assert_eq!(read(&[]).unwrap().oidc, None);
        // 空の値は、無いのと同じ。
        assert_eq!(read(&[("AUTHZDESK_OIDC_ISSUER", "")]).unwrap().oidc, None);
    }

    #[test]
    fn サインインの設定を読み_backchannel_の既定は_issuer_と同じ_末尾の斜線は落とす() {
        let s = read(&OIDC).unwrap().oidc.unwrap();
        assert_eq!(
            s,
            OidcSettings {
                issuer: "http://127.0.0.1:4566/us-east-1_x".to_owned(),
                backchannel: "http://127.0.0.1:4566/us-east-1_x".to_owned(),
                client_id: "client".to_owned(),
                public_url: "http://127.0.0.1:8805".to_owned(),
                user_pool_id: "us-east-1_x".to_owned(),
            }
        );
        assert_eq!(s.redirect_uri(), "http://127.0.0.1:8805/auth/callback");
        let mut pairs = OIDC.to_vec();
        pairs.push((
            "AUTHZDESK_OIDC_BACKCHANNEL",
            "http://floci:4566/us-east-1_x",
        ));
        let s = read(&pairs).unwrap().oidc.unwrap();
        assert_eq!(s.backchannel, "http://floci:4566/us-east-1_x");
        assert_eq!(s.issuer, "http://127.0.0.1:4566/us-east-1_x");
    }

    #[test]
    fn サインインの設定が欠けていれば_起きない() {
        for (name, _) in OIDC {
            let pairs: Vec<(&str, &str)> =
                OIDC.iter().filter(|(n, _)| *n != name).copied().collect();
            let e = read(&pairs).unwrap_err();
            assert!(e.contains(name), "{e}");
        }
        // backchannel だけでも、ほかが欠けている。
        assert!(read(&[("AUTHZDESK_OIDC_BACKCHANNEL", "http://floci:4566")]).is_err());
        // 頭は http:// か https:// で始める。
        for name in ["AUTHZDESK_OIDC_ISSUER", "AUTHZDESK_PUBLIC_URL"] {
            let pairs: Vec<(&str, &str)> = OIDC
                .iter()
                .map(|(n, v)| {
                    if *n == name {
                        (*n, "127.0.0.1:8805")
                    } else {
                        (*n, *v)
                    }
                })
                .collect();
            let e = read(&pairs).unwrap_err();
            assert!(e.contains(name), "{e}");
        }
    }
}
