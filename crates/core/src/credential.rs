//! 使い手の資格（authzdesk が出す鍵）。authzdesk は鍵の SHA-256 の hash だけを持つ。
//!
//! 鍵は `azd_` と、32 byte の乱数の base64url（埋め字なし・43 字）。乱数で長いので、遅い hash は要らない。
//! 照らしは hash で表を引く（字の比べをしない）。

/// 鍵の頭の字。
pub const PREFIX: &str = "azd_";

/// 新しい鍵を作る。
pub fn new_key() -> String {
    // まだ空の実装（段 2 の試験の後に足す）。
    String::new()
}

/// 鍵の hash（SHA-256 の 16 進・小文字・64 字）。表に置き、表を引くのに使う。
pub fn key_hash(key: &str) -> String {
    let _ = key;
    String::new()
}

/// 鍵の形（`azd_` と 43 字の base64url）か。形の違う物は、表を引かずに断る。
pub fn looks_like_key(key: &str) -> bool {
    let _ = key;
    false
}
