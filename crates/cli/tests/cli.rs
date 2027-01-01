//! 登録の命令（binary authzdesk）: バージョン・使い方・使い手と鍵・組と区分と管理者（本物の OpenFGA が要る物は #[ignore]）。
// 試験の道具は同期で書く（async の中ではないので、糸を塞いでも困らない）。
#![allow(clippy::disallowed_methods)]
use std::process::Command;

fn authzdesk(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_authzdesk"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn version_はバージョンを出して_0_で終わる() {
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

/// 試験ごとの DB の file（使い捨て）。
fn temp_db() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("authzdesk-cli-{}-{n}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path.to_string_lossy().into_owned()
}

/// DB と OpenFGA の環境変数を付けて流す（外の AUTHZDESK_… は渡さない）。
fn run_with(env: &[(&str, &str)], args: &[&str]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_authzdesk"));
    for (name, _) in std::env::vars() {
        if name.starts_with("AUTHZDESK_") {
            command.env_remove(name);
        }
    }
    command
        .envs(env.iter().copied())
        .args(args)
        .output()
        .unwrap()
}

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn manager_の命令は_by_が無ければ_2_で終わる() {
    let db = temp_db();
    let out = run_with(
        &[("AUTHZDESK_DB", &db)],
        &["manager", "add", "webcapture/acme", "user:idp/x"],
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(stderr(&out).contains("--by"), "{out:?}");
}

#[test]
fn 名の形が違えば_2_で終わる() {
    let db = temp_db();
    for args in [
        &["app", "add", "Web", "--subjects", "people"][..],
        &["app", "add", "web", "--subjects", "robots"][..],
        &["app", "add", "web"][..],
        &["key", "revoke", "x"][..],
        &["nope"][..],
    ] {
        let out = run_with(&[("AUTHZDESK_DB", &db)], args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
}

#[test]
fn 使い手と鍵の命令は_openfga_無しで通り_鍵は_1_度だけ出る() {
    let db = temp_db();
    let env = [("AUTHZDESK_DB", db.as_str())];
    let out = run_with(&env, &["app", "add", "webcapture", "--subjects", "people"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(stdout(&out).contains("足した"), "{out:?}");
    let out = run_with(&env, &["app", "add", "webcapture", "--subjects", "people"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(stdout(&out).contains("もう在る"), "{out:?}");
    // 前の登録と食い違う。
    let out = run_with(&env, &["app", "add", "webcapture", "--subjects", "actors"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");

    let out = run_with(&env, &["key", "issue", "webcapture"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let key = stdout(&out).trim().to_owned();
    assert!(authzdesk_core::credential::looks_like_key(&key), "{key}");
    assert!(stderr(&out).contains("2 度と出ない"), "{out:?}");
    let out = run_with(&env, &["key", "list", "webcapture"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    // 一覧に鍵の字は出ない。
    assert!(!stdout(&out).contains(&key), "{out:?}");
    assert!(
        stdout(&out).starts_with("1\t") && stdout(&out).contains("使える"),
        "{out:?}"
    );
    let out = run_with(&env, &["key", "revoke", "1"]);
    assert!(stdout(&out).contains("やめた"), "{out:?}");
    let out = run_with(&env, &["key", "list", "webcapture"]);
    assert!(stdout(&out).contains("やめた"), "{out:?}");
    // 使い手の無い鍵は出さず、一覧も 1 で終わる（打ち間違いを「鍵が無い」と取り違えない）。
    let out = run_with(&env, &["key", "issue", "nope"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let out = run_with(&env, &["key", "list", "nope"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let _ = std::fs::remove_file(&db);
}

#[test]
fn openfga_に届かなければ_組を足さずに_1_で終わる() {
    let db = temp_db();
    let env = [
        ("AUTHZDESK_DB", db.as_str()),
        ("AUTHZDESK_OPENFGA_URL", "http://127.0.0.1:1"),
        ("AUTHZDESK_OPENFGA_STORE_ID", "01ARZ3NDEKTSV4RRFFQ69G5FAV"),
        ("AUTHZDESK_OPENFGA_MODEL_ID", "01ARZ3NDEKTSV4RRFFQ69G5FAV"),
    ];
    assert_eq!(
        run_with(&env, &["app", "add", "webcapture", "--subjects", "people"])
            .status
            .code(),
        Some(0)
    );
    let out = run_with(
        &env,
        &["tenant", "add", "webcapture/acme", "--groups", "idp:acme"],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(stderr(&out).contains("OpenFGA"), "{out:?}");
    let groups = tokio::runtime::Runtime::new().unwrap().block_on(async {
        authzdesk::db::Db::open(&db)
            .await
            .unwrap()
            .tenant_groups("webcapture/acme")
            .await
            .unwrap()
    });
    assert_eq!(groups, None);
    let _ = std::fs::remove_file(&db);
}

#[test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
fn 登録の順に流すと_出した鍵で判定の_api_が答え_流し直しても_0() {
    let get = |n: &str| {
        std::env::var(n).unwrap_or_else(|_| panic!("{n} が無い（本物の OpenFGA が要る試験）"))
    };
    let (url, store, model) = (
        get("AUTHZDESK_TEST_OPENFGA_URL"),
        get("AUTHZDESK_TEST_OPENFGA_STORE_ID"),
        get("AUTHZDESK_TEST_OPENFGA_MODEL_ID"),
    );
    let db = temp_db();
    let env = [
        ("AUTHZDESK_DB", db.as_str()),
        ("AUTHZDESK_OPENFGA_URL", url.as_str()),
        ("AUTHZDESK_OPENFGA_STORE_ID", store.as_str()),
        ("AUTHZDESK_OPENFGA_MODEL_ID", model.as_str()),
    ];
    let id = format!("c{}", std::process::id());
    let tenant = format!("webcapture/{id}");
    let area = format!("{tenant}/exemptions");
    let manager = format!("user:idp/{id}-manager");
    for args in [
        vec!["app", "add", "webcapture", "--subjects", "people"],
        vec!["tenant", "add", &tenant, "--groups", "idp:it"],
        vec!["area", "add", &area],
        vec!["manager", "add", &tenant, &manager, "--by", "it"],
        // 流し直しても 0。
        vec!["tenant", "add", &tenant, "--groups", "idp:it"],
        vec!["area", "add", &area],
    ] {
        let out = run_with(&env, &args);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
    }
    let out = run_with(&env, &["key", "issue", "webcapture"]);
    let key = stdout(&out).trim().to_owned();

    // 同じ DB の file と OpenFGA で server の Router を作り、出した鍵で管理者の can_manage を訊く。
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (status, body) = rt.block_on(async {
        use tower::ServiceExt;
        let openfga = authzdesk::decider::OpenFga::new(&url, &store, &model, None).unwrap();
        let service = authzdesk::Service {
            db: authzdesk::db::Db::open(&db).await.unwrap(),
            checker: authzdesk::check::Checker::new(
                std::sync::Arc::new(openfga),
                Default::default(),
            ),
            ui: None,
        };
        let request = axum::http::Request::post("/api/check")
            .header("host", "127.0.0.1:8805")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {key}"))
            .body(axum::body::Body::from(
                serde_json::json!({"subject": manager, "relation": "can_manage", "area": area})
                    .to_string(),
            ))
            .unwrap();
        let response = authzdesk::app(service).oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    });
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, r#"{"allowed":true}"#);
    let _ = std::fs::remove_file(&db);
}
