//! authzdesk の型と、OpenFGA に依らない決まり。server（`authzdesk-server`）と CLI（`authzdesk`）が共に使う。
//!
//! 使い手の資格（[`credential`]）と区分の名（[`area`]）。判定・付け外し・記録の型は server（`authzdesk-server`）に在る。
pub mod area;
pub mod credential;

/// authzdesk の版（workspace の `Cargo.toml` の版。server の `/healthz` と CLI の `--version` が出す）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
