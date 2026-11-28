//! 設定（環境変数）。起きる時に 1 度読む。
//!
//! | 名 | 中身 | 既定 |
//! |---|---|---|
//! | `AUTHZDESK_LISTEN` | 待ち受ける所 | `0.0.0.0:8080` |

/// 待ち受ける所の既定（container の中）。
pub const DEFAULT_LISTEN: &str = "0.0.0.0:8080";

/// 読んだ設定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub listen: String,
}

impl Settings {
    /// 環境変数から読む。
    pub fn from_env() -> Self {
        Self::read(|name| std::env::var(name).ok())
    }

    /// 名から値を引く関数で読む（試験は環境変数を使わずに呼ぶ）。空の値は、無いのと同じ。
    pub fn read(get: impl Fn(&str) -> Option<String>) -> Self {
        let get = |name: &str| get(name).filter(|v| !v.is_empty());
        Self {
            listen: get("AUTHZDESK_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pairs: &[(&str, &str)]) -> Settings {
        Settings::read(|name| {
            pairs
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn 何も書かなければ既定() {
        assert_eq!(read(&[]).listen, "0.0.0.0:8080");
        assert_eq!(DEFAULT_LISTEN, "0.0.0.0:8080");
    }

    #[test]
    fn 書いた値を使い_空の値は無いのと同じ() {
        assert_eq!(
            read(&[("AUTHZDESK_LISTEN", "127.0.0.1:18814")]).listen,
            "127.0.0.1:18814"
        );
        assert_eq!(read(&[("AUTHZDESK_LISTEN", "")]).listen, "0.0.0.0:8080");
    }
}
