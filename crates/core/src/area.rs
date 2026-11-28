//! 区分の名（`<使い手>/<組>/<区分>`）。

/// 区分の名の頭の使い手（最初の `/` の前）。`/` が無ければ None。
/// よその使い手の区分かは、これと資格の使い手で決める（OpenFGA に余計に訊かない）。
pub fn app_of(area: &str) -> Option<&str> {
    area.split_once('/').map(|(app, _)| app)
}

/// 使い手・区分の節（定義の pattern の `[a-z0-9][a-z0-9-]{0,62}`）。
pub fn valid_segment(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// 組の節（定義の pattern の `[A-Za-z0-9-][A-Za-z0-9._-]{0,122}`。`.` と `_` で始めない）。
pub fn valid_tenant_segment(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 123
        && (b[0].is_ascii_alphanumeric() || b[0] == b'-')
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(c))
}

/// 組の名（`<使い手>/<組>`）の形。
pub fn valid_tenant(name: &str) -> bool {
    name.split_once('/')
        .is_some_and(|(app, t)| valid_segment(app) && valid_tenant_segment(t))
}

/// 区分の名（`<使い手>/<組>/<区分>`）の形。API の定義（`AreaName`）の pattern と長さ（251 字まで）と同じ。
pub fn valid(area: &str) -> bool {
    let parts: Vec<&str> = area.split('/').collect();
    matches!(parts.as_slice(), [app, tenant, leaf]
        if valid_segment(app) && valid_tenant_segment(tenant) && valid_segment(leaf))
        && area.len() <= 251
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

    #[test]
    fn 区分と組の名の形は定義と同じ() {
        for good in [
            "webcapture/acme/robots-exemptions",
            "pagetray/-Users-x/pages",
            "a/B.c_d-e/f",
        ] {
            assert!(valid(good), "{good}");
        }
        for bad in [
            "webcapture/_acme/x",
            "webcapture/.acme/x",
            "webcapture/acme/X",
            "Web/acme/x",
            "-w/acme/x",
            "webcapture/acme",
            "webcapture/acme/x/y",
            "webcapture/ac me/x",
            "",
        ] {
            assert!(!valid(bad), "{bad}");
        }
        let longest = format!("{}/{}/{}", "a".repeat(63), "b".repeat(123), "c".repeat(63));
        assert!(valid(&longest));
        assert!(!valid(&format!(
            "{}/{}/{}",
            "a".repeat(63),
            "b".repeat(124),
            "c".repeat(63)
        )));
        assert!(valid_tenant("webcapture/acme"));
        assert!(!valid_tenant("webcapture/_acme"));
        assert!(!valid_tenant("webcapture"));
    }
}
