# 開発

## 道具

Rust は `rustup` で入れる（Homebrew の `rust` は `rust-toolchain.toml` を読まない）。バージョンは `rust-toolchain.toml` が決め、この repo の中で `cargo` を打つと、そのバージョンが入って使われる。

Rust のバージョンを上げる時は、`Containerfile` の build の段の image（`rust:<バージョン>-alpine`）の tag と digest も一緒に替える。この image は、Docker Hub でなく ECR Public（`public.ecr.aws/docker/library/rust`。Docker の公式の image の写し）から取る。digest は `docker buildx imagetools inspect public.ecr.aws/docker/library/rust:<バージョン>-alpine` の `Digest`。CI と release は、ECR Public が送り元の IP の月の上限（login 無しで 500 GB。GitHub の runner は IP を共用する）で断った時と、取り直しを使い切った時に、同じ digest を予備の `mirror.gcr.io/library/rust`（Google の、Docker Hub の公式の image の写し）から取って build する（`ci/pull-image.sh --build-args`）。予備は写し（cache）で、古い digest やまだ写していない digest を持たないことがあるので、替えたら `docker buildx imagetools inspect mirror.gcr.io/library/rust@<digest>` が同じ digest を返すかも見る。

CI の job `advisories` の cargo-deny は、release の binary をバージョンと checksum で固定して置く。上げる時は `.github/workflows/ci.yml` の `CARGO_DENY_VERSION` と `CARGO_DENY_SHA256` を一緒に替える（checksum は、[cargo-deny の release](https://github.com/EmbarkStudios/cargo-deny/releases) に付いている `…-x86_64-unknown-linux-musl.tar.gz.sha256` の値）。どちらも自動では上がらない（この repo は Dependabot を使っていない）。

依存の crate は、公開から 2 日たっていないバージョンを新しく選ばない（`.cargo/config.toml`。`Cargo.lock` にあるバージョンは、そのまま使う）。

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
ci/check-wording.sh                                                # 公開する字と答えの字に、1 台の環境や人の手元を指す言い方と、兄弟の画面でやめた呼び方と、コンピューターを指す「機械」が無いか
ci/test-check-wording.sh                                           # 上の見張りが、悪い例を当てるか
ci/test-check-release-version.sh                                   # release の tag とバージョンの突き合わせの試験
ci/test-check-image-absent.sh                                      # 同じ tag の image が無いかの確かめの試験（偽の docker で打つ）
ci/test-pull-image.sh                                              # 元の image の取りのやり直しと予備への替えの試験（偽の docker で打つ）
ci/test-docs-build.sh --with-mdbook                                # 本の作りの検査（ci/docs-build.sh）の試験（偽の mdbook と、本物の mdbook で欠けた本の写し）
cargo deny check advisories licenses                               # 依存の弱点と license（cargo-deny が要る。CI の job advisories）
AUTHZDESK_LISTEN=127.0.0.1:18850 cargo run --bin authzdesk-server    # 手元で起こす（止めるのは Ctrl-C）
fga model test --tests fga/model.fga.yaml                          # 共通の model の assertion（OpenFGA の CLI の fga が要る。CI の job fga）
ci/gen.sh                                                          # 定義（model/）から server の骨（crates/authzdesk-sdk/）を作り直す（--check で同じかを見る。CI の job model）
ci/gen.sh --diff                                                   # 定義が、定義の入った最新の release の tag から壊す形に変わっていないか（git の tag を読む。CI の job model。わざと壊す時は Cargo.toml のバージョンの大きい数を上げる）
ci/test-gen-diff.sh                                                # その確かめが、壊す変わり 3 つ（必須の項目を足す・型を替える・操作を外す）を止めるか（CI の job model）
ci/gen.sh --lock                                                   # 生成器とその依存の jar の一覧（model/smithy-lock.json）を作り直す（model/smithy-build.json の Maven の物か取り先を替えた時。gen.sh はこの一覧の jar を取って sha1 を見、Smithy の CLI に Maven で依存を解かせない）
cargo test --locked -p authzdesk_sdk                               # 骨の中の、定義の例から作った試験
cargo test --locked --workspace --exclude authzdesk_sdk -- --ignored   # 本物の OpenFGA に当てる試験（下の「結合の試験」。CI の job openfga）
ci/docs-build.sh                                                   # この本を作る（mdbook build docs。ERROR・WARN の行が出たら落とす）
```

Maven の物（pom の見出しと jar）の取り先は、`model/smithy-build.json` の `maven.repositories` の並び（1 番目が Google の Maven Central のミラー、2 番目が Maven Central）。`ci/gen.sh` はこの順に聞く。ミラーは Maven Central のような 429 を返さないが、写しが数時間遅れるので、まだ無い物（404）は Maven Central から取る。404 のほかで落ちた取り先は、その run の間はもう聞かない。jar の sha1 が一覧と違えば、次の取り先へは進まずに止まる。`ci/gen.sh` は終わりに、取り先ごとに取った jar の数を出す（t-24ys）。

設定は環境変数（表は `crates/server/src/config.rs` の頭。サインインの物は「画面とサインイン」の「設定」）。`AUTHZDESK_LISTEN` は待ち受ける所（既定は `0.0.0.0:8080`）で、port を `0` にすると、空いた port を OS が選び、起きた時の記録の行（`authzdesk <バージョン> listen=…`）に出る。

## main を守る決まり

GitHub の ruleset「myrule」（Settings → Rules → Rulesets）が、`main` への変更に、CI の `test`・`advisories`・`docs`・`fga`・`model`・`openfga` の 6 つが通っていることを求め、`main` を消す・force push するのを止める。PR は、6 つが通るまで merge できない（`roster pr merge` も、通るまで断られる）。この ruleset には bypass できる人がいない（repo の admin も）ので、`main` への直の push も、6 つが通った commit でなければ止まる。workflow の job の名を変えた・PR で流れる job を足したら、ruleset の check の名も合わせて直す（合わないと、PR がいつまでも merge できない）。

workflow のどの job にも、時間の上限（`timeout-minutes`）を付ける。付けないと、runner が固まった job は落ちず、GitHub の既定の 6 時間まで「動いている」と出続ける。値は、ふだんの長さに余裕を足して決める。step でなく job に付ける（step の上限は runner が数えるので、runner ごと固まると効かない）。

急ぎで通したい時（CI の外の障害で必須の check が通らない など）は、HUMAN が自分の terminal で ruleset を一時に止め、通したい 1 本を merge したら、すぐ戻す（止めている間は、どの PR も check 無しで merge できる、main を消す・force push する止めも外れる）。戻したら、3 行目で `active` が出るのを見る。メンバーの居場所からは打たない。

```sh
gh api -X PUT repos/uraitakahito/authzdesk/rulesets/28305707 -f enforcement=disabled   # 止める
gh api -X PUT repos/uraitakahito/authzdesk/rulesets/28305707 -f enforcement=active     # 戻す
gh api repos/uraitakahito/authzdesk/rulesets/28305707 --jq .enforcement               # 戻ったか（active）
```

## 結合の試験（本物の OpenFGA）

`crates/server/tests/openfga.rs`（外した権限が、check の cache を有効にした OpenFGA でも次の要求から効くか・一括の順）と、`crates/server/tests/server.rs` の binary を起こす試験は、本物の OpenFGA が要るので `#[ignore]` にしてある。CI の job `openfga` が OpenFGA を起こして `--ignored` で流す。手元では、使い捨ての container で起こして流す（口は手元の試しの帯 18850〜18859 から）:

```sh
container run -d --name authzdesk-test-it -p 127.0.0.1:18852:8081 -p 127.0.0.1:18853:8080 \
  -e OPENFGA_CHECK_QUERY_CACHE_ENABLED=true -e OPENFGA_CHECK_QUERY_CACHE_TTL=300s \
  -e OPENFGA_CHECK_ITERATOR_CACHE_ENABLED=true \
  openfga/openfga:v1.10.2 run --playground-enabled=false
fga store create --api-url http://127.0.0.1:18853 --name authzdesk-it --model fga/model.fga   # 出た store と model の id を下に書く
AUTHZDESK_TEST_OPENFGA_URL=http://127.0.0.1:18852 AUTHZDESK_TEST_OPENFGA_STORE_ID=<store> AUTHZDESK_TEST_OPENFGA_MODEL_ID=<model> \
  cargo test --locked --workspace --exclude authzdesk_sdk -- --ignored
container stop authzdesk-test-it; container rm authzdesk-test-it                             # 終わったら消す
```

試験は、先に OpenFGA へ直に（cache を使う一貫で）訊いて覚えさせ、tuple を外し、cache がまだ true を返すことを確かめてから、authzdesk の答えが false かを見る。authzdesk が `HIGHER_CONSISTENCY` を付けなければ赤くなる。

## 置き場所

| 所 | 中身 |
|---|---|
| `crates/core/` | 型と、OpenFGA に依らない決まり（package `authzdesk-core`。server と CLI が共に使う。資格の鍵と hash・区分の名の頭） |
| `crates/server/` | server（package `authzdesk-server`・lib `authzdesk`・binary `authzdesk-server`）。`src/config.rs` 設定・`src/guard.rs` 入口の守り・`src/errors.rs` 断る答えの形・`src/auth.rs` 資格・`src/api.rs` 判定の handler・`src/check.rs` 背圧と締め切り・`src/decider.rs` OpenFGA に訊く所・`src/db.rs` 置き場（SQLite。`migrations/`）・`src/grants.rs` 付け外しと記録と照らし直し・`src/registry.rs` 登録・`src/ui.rs` 画面の道（テンプレートは `templates/`、CSS は `static/app.css`）・`src/oidc.rs` サインイン・`src/idp.rs` 群の人・`src/session.rs` session と書く道の守り・`src/generated.rs` 骨の包み・`src/lib.rs` 道 |
| `crates/cli/` | 登録の命令（package `authzdesk-cli`・binary `authzdesk`。server の lib の `registry` を呼ぶ） |
| `crates/authzdesk-sdk/` | 定義（`model/`）から smithy-rs が作った server の骨（手で直さない。`ci/gen.sh` で作り直す。既定の cargo の命令からは外してある） |
| `bench/` | 速さの測り（`ceiling.sh` OpenFGA の天井・`through.sh` authzdesk の通し・`seed.py` その data（`--through` で通しの本文））。本の「速さの測り」 |
| `fga/` | 共通の model（`model.fga`）と、その assertion（`model.fga.yaml`） |
| `model/` | API の定義（Smithy）と、作り方（`smithy-build.json`） |
| `ci/` | 公開する字の見張り（`check-wording.sh`。見るのは README・CHANGELOG・本と、`crates/*/src`）と、release の tag とバージョンの突き合わせ（`check-release-version.sh`）と、同じ tag の image が無いかの確かめ（`check-image-absent.sh`）と、元の image を先に取る script（`pull-image.sh`。取り損ねたら取りだけをやり直し、ECR Public が断ったら予備から取る）と、この本を作り、ERROR・WARN の行が出たら落とす script（`docs-build.sh`）と、それぞれの試験と、image の中身の確かめ（`check-image.sh`・`image-contents.txt`）と動きの確かめ（`smoke-image.sh`。CI の job `image` と release。手元では image を作らない。「[release を出す](release.md)」） |
| `Containerfile`・`.dockerignore` | image（「[動かす](run.md)」「[release を出す](release.md)」） |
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
| 道筋 | Router を直に呼ぶ（判定の係は偽の物） | `crates/server/tests/` の `guard.rs`（守りの層・入口・無い道）・`health.rs`・`check.rs`（資格・よその区分・定義の検査・一括・背圧と締め切り。道具は `crates/server/tests/common/`） |
| 道筋（付け外し・登録） | 偽の OpenFGA（書き込みを遅らせる・落とす・答えだけ落とす） | `crates/server/tests/grants.rs` |
| 道筋（画面とサインイン） | 偽の IdP（同じ process に 127.0.0.1 の空いた port で立てる。discovery・JWKS・token の取り替え・`ListUsersInGroup`。RSA の鍵は試験の中で作る）。issuer と backchannel の頭を違えて立てる | `crates/server/tests/ui.rs`（道具は `crates/server/tests/common/idp.rs`） |
| 結合 | 本物の OpenFGA（check の cache を有効）に当てる | `crates/server/tests/openfga.rs`・`crates/cli/tests/cli.rs` の `#[ignore]` の物（CI の job `openfga`） |
| 単体 | 外に触らない純な関数（設定の読み方 `src/config.rs`） | 各 file の `#[cfg(test)]` |
| release のバージョン | tag と `Cargo.toml` のバージョン・`CHANGELOG.md` の節の突き合わせを、通る形と落ちる形で打つ | `ci/test-check-release-version.sh`（CI の job `test`） |
| 同じ tag の image が無いかの確かめ | release が image を置く前に使う `ci/check-image-absent.sh` を、偽の docker で打つ（無いと確かに分かった時だけ通り、もうある時と、あるか無いかを聞けない時は落ちる） | `ci/test-check-image-absent.sh`（CI の job `test`） |
| 元の image の取り | CI の job `image` と release の `check` が build の前に使う `ci/pull-image.sh` を、偽の docker で打つ（途中で落ちる・止まる・在らない・login の断り・月の上限の断りで予備に替える・予備にも無い） | `ci/test-pull-image.sh`（CI の job `test`） |

## 待たせない書き方

並列に来る問い合わせを、互いに待たせない。

- handler はみな `async`。tokio の糸を塞ぐ呼び出し（`std::thread::sleep`・`std::fs` の読み書き・同期の `TcpStream::connect` など）は、`clippy.toml` の `disallowed-methods` で断る（`cargo clippy` が誤りにする）。
- 鍵を握ったままの `await`（`clippy::await_holding_lock`）も誤りにする。
- 試験の道具のうち同期で書く物（`crates/server/tests/server.rs`）は、その file の頭で `disallowed_methods` の断りを外している。`crates/server/src/` では外さない。
