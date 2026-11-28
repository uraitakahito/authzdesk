//! 使い手の資格（authzdesk が出す鍵）。authzdesk は鍵の SHA-256 の hash だけを持つ。
//!
//! 鍵は `azd_` と、32 byte の乱数の base64url（埋め字なし・43 字）。乱数で長いので、遅い hash は要らない。
//! 照らしは hash で表を引く（字の比べをしない）。

/// 鍵の頭の字。
pub const PREFIX: &str = "azd_";

/// 新しい鍵を作る。
pub fn new_key() -> String {
    use base64::Engine as _;
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    format!(
        "{PREFIX}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

/// 鍵の hash（SHA-256 の 16 進・小文字・64 字）。表に置き、表を引くのに使う。
pub fn key_hash(key: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(key.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 鍵の形（`azd_` と 43 字の base64url）か。形の違う物は、表を引かずに断る。
pub fn looks_like_key(key: &str) -> bool {
    key.strip_prefix(PREFIX).is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 新しい鍵は形に合い_毎回違う() {
        let a = new_key();
        let b = new_key();
        assert!(looks_like_key(&a), "{a}");
        assert!(looks_like_key(&b), "{b}");
        assert_ne!(a, b);
        assert_eq!(a.len(), PREFIX.len() + 43);
    }

    #[test]
    fn hash_は_sha_256_の_16_進() {
        // echo -n abc | shasum -a 256
        assert_eq!(
            key_hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(key_hash(&new_key()).len(), 64);
    }

    #[test]
    fn 形の違う鍵を見分ける() {
        let good = format!("{PREFIX}{}", "a".repeat(43));
        assert!(looks_like_key(&good));
        for bad in [
            String::new(),
            "a".repeat(47),
            format!("{PREFIX}{}", "a".repeat(42)),
            format!("{PREFIX}{}", "a".repeat(44)),
            format!("{PREFIX}{}=", "a".repeat(42)),
            format!("{PREFIX}{}+", "a".repeat(42)),
            format!("AZD_{}", "a".repeat(43)),
        ] {
            assert!(!looks_like_key(&bad), "{bad}");
        }
    }
}
