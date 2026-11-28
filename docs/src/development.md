# 開発

## 道具

Rust は `rustup` で入れる（Homebrew の `rust` は `rust-toolchain.toml` を読まない）。版は `rust-toolchain.toml` が決め、この repo の中で `cargo` を打つと、その版が入って使われる。

依存の crate は、公開から 2 日たっていない版を新しく選ばない（`.cargo/config.toml`。`Cargo.lock` にある版は、そのまま使う）。

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
ci/check-wording.sh                                                # 公開する字と答えの字に、1 台の機械や人の手元を指す言い方と、兄弟の画面でやめた呼び方が無いか
ci/test-check-wording.sh                                           # 上の見張りが、悪い例を当てるか
ci/test-check-release-version.sh                                   # release の tag と版の突き合わせの試験
cargo deny check advisories licenses                               # 依存の弱点と license（cargo-deny が要る。CI の job advisories）
AUTHZDESK_LISTEN=127.0.0.1:18850 cargo run --bin authzdesk-server    # 手元で起こす（止めるのは Ctrl-C）
fga model test --tests fga/model.fga.yaml                          # 共通の model の assertion（OpenFGA の CLI の fga が要る。CI の job fga）
ci/gen.sh                                                          # 定義（model/）から server の骨（crates/authzdesk-sdk/）を作り直す（--check で同じかを見る。CI の job model）
ci/gen.sh --diff                                                   # 定義が、定義の入った最新の release の tag から壊す形に変わっていないか（git の tag を読む。CI の job model）
cargo test --locked -p authzdesk_sdk                               # 骨の中の、定義の例から作った試験
mdbook build docs                                                  # この本を作る
```

設定は環境変数 1 つ: `AUTHZDESK_LISTEN`（待ち受ける所。既定は `0.0.0.0:8080`）。port を `0` にすると、空いた port を OS が選び、起きた時の記録の行（`authzdesk <版> listen=…`）に出る。

## 置き場所

| 所 | 中身 |
|---|---|
| `crates/core/` | 型と、OpenFGA に依らない決まり（package `authzdesk-core`。server と CLI が共に使う。今は版だけ） |
| `crates/server/` | server（package `authzdesk-server`・lib `authzdesk`・binary `authzdesk-server`）。`src/config.rs` 設定・`src/guard.rs` 入口の守り・`src/errors.rs` 断る答えの形・`src/lib.rs` 道（`/`・`/healthz`） |
| `crates/cli/` | 登録の命令（package `authzdesk-cli`・binary `authzdesk`。今は `--version` だけ） |
| `crates/authzdesk-sdk/` | 定義（`model/`）から smithy-rs が作った server の骨（手で直さない。`ci/gen.sh` で作り直す。既定の cargo の命令からは外してある） |
| `bench/` | 速さの測り（`ceiling.sh` OpenFGA の天井・`seed.py` その data）。本の「速さの測り」 |
| `fga/` | 共通の model（`model.fga`）と、その assertion（`model.fga.yaml`） |
| `model/` | API の定義（Smithy）と、作り方（`smithy-build.json`） |
| `ci/` | 公開する字の見張り（`check-wording.sh`。見るのは README・CHANGELOG・本と、`crates/*/src`）と、release の tag と版の突き合わせ（`check-release-version.sh`）と、それぞれの試験 |
| `docs/` | この本（mdBook。日本語だけ） |

## 試験を先に書く

どの PR も、先に試験だけの commit を作り、落ちることを見てから、通る実装を足す（castlist・pagetray・callboard と同じ決まり）。

1. 試験だけの commit（`test: … を先に書く（まだ落ちる）`）。型と関数の形は先に置き、build が通らないだけの落ち方にしない（「期待と違う」で落ちるようにする）。
2. 通るまでの最小の実装を、次の commit にする。そのあと形を整える（試験は替えない）。
3. PR の本文に「先に書いた試験」の節を置き、落ちた写しと通った写しを載せる。

試験の層:

| 層 | 中身 | 在り処 |
|---|---|---|
| 受け入れ | 本物の binary を空いた port で起こし、HTTP で叩く（起きる・待ち受けられなければ起きない・守りが断った要求を記録に残す・止める合図で終わる）。命令の binary を起こして終了コードと出力を見る | `crates/server/tests/server.rs`・`crates/cli/tests/cli.rs` |
| 道筋 | Router を直に呼ぶ | `crates/server/tests/` の `guard.rs`（守りの層・入口・無い道）・`health.rs`（道具は `crates/server/tests/common/`） |
| 単体 | 外に触らない純な関数（設定の読み方 `src/config.rs`） | 各 file の `#[cfg(test)]` |
| release の版 | tag と `Cargo.toml` の版・`CHANGELOG.md` の節の突き合わせを、通る形と落ちる形で打つ | `ci/test-check-release-version.sh`（CI の job `test`） |

## 待たせない書き方

並列に来る問い合わせを、互いに待たせない。

- handler はみな `async`。tokio の糸を塞ぐ呼び出し（`std::thread::sleep`・`std::fs` の読み書き・同期の `TcpStream::connect` など）は、`clippy.toml` の `disallowed-methods` で断る（`cargo clippy` が誤りにする）。
- 鍵を握ったままの `await`（`clippy::await_holding_lock`）も誤りにする。
- 試験の道具のうち同期で書く物（`crates/server/tests/server.rs`）は、その file の頭で `disallowed_methods` の断りを外している。`crates/server/src/` では外さない。
