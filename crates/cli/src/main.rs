//! authzdesk の登録の命令（binary authzdesk）。server と同じ環境変数（`AUTHZDESK_DB`・`AUTHZDESK_OPENFGA_*`）で、
//! 置き場（SQLite）と OpenFGA に当たる（container の中で `container exec authzdesk.box authzdesk …`）。
//!
//! 終わり方: 0 = 足した・もう在った（流し直してよい）／ 2 = 使い方・名や値の形の誤り・前の登録と食い違う／ 1 = 前に要る登録が無い・
//! 同じ tuple の付け外しが途中・DB か OpenFGA に届かない。
use std::process::ExitCode;
use std::sync::Arc;

use authzdesk::db::Db;
use authzdesk::decider::OpenFga;
use authzdesk::grants::{Grants, Op, Settled};
use authzdesk::registry::{Added, Registry, RegistryError};

const USAGE: &str = "使い方: authzdesk <命令>
  authzdesk --version
  authzdesk app add <使い手> --subjects people|actors
  authzdesk tenant add <使い手>/<組> --groups idp:<群>[,idp:<群>…]
  authzdesk area add <使い手>/<組>/<区分>
  authzdesk manager add|remove <使い手>/<組> <主体> --by <名>
  authzdesk key issue <使い手>
  authzdesk key list <使い手>
  authzdesk key revoke <番号>
環境変数: AUTHZDESK_DB（既定 /data/authzdesk.db）・AUTHZDESK_OPENFGA_URL・AUTHZDESK_OPENFGA_STORE_ID・
AUTHZDESK_OPENFGA_MODEL_ID・AUTHZDESK_OPENFGA_TOKEN（tenant・area・manager の命令だけが使う）";

/// 命令の終わり。
enum Fail {
    Usage(String),
    Runtime(String),
}

impl From<RegistryError> for Fail {
    fn from(e: RegistryError) -> Self {
        match e {
            RegistryError::Invalid(why) => Fail::Usage(why),
            RegistryError::Missing(why) => Fail::Runtime(why),
            RegistryError::Busy => {
                Fail::Runtime("同じ tuple の付け外しが途中（少し待ってから流し直す）".to_owned())
            }
            RegistryError::Unavailable(why) => Fail::Runtime(why),
        }
    }
}

fn main() -> ExitCode {
    // UTF-8 でない引数でも panic させず、知らない引数として扱う（args() は UTF-8 でないと panic する）。
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let args: Option<Vec<String>> = args.into_iter().map(|a| a.into_string().ok()).collect();
    let Some(args) = args else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if args == ["--version"] {
        println!("authzdesk {}", authzdesk_core::VERSION);
        return ExitCode::SUCCESS;
    }
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("authzdesk: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(&args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Fail::Usage(why)) => {
            if !why.is_empty() {
                eprintln!("authzdesk: {why}");
            }
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Err(Fail::Runtime(why)) => {
            eprintln!("authzdesk: {why}");
            ExitCode::FAILURE
        }
    }
}

/// `--name value` の旗を 1 つ取り出す（残りの引数を返す）。
fn take_flag<'a>(args: &[&'a str], name: &str) -> Result<(Option<&'a str>, Vec<&'a str>), Fail> {
    let mut value = None;
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(&a) = it.next() {
        if a == name {
            if value.is_some() {
                return Err(Fail::Usage(format!("{name} が 2 度ある")));
            }
            value = Some(
                *it.next()
                    .ok_or_else(|| Fail::Usage(format!("{name} の値が無い")))?,
            );
        } else {
            rest.push(a);
        }
    }
    Ok((value, rest))
}

async fn open_db() -> Result<Db, Fail> {
    let path = std::env::var("AUTHZDESK_DB")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| authzdesk::config::DEFAULT_DB.to_owned());
    Db::open(&path)
        .await
        .map_err(|e| Fail::Runtime(format!("AUTHZDESK_DB（{path}）を開けない: {e}")))
}

/// OpenFGA にも当たる登録の係。
async fn registry(db: Db) -> Result<Registry, Fail> {
    let settings = authzdesk::config::Settings::from_env().map_err(Fail::Runtime)?;
    let openfga = OpenFga::new(
        &settings.openfga.url,
        &settings.openfga.store_id,
        &settings.openfga.model_id,
        settings.openfga.token.as_deref(),
    )
    .map_err(Fail::Runtime)?;
    openfga.ensure_model().await.map_err(Fail::Runtime)?;
    let openfga = Arc::new(openfga);
    let grants = Grants::new(db.clone(), openfga.clone(), openfga.clone());
    Ok(Registry::new(db, openfga, grants))
}

/// OpenFGA に当たらない登録の係（使い手・鍵）。tuple の読み書きは呼ばれない。
fn registry_db_only(db: Db) -> Registry {
    let none: Arc<NoOpenFga> = Arc::new(NoOpenFga);
    Registry::new(
        db.clone(),
        none.clone(),
        Grants::new(db, none.clone(), none),
    )
}

fn added(what: &str, result: Added) {
    match result {
        Added::New => println!("足した: {what}"),
        Added::AlreadyThere => println!("もう在る（変えていない）: {what}"),
    }
}

async fn run(args: &[&str]) -> Result<(), Fail> {
    match args {
        ["app", "add", rest @ ..] => {
            let (subjects, rest) = take_flag(rest, "--subjects")?;
            let ([app], Some(subjects)) = (rest.as_slice(), subjects) else {
                return Err(Fail::Usage(String::new()));
            };
            let r = registry_db_only(open_db().await?)
                .add_app(app, subjects)
                .await?;
            added(&format!("使い手 {app}（{subjects}）"), r);
            Ok(())
        }
        ["tenant", "add", rest @ ..] => {
            let (groups, rest) = take_flag(rest, "--groups")?;
            let ([tenant], Some(groups)) = (rest.as_slice(), groups) else {
                return Err(Fail::Usage(String::new()));
            };
            let r = registry(open_db().await?)
                .await?
                .add_tenant(tenant, groups)
                .await?;
            added(&format!("組 {tenant}（{groups}）"), r);
            Ok(())
        }
        ["area", "add", area] => {
            let r = registry(open_db().await?).await?.add_area(area).await?;
            added(&format!("区分 {area}"), r);
            Ok(())
        }
        ["manager", verb @ ("add" | "remove"), rest @ ..] => {
            let (by, rest) = take_flag(rest, "--by")?;
            let ([tenant, subject], Some(by)) = (rest.as_slice(), by) else {
                return Err(Fail::Usage(
                    "manager の命令は <使い手>/<組> <主体> --by <名>（--by は誰がしたかを記録に残すために要る）"
                        .to_owned(),
                ));
            };
            let op = if *verb == "add" {
                Op::Grant
            } else {
                Op::Revoke
            };
            let settled = registry(open_db().await?)
                .await?
                .set_manager(op, tenant, subject, by)
                .await?;
            let what = format!("組 {tenant} の管理者 {subject}（by cli:{by}）");
            match (op, settled) {
                (Op::Grant, Settled::Done) => println!("付けた: {what}"),
                (Op::Revoke, Settled::Done) => println!("外した: {what}"),
                (_, Settled::Unchanged) => println!("変化無し: {what}"),
            }
            Ok(())
        }
        ["key", "issue", app] => {
            let key = registry_db_only(open_db().await?).issue_key(app).await?;
            // 鍵は、ここで 1 度だけ出る（表には hash だけを置く）。
            println!("{key}");
            eprintln!(
                "authzdesk: 使い手 {app} の鍵を出した。この字は 2 度と出ないので、使い手の秘密の置き場に写す"
            );
            Ok(())
        }
        ["key", "list", app] => {
            let db = open_db().await?;
            // 打ち間違いを「鍵が 1 本も無い」と取り違えない。
            if db
                .app_subjects(app)
                .await
                .map_err(|e| Fail::Runtime(e.to_string()))?
                .is_none()
            {
                return Err(Fail::Runtime(format!("使い手 {app} が無い")));
            }
            let rows = db
                .credentials(app)
                .await
                .map_err(|e| Fail::Runtime(e.to_string()))?;
            for (id, created, revoked) in rows {
                match revoked {
                    Some(at) => println!("{id}\t{created}\tやめた {at}"),
                    None => println!("{id}\t{created}\t使える"),
                }
            }
            Ok(())
        }
        ["key", "revoke", id] => {
            let id: i64 = id
                .parse()
                .map_err(|_| Fail::Usage(format!("鍵の番号は数（key list の 1 列目）: {id}")))?;
            let db = open_db().await?;
            if db
                .revoke_credential_id(id)
                .await
                .map_err(|e| Fail::Runtime(e.to_string()))?
            {
                println!("やめた: 鍵 {id}（次の要求から 401）");
            } else {
                println!("変化無し: 鍵 {id} は無いか、もうやめてある");
            }
            Ok(())
        }
        _ => Err(Fail::Usage(String::new())),
    }
}

/// OpenFGA に当たらない命令の、OpenFGA の代わり（呼ばれたら誤り）。
struct NoOpenFga;

impl authzdesk::decider::Decider for NoOpenFga {
    fn decide<'a>(
        &'a self,
        _questions: &'a [authzdesk::decider::Question],
        _batch: bool,
    ) -> authzdesk::decider::BoxFuture<
        'a,
        Result<Vec<authzdesk::decider::Answer>, authzdesk::decider::Unreachable>,
    > {
        Box::pin(async { Err(not_used()) })
    }
}

impl authzdesk::decider::Tuples for NoOpenFga {
    fn exists<'a>(
        &'a self,
        _tuple: &'a authzdesk::decider::Tuple,
    ) -> authzdesk::decider::BoxFuture<'a, Result<bool, authzdesk::decider::Unreachable>> {
        Box::pin(async { Err(not_used()) })
    }
    fn write<'a>(
        &'a self,
        _tuple: &'a authzdesk::decider::Tuple,
    ) -> authzdesk::decider::BoxFuture<'a, Result<(), authzdesk::decider::Unreachable>> {
        Box::pin(async { Err(not_used()) })
    }
    fn delete<'a>(
        &'a self,
        _tuple: &'a authzdesk::decider::Tuple,
    ) -> authzdesk::decider::BoxFuture<'a, Result<(), authzdesk::decider::Unreachable>> {
        Box::pin(async { Err(not_used()) })
    }
    fn read_object<'a>(
        &'a self,
        _object: &'a str,
    ) -> authzdesk::decider::BoxFuture<
        'a,
        Result<Vec<authzdesk::decider::Tuple>, authzdesk::decider::Unreachable>,
    > {
        Box::pin(async { Err(not_used()) })
    }
}

fn not_used() -> authzdesk::decider::Unreachable {
    authzdesk::decider::Unreachable {
        code: "NotUsed".to_owned(),
        message: "この命令は OpenFGA に当たらない".to_owned(),
    }
}
