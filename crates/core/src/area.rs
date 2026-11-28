//! 区分の名（`<使い手>/<組>/<区分>`）。

/// 区分の名の頭の使い手（最初の `/` の前）。`/` が無ければ None。
/// よその使い手の区分かは、これと資格の使い手で決める（OpenFGA に余計に訊かない）。
pub fn app_of(area: &str) -> Option<&str> {
    area.split_once('/').map(|(app, _)| app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 頭の使い手を引く() {
        assert_eq!(
            app_of("webcapture/acme/robots-exemptions"),
            Some("webcapture")
        );
        assert_eq!(app_of("pagetray/-Users-x/pages"), Some("pagetray"));
        assert_eq!(app_of("webcapture"), None);
        assert_eq!(app_of(""), None);
    }
}
