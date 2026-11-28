//! authzdesk の登録の命令（binary authzdesk）。
//!
//! 今あるのは骨だけ: `--version`（版を出して 0）と、使い方（引数が無い・知らない引数は、使い方を stderr に出して 2）。
//! 登録の命令（`app add`・`tenant add`・`area add`・`manager add`・`key issue`）は段 3 で足す。
use std::process::ExitCode;

const USAGE: &str = "使い方: authzdesk --version（登録の命令は、まだ無い）";

fn main() -> ExitCode {
    // UTF-8 でない引数でも panic させず、知らない引数として扱う（args() は UTF-8 でないと panic する）。
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let args: Vec<Option<&str>> = args.iter().map(|a| a.to_str()).collect();
    match args.as_slice() {
        [Some("--version")] => {
            println!("authzdesk {}", authzdesk_core::VERSION);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
