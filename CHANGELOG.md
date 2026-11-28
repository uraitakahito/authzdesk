# 変えたこと

版ごとに、API と画面と、呼ぶ先（OpenFGA）の要る版と、動かし方（設定）が変わったかを書く。release の tag は、その版の節（`## <版>`）が無いと通らない（`ci/check-release-version.sh`）。

## 0.1.0

まだ出していない。段ごとに足す。今入っている物:

- **サーバー**: binary `authzdesk-server`。待ち受ける所は環境変数 `AUTHZDESK_LISTEN`（既定は `0.0.0.0:8080`。ほかの設定は下の項と本の各ページ）。`GET /healthz`（生きているかと版と今の時刻の JSON）。止める合図（SIGTERM・SIGINT）で、走っている物を終えてから閉じる。
- **守り**: castlist・pagetray・callboard と同じ（`Host` が `127.0.0.1`・`localhost` だけ・時間切れ 5 秒・本文 2 MiB・`nosniff`・`Referrer-Policy`（JSON は `no-referrer`、画面は同じ origin の form に `Origin` が付くように `same-origin`）・画面の応答に CSP）。書く要求の `Origin` は、authzdesk 自身の origin だけを通し、よその origin は 403（自分の画面から付け外しを書くため）。無い道は 404、道が受けない method は 405 で、どちらも断る答えと同じ JSON の形。
- **共通の model**（`fga/model.fga`）: 使い手 › 組 › 区分 › 主体（`user`・`actor`・`app`・`tenant`・`area`・`actor_role`）。区分の `can_view`・`can_edit`・`can_manage`。
- **API の定義**（`model/`。Smithy）: `GetHealth`・`Check`（`POST /api/check`）・`CheckBatch`（`POST /api/check-batch`・50 件まで）と、定義から作った server の骨（`crates/authzdesk-sdk/`。判定の API が使う）。
- **判定の API**: `POST /api/check`・`POST /api/check-batch`（50 件まで）。資格は `Authorization: Bearer <使い手の鍵>`（authzdesk は hash だけを SQLite に持つ）。毎回 OpenFGA に `HIGHER_CONSISTENCY` で訊く（答えを覚えない）。よその使い手の区分は 403、混んでいる・OpenFGA が答えない時は 503（`errors.overloaded`・`errors.unavailable`。締め切りは受けてから 1.5 秒で、資格を引く待ちも含む）。設定は `AUTHZDESK_DB`・`AUTHZDESK_OPENFGA_URL`・`AUTHZDESK_OPENFGA_STORE_ID`・`AUTHZDESK_OPENFGA_MODEL_ID`・`AUTHZDESK_OPENFGA_TOKEN`・`AUTHZDESK_MAX_INFLIGHT`・`AUTHZDESK_OPENFGA_CONCURRENCY`・`AUTHZDESK_DEADLINE_MS`。起きる時に OpenFGA の model が在るかを見る（10 秒の内に読めなければ起きない）。
- **登録の命令**（binary `authzdesk`）: `app add`・`tenant add`・`area add`・`manager add|remove --by`・`key issue|list|revoke`。組と区分は OpenFGA を先に書き、流し直しで欠けが直る。
- **付け外しと記録**（server の lib。HTTP の道は下の画面）: 決まり（`can_manage`・`viewer` と `editor` だけ・主体の種類・区分の登録）と、記録 `grant_log`（未を先に置き、済み・変化無し・やめた）と、照らし直し（`AUTHZDESK_RECONCILE_SECS`。既定 60 秒）。
- **画面と人のサインイン**: `GET /`（管理する区分の一覧）・`GET /area?name=<区分>`（付いている主体・「群に居ない」の印・群の人から選んで足す form・外す button・最近の付け外し 20 行）・`POST /grant`・`POST /revoke`・`GET /auth/login`・`GET /auth/callback`・`POST /auth/logout`・`GET /static/app.css`。サインインは OIDC の認可 code ＋ PKCE（public の client）で、access token だけを受ける（RS256 だけ・JWKS の知らない kid は 1 分に 1 度まで取り直す・`iss`・期限と `nbf`・`iat` は 60 秒のずれまで・`token_use`・`client_id`・機械の token を断る）。session は表 `sessions`（migration 0003）に持ち、cookie `authzdesk_session`（`HttpOnly`・`SameSite=Lax`）には乱数の id だけを置く（サインインの後は新しい id。8 時間で切れる）。書く道は `Origin` を必須にし、`Sec-Fetch-Site` と CSRF の token を照らす。人は組の群を IdP の `ListUsersInGroup` で引いて選び、付ける前に群に居るかを確かめる（初めに 1 度 `DescribeUserPool` でプールを確かめ、群が 20 頁を越えれば誤りにする）。設定は `AUTHZDESK_OIDC_ISSUER`・`AUTHZDESK_OIDC_BACKCHANNEL`・`AUTHZDESK_OIDC_CLIENT_ID`・`AUTHZDESK_PUBLIC_URL`・`AUTHZDESK_IDP_USER_POOL_ID`（無ければ画面は「サインインが設定されていない」を出し、判定の API はそのまま動く）。本番の IdP（SigV4 の署名・TLS）は v0.1.0 に入れない。
- **image と release**: `ghcr.io/uraitakahito/authzdesk:v<版>`（arm64。空の image に binary `authzdesk-server`（ENTRYPOINT）と `authzdesk`（登録の命令。container の中で打つ）・空の `/data`（`VOLUME`。`AUTHZDESK_DB=/data/authzdesk.db`）・`/licenses/`（authzdesk と minicbor の許しの文）だけ。port 8080）。中身と設定と秘密の確かめ（`ci/check-image.sh`）と、本物の OpenFGA v1.10.2 と並べて起こす確かめ（`ci/smoke-image.sh`）を、PR ごと（CI の job `image`）と tag ごと（`.github/workflows/release.yml`）に流し、通った image だけを ghcr.io に置く。動かし方は本の「動かす」（authzdesk・OpenFGA・Postgres の 3 つの container を default の network に置く）、出し方は「release を出す」。
