# release を出す

image は public で、だれでも取って中を見られる。**出すのは release の workflow（`.github/workflows/release.yml`）だけ**で、手元から `push` しない（手元の build には、commit していない file と、自分の home の path が入りうる。重い image は手元で作らない）。登録の命令（binary `authzdesk`）は image の中に在るので、release に付ける file は無い。

1. `CHANGELOG.md` に `## <version>` の節を置き（v0.1.0 の節はもう在る。「まだ出していない」の字を、出す時の字に替える）、バージョンを上げる時は `Cargo.toml` の `[workspace.package]` の `version` も上げ（`Cargo.lock` の `authzdesk-core`・`authzdesk-server`・`authzdesk-cli` のバージョンも替わる）、`README.md` の「まだ release は無い」の字を替える PR を merge する（本は tag の push で出て、tag は打ち直さないので、tag の前に替える）。節には、呼ぶ先（OpenFGA）の要るバージョンと、動かし方（設定）が変わったかを書く。
2. main のその commit に tag を打って push する: `git tag v<version>` を打ち、別の回に `roster push --tag v<version>` で push する（roster のメンバーは素の `git push` を打たない。`roster push --tag` は tag の commit が origin の main に在る時だけ push する）。roster を使わない時は、`git tag v<version>` の後に `git push origin v<version>`。
3. workflow の `check`（書き込みの権限が無い）が、tag が `Cargo.toml` の初めの `version = "…"` と合い CHANGELOG.md にその節があるか（`ci/check-release-version.sh`）・tag が main の上にあるか・image の中身の一覧・設定・秘密の走査（下の「image に入る物」）・動くか（`ci/smoke-image.sh`）を見る。**1 つでも落ちれば、`push` は動かず、image は出ない。**
4. `push`（`packages: write` と、release を書くための `contents: write`）が、確かめたその image（作り直さない）を `ghcr.io/uraitakahito/authzdesk:v<version>` に置き、digest で取り直せるかを見て、release に digest と中身の一覧を書く。同じ tag がもう ghcr.io にあれば、確かめた image と同じ物の時だけ push を飛ばして先へ進み（push の後の step が落ちた回を、流し直して終えられる）、違う物なら止める。在るかを確かめられない（つなぎ・認証の誤り）時も、3 度聞いてから何も置かずに止める（`ci/check-image-absent.sh`）。その時は、ghcr.io が戻ってから、`gh run rerun <release の run の id> --failed` で落ちた job から流し直す。
5. release の中身の一覧が「`authzdesk`・`authzdesk-server`・空の `data`・`licenses`（file 6 つ。下の「image に入る物」）」だけであることを見る（この時、image はもう public。違っていたら、すぐ下の「機微な物が出てしまった時」をする）。
6. 同じ tag の push で、docs の workflow（`.github/workflows/docs.yml`）が本を GitHub Pages（https://uraitakahito.github.io/authzdesk/）に出す。出たのを見る。
7. DevOps Engineer メンバーに、release の digest で [動かす](run.md) の「起こす」（初めの release）か「止める・起こし直す・バージョンを上げる」と「確かめる」を頼む（roster では `roster ask devops`）。

- **出した tag は打ち直さない**（digest が変わり、書き留めた値と合わなくなる。workflow も、同じ tag に違う image を置かない）。直す時は、バージョンを上げて次のバージョンを出す。
- **rc**: tag に `-rc.` の付く物（`v<バージョン>-rc.<n>`。`Cargo.toml` のバージョンも `CHANGELOG.md` の節も `<バージョン>-rc.<n>`）は、GitHub の pre-release にする。作り方と確かめは、ほかの tag と同じ。
- image は `Containerfile` で作る（build の段で、server の crate `crates/server`（package `authzdesk-server`）の binary `authzdesk-server` と、命令の crate `crates/cli`（package `authzdesk-cli`）の binary `authzdesk` を musl の static で作り、`/authzdesk-server`・`/authzdesk` に置く）。確かめは `ci/check-image.sh <image>` と `ci/smoke-image.sh <image>`（どちらも CI の job `image` と release の `check` が流す）。build の段の元の image は、CI の job `image` と release の `check` が `ci/pull-image.sh` で ECR Public から先に取る（断られたら、同じ digest を予備の `mirror.gcr.io` から取る。[開発](development.md) の「道具」）。
- **戻す時**: 前のバージョンの digest で起こし直す（[動かす](run.md) の「止める・起こし直す・バージョンを上げる」。DB の形を進めたバージョンの後は、そのバージョンの CHANGELOG を見る）。
- **機微な物が出てしまった時**: GitHub の package の画面で、そのバージョンを消す。秘密なら、すぐ替える（消しても、pull した人の手元には残る前提で動く）。直して次のバージョンを出し、`ci/` の決まりに、同じ物を止める形を足す。
- **公開かを見る**: 初めの release の後に、ghcr.io の package が public かを見る（この repo は public で、image に repo を指す label を付けて置くので、public になっている見込み。まだ確かめていない）。public でなければ、下の「GitHub の側で 1 度だけ要る設定」の HUMAN の手をする。どちらでも、置いた image はいずれ public になる物として扱い、人が中を見られるのは tag を打つ前だけと考える。だから、3 の確かめを push の前に置いてあり、決まりを緩める PR（`ci/` の file・`.dockerignore`・`Containerfile`）は、よく見てから merge する。

## GitHub の側で 1 度だけ要る設定

初めの release の前に、repo の設定を見る（workflow の file だけでは決まらない物）。

| 設定 | 所 | 無いと |
|---|---|---|
| GitHub Pages を GitHub Actions から出す | Settings → Pages → Build and deployment → Source を「GitHub Actions」に | docs の workflow の job `deploy` が落ち、本が出ない |
| `github-pages` の環境に、tag `v*` からの deploy を許す | Settings → Environments → `github-pages` → Deployment branches and tags に、tag の決まり `v*` を足す（段 1a の後に入れてあり、確かめてある） | tag の push で動いた job `deploy` が、環境の決まりで断られる |
| ghcr.io の package が公開か | 初めの release の後に、repo の Packages → `authzdesk` → Package settings の visibility を見る。public でなければ public に替える（HUMAN がする。CAPTURE-509 の CI が login 無しで引くため） | login の無い環境と、ほかの repo の CI の pull が断られる |

- release の workflow が要る権限（`packages: write`・`contents: write`）は、workflow の file が job ごとに書いている。repo の設定で足す物は無い。
- main を守る ruleset に必須の check を足す時は、CI の job の名（`test`・`fga`・`model`・`openfga`・`image`・`advisories`・`docs`）で選ぶ。

## image に入る物

image は外に出す物なので、入ってよい物を決めてあり、CI（job `image` と release の `check`。どちらも `ci/check-image.sh`）が毎回確かめる。1 つでも違えば落ちる。

| 見る物 | 決まり | 書いてある所 |
|---|---|---|
| build の中に入る物 | 名指した source（`crates/`・`Cargo.toml`・`Cargo.lock` など）と `LICENSE` だけ（履歴・CI の設定・手元の DB は入れない） | `.dockerignore` |
| image の file | binary 2 つ（`authzdesk-server`・`authzdesk`）・空の `/data`・許しの文の `/licenses`（file 6 つ）。layer は 4 枚 | `ci/image-contents.txt` |
| 許しの文（`/licenses`） | 第三者の crate の一覧（binary ごとに `authzdesk-server.third-party.txt`・`authzdesk.third-party.txt`。cargo-about が build の段で `Cargo.lock` から作る。minicbor の BlueOak-1.0.0 の文も入る）・Rust の std とその依存の `rust-std-COPYRIGHT.html`（toolchain の `COPYRIGHT-library.html`）・static に入る musl libc の `musl-COPYRIGHT`・LICENSE の file も authors も持たない crate の著作権の行の `third-party-holders.txt`・authzdesk の `authzdesk-LICENSE`。型どおりの文の crate が、みな authors か著作権の行を持つ | `about.toml`・`about.hbs`・`licenses/`・`ci/check-licenses.sh` |
| 設定 | 環境変数は待ち受けと DB の置き場の 2 つだけ（OpenFGA の口・id・鍵とサインインの設定は、動かす時に渡す）。label は `org.opencontainers.image.source`・`version`・`revision` だけ。開ける port は 8080 だけ。volume は `/data` だけ。user は書かない（root） | `ci/check-image.sh` の頭 |
| 秘密 | gitleaks を source に掛ける | `ci/check-image.sh` |
| 動くか | 本物の OpenFGA v1.10.2（digest で固定・memory）と同じ network で起き、`/healthz` に答え、外の Host を 403・鍵の無い判定を 401 で断り、container の中の命令で登録して出した鍵で判定が `{"allowed":true}` を返し、止める合図で 0 で終わり、同じ volume の新しい container でも鍵と登録が残り、無い model を指すと「OpenFGA の model を…」を出して起きない | `ci/smoke-image.sh <image>` |

- 許しの文の一覧は、build の段で `cargo about generate --frozen --fail` が作る（cargo-about は release の binary を digest で確かめて取る）。minicbor（BlueOak-1.0.0。`deny.toml`）など、配る時に許しの文を残すことを求める crate の文も、ここに入る。許しの式を読めない crate・`about.toml` の clarify の checksum と違う file があれば、build が落ちる。`ci/check-licenses.sh` が落ちたら、その crate の LICENSE の file が crate の中に在れば `about.toml` に clarify を足し、無ければ upstream の LICENSE の著作権の行を `licenses/third-party-holders.txt` に足す。`deny.toml` に許しを足したら、`about.toml` の `accepted` にも足す。
- static に入る musl libc は、Rust の self-contained の musl（Rust のバージョンで決まる。Rust の source の `src/ci/docker/scripts/musl.sh` の `MUSL=`。今は 1.2.5）で、build の段の image（Alpine）の musl は link されない。Rust のバージョン（`rust-toolchain.toml` と build の段の image）を替える時は、そのバージョンの `musl.sh` を見るか、build の段で `cargo rustc --release --locked … -- --print link-args` を 1 度流して `crt1.o`・`-lc` が `…/lib/self-contained/` から来るのを見て、バージョンが替わっていれば `licenses/musl-COPYRIGHT` をそのバージョンの COPYRIGHT に替える。
- build に秘密は要らない。`Containerfile` に `ARG` を書かず、`--build-arg`・`--secret` を使わない。label は、release の workflow が `--label` で付ける 3 つだけ。
- 出どころの記録（provenance・SBOM）は付けない。付ける時は、中身を見てから。
- release の workflow は、確かめる job（書き込みの権限が無い）と、置く job（`packages: write`・`contents: write`）に分かれている。置く job は、確かめた image の file を受け取り、checksum を見てから、そのまま置く。
- 決まりを変える時（file を足す・設定を変える）は、PR で見える形で上の file を直す。
