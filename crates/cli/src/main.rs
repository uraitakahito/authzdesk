//! authzdesk の登録の命令（binary authzdesk）。
//!
//! 今あるのは骨だけ: `--version`（版を出して 0）と、使い方（引数が無い・知らない引数は、使い方を stderr に出して 2）。
//! 登録の命令（`app add`・`tenant add`・`area add`・`manager add`・`key issue`）は段 3 で足す。
use std::process::ExitCode;

const USAGE: &str = "使い方: authzdesk --version（登録の命令は、まだ無い）";

fn main() -> ExitCode {
    // まだ空の実装（段 1a の試験の後に足す）。
    let _ = USAGE;
    ExitCode::SUCCESS
}
