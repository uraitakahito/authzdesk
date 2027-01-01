//! 受け入れの試験: 本物の binary（authzdesk-server）を空いた port で起こし、生の HTTP/1.1 で叩く。
// 試験の道具は同期で書く（async の中ではないので、糸を塞いでも困らない）。
#![allow(clippy::disallowed_methods)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 起こす binary。
fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_authzdesk-server")
}

/// 設定の環境変数を付けた命令（外の `AUTHZDESK_…` は渡さない）。
fn command(env: &[(&str, &str)]) -> Command {
    let mut command = Command::new(binary());
    for (name, _) in std::env::vars() {
        if name.starts_with("AUTHZDESK_") {
            command.env_remove(name);
        }
    }
    command.envs(env.iter().copied());
    command
}

/// 本物の OpenFGA（CI の job openfga が起こし、store と model を作って渡す）。無ければ、訳を出して落とす。
fn openfga_env() -> Vec<(&'static str, String)> {
    ["URL", "STORE_ID", "MODEL_ID"]
        .into_iter()
        .zip([
            "AUTHZDESK_OPENFGA_URL",
            "AUTHZDESK_OPENFGA_STORE_ID",
            "AUTHZDESK_OPENFGA_MODEL_ID",
        ])
        .map(|(part, name)| {
            let from = format!("AUTHZDESK_TEST_OPENFGA_{part}");
            let value = std::env::var(&from).unwrap_or_else(|_| {
                panic!(
                    "{from} が無い（本物の OpenFGA が要る試験。docs の「開発」の結合の試験の手順）"
                )
            });
            (name, value)
        })
        .collect()
}

/// 起こした authzdesk-server。落とす時に止める。
struct Server {
    child: Child,
    port: u16,
    /// 起きた時の 1 行（`authzdesk <バージョン> listen=…`）。
    line: String,
    /// その後に stdout に出た行。
    lines: Arc<Mutex<Vec<String>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    /// port を 0 にして起こし（空いた port を OS に選ばせる）、stdout に出た待ち受けの行から、取れた port を読む。
    fn start() -> Self {
        let openfga = openfga_env();
        let mut env: Vec<(&str, &str)> = vec![
            ("AUTHZDESK_LISTEN", "127.0.0.1:0"),
            ("AUTHZDESK_DB", ":memory:"),
        ];
        env.extend(openfga.iter().map(|(n, v)| (*n, v.as_str())));
        let mut child = command(&env)
            .stdout(Stdio::piped())
            .spawn()
            .expect("authzdesk-server を起こす");
        let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
        // 待ち受けの行の前に、ほかの行（設定の知らせなど）が出ることがある。待ち受けの行まで読む。
        // 見つからない時は、起こした process を止めてから落とす（止めずに落とすと、残った process が試験を待たせる）。
        let mut before = Vec::new();
        let found = loop {
            match lines.next() {
                Some(Ok(line)) => {
                    let port = line
                        .split_whitespace()
                        .find_map(|word| word.strip_prefix("listen=127.0.0.1:"))
                        .and_then(|port| port.parse::<u16>().ok());
                    match port {
                        Some(port) => break Some((line, port)),
                        None if before.len() < 20 => before.push(line),
                        None => break None,
                    }
                }
                _ => break None,
            }
        };
        let Some((line, port)) = found else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("待ち受けの行が出ない: {before:#?}");
        };
        // 残りの行は読み続けて残す（pipe を詰まらせない）。
        let rest: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = rest.clone();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                sink.lock().unwrap().push(line);
            }
        });
        Self {
            child,
            port,
            line,
            lines: rest,
        }
    }

    /// 生の要求を送り、状態と、答えの全部（頭と本文）を読む。
    fn send(&self, request: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("つなぐ");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("答えを読む");
        let status = answer
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| panic!("状態が読めない: {answer}"));
        (status, answer)
    }

    fn get(&self, path: &str, host: &str) -> (u16, String) {
        self.send(&format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        ))
    }

    /// stdout に、`words` をみな含む行が出るまで待つ（2 秒まで）。出なければ、出た行を付けて落とす。
    fn logged(&self, words: &[&str]) -> String {
        let started = Instant::now();
        loop {
            let lines = self.lines.lock().unwrap().clone();
            if let Some(line) = lines.iter().find(|l| words.iter().all(|w| l.contains(w))) {
                return line.clone();
            }
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "{words:?} の行が記録に無い: {lines:#?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 止める合図（SIGTERM か SIGINT）を送り、終わるのを待つ。
    fn signal(mut self, name: &str) -> ExitStatus {
        let status = Command::new("kill")
            .arg(format!("-{name}"))
            .arg(self.child.id().to_string())
            .status()
            .expect("kill");
        assert!(status.success());
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                return status;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "止める合図の後、10 秒で終わらない"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
fn 起きて_healthz_に答え_外の_host_を断り_止める合図で自分から終わる() {
    let server = Server::start();
    // 起きた時の行に、バージョンと、待ち受けた所が出る。
    assert!(
        server
            .line
            .contains(&format!("authzdesk {} listen=", env!("CARGO_PKG_VERSION"))),
        "{}",
        server.line
    );

    let (status, answer) = server.get("/healthz", "127.0.0.1");
    assert_eq!(status, 200, "{answer}");
    assert!(answer.contains(r#""status":"ok""#), "{answer}");

    let (status, answer) = server.get("/healthz", "evil.example");
    assert_eq!(status, 403, "{answer}");
    assert!(
        answer
            .to_ascii_lowercase()
            .contains("x-amzn-errortype: forbidden"),
        "{answer}"
    );

    // 入口の画面には CSP が付く。
    let (status, answer) = server.get("/", "localhost");
    assert_eq!(status, 200, "{answer}");
    assert!(answer.contains("サインインが設定されていない"), "{answer}");
    assert!(
        answer.to_ascii_lowercase().contains(
            "content-security-policy: default-src 'none'; script-src 'self'; style-src 'self';"
        ),
        "{answer}"
    );

    // 本物の接続でも、HEAD は本文なしで、GET と同じ Content-Length。
    let (status, answer) =
        server.send("HEAD / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    assert_eq!(status, 200, "{answer}");
    assert!(answer.ends_with("\r\n\r\n"), "{answer}");
    assert!(
        answer.to_ascii_lowercase().contains("content-length: "),
        "{answer}"
    );

    let status = server.signal("TERM");
    assert_eq!(status.code(), Some(0), "{status:?}");
}

#[test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
fn ctrl_c_の合図でも_自分から終わる() {
    let server = Server::start();
    let (status, _) = server.get("/healthz", "127.0.0.1");
    assert_eq!(status, 200);
    let status = server.signal("INT");
    assert_eq!(status.code(), Some(0), "{status:?}");
}

#[test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
fn 守りが断った要求を_記録に残す() {
    let server = Server::start();
    // 守りが断った要求は、訳と Host と道を 1 行に残す。
    let (status, _) = server.get("/x/y", "evil.example");
    assert_eq!(status, 403);
    let line = server.logged(&["refused", "evil.example"]);
    assert!(line.contains("reason=\"host\""), "{line}");
    assert!(line.contains("/x/y"), "{line}");
    let (status, _) = server.send(
        "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://evil.example\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(status, 403);
    let line = server.logged(&["refused", "reason=\"origin\""]);
    assert!(line.contains("http://evil.example"), "{line}");
    // 断らない要求は、行を残さない。行は別の thread が後から読み足すので、/healthz の後に、残ると分かっている要求を
    // 目印に送り、その行が来るまで待ってから、/healthz の行が無いことを見る。
    let (status, _) = server.get("/healthz", "127.0.0.1");
    assert_eq!(status, 200);
    let (status, _) = server.get("/marker", "marker.example");
    assert_eq!(status, 403);
    server.logged(&["refused", "marker.example"]);
    let lines = server.lines.lock().unwrap().clone();
    assert!(!lines.iter().any(|l| l.contains("/healthz")), "{lines:#?}");
}

#[test]
fn 待ち受ける所が読めない値なら_訳を出して起きない() {
    for listen in ["なんでも", "127.0.0.1", "127.0.0.1:99999"] {
        let output = command(&[("AUTHZDESK_LISTEN", listen), ("AUTHZDESK_DB", ":memory:")])
            .envs(UNREACHABLE_OPENFGA)
            .output()
            .expect("authzdesk-server を起こす");
        assert_eq!(output.status.code(), Some(1), "{listen}");
        let out = String::from_utf8_lossy(&output.stdout);
        assert!(out.contains("ERROR"), "{listen}: {out}");
        assert!(out.contains("AUTHZDESK_LISTEN"), "{listen}: {out}");
        assert!(out.contains(listen), "{listen}: {out}");
        assert!(!out.contains(" listen="), "{out}");
    }
}

/// 届かない OpenFGA（閉じた口）。
const UNREACHABLE_OPENFGA: [(&str, &str); 3] = [
    ("AUTHZDESK_OPENFGA_URL", "http://127.0.0.1:1"),
    ("AUTHZDESK_OPENFGA_STORE_ID", "01ARZ3NDEKTSV4RRFFQ69G5FAV"),
    ("AUTHZDESK_OPENFGA_MODEL_ID", "01ARZ3NDEKTSV4RRFFQ69G5FAV"),
];

#[test]
fn openfga_の_model_を読めなければ_訳を出して起きない() {
    let output = command(&[
        ("AUTHZDESK_LISTEN", "127.0.0.1:0"),
        ("AUTHZDESK_DB", ":memory:"),
    ])
    .envs(UNREACHABLE_OPENFGA)
    .output()
    .expect("authzdesk-server を起こす");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(out.contains("OpenFGA の model を読めない"), "{out}");
    // 受ける前に止まるので、待ち受けの行は出ない。
    assert!(!out.contains(" listen="), "{out}");
}

#[test]
fn openfga_の口が答えなければ_時間を限って_訳を出して起きない() {
    // 口は開くが何も答えない相手（接続は OS が受けるが、gRPC の答えが来ない）。
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let started = Instant::now();
    let output = command(&[
        ("AUTHZDESK_LISTEN", "127.0.0.1:0"),
        ("AUTHZDESK_DB", ":memory:"),
    ])
    .envs(UNREACHABLE_OPENFGA)
    .env("AUTHZDESK_OPENFGA_URL", &url)
    .output()
    .expect("authzdesk-server を起こす");
    let took = started.elapsed();
    drop(silent);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(out.contains("OpenFGA の model を"), "{out}");
    assert!(out.contains("秒"), "{out}");
    assert!(took < Duration::from_secs(20), "{took:?}");
    assert!(!out.contains(" listen="), "{out}");
}

#[test]
fn openfga_の設定が無ければ_訳を出して起きない() {
    let output = command(&[("AUTHZDESK_LISTEN", "127.0.0.1:0")])
        .output()
        .expect("authzdesk-server を起こす");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(out.contains("AUTHZDESK_OPENFGA_URL が無い"), "{out}");
}

#[test]
fn 引数を付けると_使い方を出して_2_で終わる() {
    let output = command(&[]).arg("serve").output().expect("起こす");
    assert_eq!(output.status.code(), Some(2));
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(err.contains("使い方: authzdesk-server"), "{err}");
}
