//! authzdesk の型と、OpenFGA に依らない決まり。server（`authzdesk-server`）と CLI（`authzdesk`）が共に使う。
//!
//! 今あるのは版だけ。使い手 › 組 › 区分 › 主体 の型と関係の表は、段 1b（共通の model）と段 2・3 で足す。

/// authzdesk の版（workspace の `Cargo.toml` の版。server の `/healthz` と CLI の `--version` が出す）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
