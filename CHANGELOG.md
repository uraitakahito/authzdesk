# 変えたこと

バージョンごとに、API と画面と、呼ぶ先（OpenFGA）の要るバージョンと、動かし方（設定）が変わったかを書く。release の tag は、そのバージョンの節（`## <バージョン>`）が無いと通らない（`ci/check-release-version.sh`）。

## Unreleased

- 本: 「使い手を足す」の頁を足した（足す流れと誰がするか・IdP の app client・IdP を作り直した時に権限を付け直す手順・container の中から訊く時は `Host: 127.0.0.1` を付ける事）。「動かす」の、container の中から名で訊くと 403 とだけ書いていた所を、`Host: 127.0.0.1` を付ければ届くと直した。API・画面・設定・DB の移行・呼ぶ先（OpenFGA）は変わらない
- 本: 手元の IdP を、共有の container `idp.box`（host から `127.0.0.1:8814`・container から `idp.box:4566`・プール `shared-dev`）に合わせて書き直した（「動かす」の設定の値と起こす手と確かめの 5・「画面とサインイン」・「使い手を足す」の IdP の app client の作り手）。共有の IdP はプールを volume に持つので、「使い手を足す」の「IdP を作り直した時」を、起こし直しでは何も替わらない形にし、権限を付け直す手順はプールを新しく作った時だけの物にした。API・画面・設定の名・DB の移行・呼ぶ先（OpenFGA）は変わらない
- CI と release の image の build で、元の image（`public.ecr.aws/docker/library/rust`）を build の前に `ci/pull-image.sh` で取るようにした。取り損ねたら取りだけをやり直し、ECR Public が送り元の IP の月の上限（`toomanyrequests: Data limit exceeded`。GitHub の runner は IP を共用し、待っても直らない）で断った時と、取り直しを使い切った時は、同じ digest を予備の `mirror.gcr.io/library/rust` から取って build する（docker build に `--build-context` で渡す）。前は docker build の中の 1 回の取りだけで、断られると落ちていた。API・画面・設定・DB の移行・呼ぶ先（OpenFGA）は変わらない（t-8z27）

## 0.1.1

image に、配る時に添える許しの文を置く版（2026-12-02。t-p9jg）。API・画面・設定（環境変数）・DB の移行・呼ぶ先（OpenFGA v1.10.2）は 0.1.0 と同じ。

- **`/licenses` を第三者の許しの文の一覧にした**: binary ごとの第三者の crate の一覧と許しの文（`authzdesk-server.third-party.txt`・`authzdesk.third-party.txt`。image の build の段で cargo-about が `Cargo.lock` から作る。minicbor の BlueOak-1.0.0 の文も入る）・Rust の std とその依存（`rust-std-COPYRIGHT.html`）・static に入る musl libc（`musl-COPYRIGHT`）・LICENSE の file も authors も持たない crate の著作権の行（`third-party-holders.txt`）・authzdesk 自身の MIT（`authzdesk-LICENSE`）。0.1.0 の `/licenses` は、authzdesk と minicbor の 2 つだけだった（`minicbor-LICENSE.md` は無くなり、一覧に入る）。layer は 4 枚のまま。
- 依存: sha2 を 0.11.2 から 0.11.3 に上げた（0.11.2 は crates.io で yank された。cargo-deny の advisories が落ちるため。`Cargo.lock` だけ）。
- 本: 段 6 の通しの測り（`bench/through.sh`）の手順と数・確かめ専用の登録 `devops-smoke` で確かめる形・動かすの 4 と model write の付ける先を書いた（AUTHZ-2。image には入らない）。

## 0.1.0

初めの版（2026-11-29）。image は `ghcr.io/uraitakahito/authzdesk:v0.1.0`（digest は release に在る）。呼ぶ先は OpenFGA v1.10.2（model は `fga/model.fga`）。動かし方は本の「動かす」。入っている物:

- **サーバー**: binary `authzdesk-server`。待ち受ける所は環境変数 `AUTHZDESK_LISTEN`（既定は `0.0.0.0:8080`。ほかの設定は下の項と本の各ページ）。`GET /healthz`（生きているかと版と今の時刻の JSON）。止める合図（SIGTERM・SIGINT）で、走っている物を終えてから閉じる。
- **守り**: castlist・pagetray・callboard と同じ（`Host` が `127.0.0.1`・`localhost` だけ・時間切れ 5 秒・本文 2 MiB・`nosniff`・`Referrer-Policy`（JSON は `no-referrer`、画面は同じ origin の form に `Origin` が付くように `same-origin`）・画面の応答に CSP）。書く要求の `Origin` は、authzdesk 自身の origin だけを通し、よその origin は 403（自分の画面から付け外しを書くため）。無い道は 404、道が受けない method は 405 で、どちらも断る答えと同じ JSON の形。
- **共通の model**（`fga/model.fga`）: 使い手 › 組 › 区分 › 主体（`user`・`actor`・`app`・`tenant`・`area`・`actor_role`）。区分の `can_view`・`can_edit`・`can_manage`。
- **API の定義**（`model/`。Smithy）: `GetHealth`・`Check`（`POST /api/check`）・`CheckBatch`（`POST /api/check-batch`・50 件まで）と、定義から作った server の骨（`crates/authzdesk-sdk/`。判定の API が使う）。
- **判定の API**: `POST /api/check`・`POST /api/check-batch`（50 件まで）。資格は `Authorization: Bearer <使い手の鍵>`（authzdesk は hash だけを SQLite に持つ）。毎回 OpenFGA に `HIGHER_CONSISTENCY` で訊く（答えを覚えない）。よその使い手の区分は 403、混んでいる・OpenFGA が答えない時は 503（`errors.overloaded`・`errors.unavailable`。締め切りは受けてから 1.5 秒で、資格を引く待ちも含む）。設定は `AUTHZDESK_DB`・`AUTHZDESK_OPENFGA_URL`・`AUTHZDESK_OPENFGA_STORE_ID`・`AUTHZDESK_OPENFGA_MODEL_ID`・`AUTHZDESK_OPENFGA_TOKEN`・`AUTHZDESK_MAX_INFLIGHT`・`AUTHZDESK_OPENFGA_CONCURRENCY`・`AUTHZDESK_DEADLINE_MS`。起きる時に OpenFGA の model が在るかを見る（10 秒の内に読めなければ起きない）。
- **登録の命令**（binary `authzdesk`）: `app add`・`tenant add`・`area add`・`manager add|remove --by`・`key issue|list|revoke`。組と区分は OpenFGA を先に書き、流し直しで欠けが直る。
- **付け外しと記録**（server の lib。HTTP の道は下の画面）: 決まり（`can_manage`・`viewer` と `editor` だけ・主体の種類・区分の登録）と、記録 `grant_log`（未を先に置き、済み・変化無し・やめた）と、照らし直し（`AUTHZDESK_RECONCILE_SECS`。既定 60 秒）。
- **画面と人のサインイン**: `GET /`（管理する区分の一覧）・`GET /area?name=<区分>`（付いている主体・「群に居ない」の印・群の人から選んで足す form・外す button・最近の付け外し 20 行）・`POST /grant`・`POST /revoke`・`GET /auth/login`・`GET /auth/callback`・`POST /auth/logout`・`GET /static/app.css`。サインインは OIDC の認可 code ＋ PKCE（public の client）で、access token だけを受ける（RS256 だけ・JWKS の知らない kid は 1 分に 1 度まで取り直す・`iss`・期限と `nbf`・`iat` は 60 秒のずれまで・`token_use`・`client_id`・機械の token を断る）。session は表 `sessions`（migration 0003）に持ち、cookie `authzdesk_session`（`HttpOnly`・`SameSite=Lax`）には乱数の id だけを置く（サインインの後は新しい id。8 時間で切れる）。書く道は `Origin` を必須にし、`Sec-Fetch-Site` と CSRF の token を照らす。人は組の群を IdP の `ListUsersInGroup` で引いて選び、付ける前に群に居るかを確かめる（初めに 1 度 `DescribeUserPool` でプールを確かめ、群が 20 頁を越えれば誤りにする）。設定は `AUTHZDESK_OIDC_ISSUER`・`AUTHZDESK_OIDC_BACKCHANNEL`・`AUTHZDESK_OIDC_CLIENT_ID`・`AUTHZDESK_PUBLIC_URL`・`AUTHZDESK_IDP_USER_POOL_ID`（無ければ画面は「サインインが設定されていない」を出し、判定の API はそのまま動く）。本番の IdP（SigV4 の署名・TLS）は v0.1.0 に入れない。
- **image と release**: `ghcr.io/uraitakahito/authzdesk:v<版>`（arm64。空の image に binary `authzdesk-server`（ENTRYPOINT）と `authzdesk`（登録の命令。container の中で打つ）・空の `/data`（`VOLUME`。`AUTHZDESK_DB=/data/authzdesk.db`）・`/licenses/`（authzdesk と minicbor の許しの文）だけ。port 8080）。中身と設定と秘密の確かめ（`ci/check-image.sh`）と、本物の OpenFGA v1.10.2 と並べて起こす確かめ（`ci/smoke-image.sh`）を、PR ごと（CI の job `image`）と tag ごと（`.github/workflows/release.yml`）に流し、通った image だけを ghcr.io に置く。動かし方は本の「動かす」（authzdesk・OpenFGA・Postgres の 3 つの container を default の network に置く）、出し方は「release を出す」。
