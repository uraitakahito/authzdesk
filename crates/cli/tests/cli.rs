//! 登録の命令（binary authzdesk）の骨: 版を出す・使い方を出して 2 で終わる。
use std::process::Command;

fn authzdesk(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_authzdesk"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn version_は版を出して_0_で終わる() {
    let out = authzdesk(&["--version"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("authzdesk {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn 引数が無いか知らない引数なら_使い方を出して_2_で終わる() {
    for args in [&[][..], &["nope"][..], &["--version", "x"][..]] {
        let out = authzdesk(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with("使い方: authzdesk"),
            "{args:?}: {out:?}"
        );
    }
}

#[test]
fn utf_8_でない引数も_知らない引数として_使い方を出して_2_で終わる() {
    use std::os::unix::ffi::OsStrExt;
    let arg = std::ffi::OsStr::from_bytes(b"\xff");
    let out = Command::new(env!("CARGO_BIN_EXE_authzdesk"))
        .arg(arg)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).starts_with("使い方: authzdesk"),
        "{out:?}"
    );
}
