# 動かす

Apple Container（`container` CLI）で、release の image と、それが抱える OpenFGA とその Postgres を動かす。authzdesk だけを host（authzdesk を動かす環境）の `127.0.0.1` に出し、LAN にもインターネットにも開かない。OpenFGA と Postgres は host に出さない（authzdesk だけが container の名で届く）。

> [!WARNING]
> 3 つの container（`authzdesk.box`・`authzdesk-openfga.box`・`authzdesk-pg.box`）と volume（`authzdesk-data`・`authzdesk-pg-data`）を起こす・止める・消す・バージョンを上げる・中で命令を打つ（下の「登録する」の `container exec authzdesk.box …`）のは、roster では **DevOps Engineer メンバーだけ**がする（repo の `.claude/roles/config.jsonc` の `infra.authzdesk` は `tpm`（手続き「TPM に相談」）で、`--name authzdesk.box`・`container stop authzdesk-openfga.box`・`-v authzdesk-pg-data`・宣言した名を的にする `container exec` などに当たる命令は、ほかのメンバーには断られる。`roster infra list` に持ち主が出る時は、持ち主の project の DevOps Engineer メンバーだけが打てる）。DevOps Engineer メンバーは、打つ前に `roster ask tpm` で、何が止まるか（使い手の判定・付け外しの画面）とお勧めを送り、答えを待つ（guard は相談したかを見ないので、自分で踏む）。ほかのメンバーは `roster ask devops` で頼む。host を起こし直した後は、HUMAN の `roster setup` も、止まっている 3 つを Postgres → OpenFGA → authzdesk の順に起こす（`infra.authzdesk` の `start`・`healthz` の宣言。roster の docs の運用の「[設定が宣言した container（段 8）](https://uraitakahito.github.io/roster/operations/#設定が宣言した-container段-8)」）。
>
> 下の「起こす」の 2（OpenFGA の migrate）と 4（store と model を作る）と、model を替える `model write` は、宣言した名を `--name` にも `-v` にも書かないので guard に当たらない。それでも、共有の OpenFGA の表の形と model を変える手なので、**DevOps Engineer メンバーだけが打つ**。

| 物 | 値 |
|---|---|
| image | `ghcr.io/uraitakahito/authzdesk:v<version>`（release に digest がある。arm64。起こす時は digest で書く） |
| container | `authzdesk.box`（`127.0.0.1:8805` → 中の 8080）・`authzdesk-openfga.box`（OpenFGA v1.10.2。publish しない）・`authzdesk-pg.box`（Postgres 17。publish しない） |
| network | 兄弟と同じ default の network（自前の network は作らない）。名でつなぐ（Apple Container の DNS は、domain の付いた名（`.box` など）だけを答える） |
| URL | 判定の API は `http://127.0.0.1:8805/api/check`。画面は host のブラウザから `http://127.0.0.1:8805/`。使い手は host の process から `127.0.0.1:8805` に訊く。同じ network の container の中からは `http://authzdesk.box:8080` に `Host: 127.0.0.1` を付けて訊く（付けないと、守りの層の `Host` の決まりで 403 に断られる。「[使い手を足す](clients.md)」） |
| data | volume `authzdesk-data`（`/data/authzdesk.db`: 使い手・組・区分・資格の hash・付け外しの記録・session）と、volume `authzdesk-pg-data`（OpenFGA の store・model・tuple） |
| 記録 | `container logs authzdesk.box`（stdout だけ。起きた時の行・止める合図・守りが断った要求の行・付け外しと照らし直しの行。判定ごとの行は出さない） |

image に入っているのは、server の binary `/authzdesk-server`（ENTRYPOINT）・登録の命令の binary `/authzdesk`・空の `/data`・許しの文の `/licenses/`（第三者の crate の一覧・Rust の std と musl libc の文・authzdesk の LICENSE。[release を出す](release.md) の「image に入る物」）だけ。秘密は image に入れない（OpenFGA の鍵は、起こす時の環境で渡す）。

## 設定

環境変数で渡す。起きる時に 1 度読み、形が違えば、訳を出して起きない。表は `crates/server/src/config.rs` の頭（サインインの物は「[画面とサインイン](ui.md)」の「設定」）。

| 名 | authzdesk.box に渡す値 |
|---|---|
| `AUTHZDESK_LISTEN` | 書かない（image の既定の `0.0.0.0:8080`） |
| `AUTHZDESK_DB` | 書かない（image の既定の `/data/authzdesk.db`。volume `authzdesk-data` を `/data` に付ける） |
| `AUTHZDESK_OPENFGA_URL` | `http://authzdesk-openfga.box:8081`（OpenFGA の gRPC の口） |
| `AUTHZDESK_OPENFGA_STORE_ID`・`AUTHZDESK_OPENFGA_MODEL_ID` | 下の「store と model を作る」で出た id |
| `AUTHZDESK_OPENFGA_TOKEN` | OpenFGA の preshared key（OpenFGA に渡した物と同じ字。下の `authzdesk.env` で渡す） |
| `AUTHZDESK_OIDC_ISSUER` | `http://127.0.0.1:8814/us-east-1_6ebf15f14`（ブラウザが行く認可の道の頭で、token の `iss` と字で照らす値） |
| `AUTHZDESK_OIDC_BACKCHANNEL` | `http://idp.box:4566/us-east-1_6ebf15f14`（共有の IdP の Floci の container の名。同じ default の network） |
| `AUTHZDESK_OIDC_CLIENT_ID` | IdP に登録した authzdesk の client（名 `authzdesk-ui`）の id |
| `AUTHZDESK_PUBLIC_URL` | `http://127.0.0.1:8805` |
| `AUTHZDESK_IDP_USER_POOL_ID` | IdP のプール（名 `shared-dev`・id `us-east-1_6ebf15f14`） |

- Floci の discovery は、要求の `Host` に依らず、認可・token・JWKS の道を `http://127.0.0.1:8814/…` で返す（2027-01-01 に、共有の IdP で 2 つの `Host` で確かめた）。だから、認可の道はブラウザが行ける名のままで、token と JWKS は backchannel（`idp.box:4566`）に読み替わる。
- container の中の `127.0.0.1` は container 自身なので、server が行く先（OpenFGA・IdP）は、みな container の名で書く。

## 起こす

順は Postgres → OpenFGA の migrate → OpenFGA → store と model → authzdesk。`<pg の鍵>` と `<OpenFGA の鍵>` は、起こす人が作る乱数の字。命令の引数（`-e NAME=<鍵>`）には書かない（shell の履歴と process の一覧に残る）。repo の外の、起こす人だけが読める file に置き、`--env-file` で渡す（repo にも結果のページにも書かない）。

```sh
# 0. 鍵の file（repo の外。起こす人だけが読める）
mkdir -p -m 700 ~/.config/authzdesk
umask 077
# 鍵は打つ時に字を見せない read -rs で受ける（here-document に字で書くと、shell の履歴に鍵が残る）。
read -rs PG_KEY      # <pg の鍵> を打つ（字は出ない）
read -rs FGA_KEY     # <OpenFGA の鍵> を打つ（字は出ない）
printf 'POSTGRES_PASSWORD=%s\n' "$PG_KEY" > ~/.config/authzdesk/pg.env
printf 'OPENFGA_DATASTORE_URI=postgres://openfga:%s@authzdesk-pg.box:5432/openfga?sslmode=disable\nOPENFGA_AUTHN_PRESHARED_KEYS=%s\n' "$PG_KEY" "$FGA_KEY" > ~/.config/authzdesk/openfga.env
printf 'FGA_API_TOKEN=%s\n' "$FGA_KEY" > ~/.config/authzdesk/fga.env
printf 'AUTHZDESK_OPENFGA_TOKEN=%s\n' "$FGA_KEY" > ~/.config/authzdesk/authzdesk.env
unset PG_KEY FGA_KEY

# 1. Postgres 17（publish しない）。Apple Container の volume は ext4 で、根に lost+found が在り、初めの initdb は空でない
#    置き場を断るので、PGDATA を 1 段下にする（兄弟の Postgres の container も同じ形）
container run -d --name authzdesk-pg.box -v authzdesk-pg-data:/var/lib/postgresql/data \
  -e PGDATA=/var/lib/postgresql/data/pgdata \
  -e POSTGRES_USER=openfga -e POSTGRES_DB=openfga --env-file ~/.config/authzdesk/pg.env \
  postgres:17-alpine@sha256:f9cf3e1f0066f0eb0c48707d864f0ac5941e9ff454a072077d97a4d278d07d73

# 2. OpenFGA の migrate（使い捨て。表を作る・バージョンを上げる。datastore の URI は openfga.env の OPENFGA_DATASTORE_URI）
container run --rm --env-file ~/.config/authzdesk/openfga.env \
  openfga/openfga:v1.10.2@sha256:5f53b133cb310f9014c4f85b702ce488b8fbd625933b86de0c54365e9f5e9139 \
  migrate --datastore-engine postgres

# 3. OpenFGA v1.10.2（publish しない。preshared key を付ける。鍵と datastore の URI は openfga.env）
container run -d --name authzdesk-openfga.box -e OPENFGA_AUTHN_METHOD=preshared \
  --env-file ~/.config/authzdesk/openfga.env \
  openfga/openfga:v1.10.2@sha256:5f53b133cb310f9014c4f85b702ce488b8fbd625933b86de0c54365e9f5e9139 \
  run --datastore-engine postgres \
  --playground-enabled=false --log-level warn \
  --datastore-max-open-conns 100 --datastore-max-idle-conns 100

# 4. store と model（fga/model.fga）。OpenFGA は host に出さないので、OpenFGA の CLI も同じ network の container で打つ
#    （鍵は fga.env の FGA_API_TOKEN）。openfga/cli の image は scratch で、image に無い folder（/fga など）には
#    Apple Container が -v を付けられない（mount failed with errno 20）。image に在る /tmp の下に付ける
container run --rm -v "$PWD/fga:/tmp/fga:ro" --env-file ~/.config/authzdesk/fga.env \
  openfga/cli:v0.8.2@sha256:31a565d14d1c5ca8170d3a2225eb66517d9f490539967bcb3421613c5e2538a4 \
  store create --api-url http://authzdesk-openfga.box:8080 \
  --name authzdesk --model /tmp/fga/model.fga
# 出た JSON の .store.id と .model.authorization_model_id を、下の authzdesk.box の環境に書く

# 5. authzdesk（release の digest で。OpenFGA の鍵は authzdesk.env）
container image pull ghcr.io/uraitakahito/authzdesk@sha256:<digest>
container run -d --name authzdesk.box -p 127.0.0.1:8805:8080 -v authzdesk-data:/data \
  --env-file ~/.config/authzdesk/authzdesk.env \
  -e AUTHZDESK_OPENFGA_URL=http://authzdesk-openfga.box:8081 \
  -e AUTHZDESK_OPENFGA_STORE_ID=<store> -e AUTHZDESK_OPENFGA_MODEL_ID=<model> \
  -e AUTHZDESK_OIDC_ISSUER=http://127.0.0.1:8814/us-east-1_6ebf15f14 \
  -e AUTHZDESK_OIDC_BACKCHANNEL=http://idp.box:4566/us-east-1_6ebf15f14 \
  -e AUTHZDESK_OIDC_CLIENT_ID=<client> \
  -e AUTHZDESK_PUBLIC_URL=http://127.0.0.1:8805 \
  -e AUTHZDESK_IDP_USER_POOL_ID=us-east-1_6ebf15f14 \
  ghcr.io/uraitakahito/authzdesk@sha256:<digest>
```

- OpenFGA の形は、段 1c で一番速かった物（[速さの測り](bench.md)。問いごとの log を止め、DB の接続を 100 に）。check の cache は既定（無効）のまま（authzdesk は毎回 `HIGHER_CONSISTENCY` で訊くので、cache を有効にしても効かない）。
- image の digest は、tag の manifest list の物（Docker Hub の `hub.docker.com/v2/repositories/<repo>/tags/<tag>` の `digest`。2026-11-29 に引いた。arm64 を含む。同じ引き方で、openfga/openfga:v1.10.2 は CI が固めた digest と合った）。バージョンを上げる時は、digest も引き直す。
- openfga/cli の container の入口は `fga`（`container run --rm openfga/cli:v0.8.2@sha256:… --version` が `fga v0.8.2` を出す。2026-11-29 に DevOps Engineer メンバーが確かめた）。だから 4 の引数は `store create` から始める。
- authzdesk は、起きる時に OpenFGA の model が在るかを見る（10 秒の内に読めなければ、訳「OpenFGA の model を…」を出して起きない）。OpenFGA より先に起こすと起きないので、3 と 4 の後に起こす。
- model を替えた時は、4 と同じ CLI の container（`--env-file`・`--api-url` も同じ）で `model write --store-id <store> --file /tmp/fga/model.fga` を打って（4 と同じく `-v "$PWD/fga:/tmp/fga:ro"` で付ける）新しい model を書き、出た id で authzdesk.box を起こし直す（環境を替えるので、止めて消し、5 の `container run` を打ち直す。volume はそのまま）。

> [!WARNING]
> `-p` には必ず `127.0.0.1:` を書く。`-p 8805:8080` と書くと LAN に開く。OpenFGA と Postgres には `-p` を書かない。

## 登録する

登録は、authzdesk.box の中の命令 `/authzdesk` で打つ（server と同じ環境変数で、同じ DB と OpenFGA に当たる。命令の一覧と順は「[登録と付け外し](registry.md)」。使い手を足す時の流れと IdP の用意は「[使い手を足す](clients.md)」）。

```sh
container exec authzdesk.box /authzdesk app add webcapture --subjects people
container exec authzdesk.box /authzdesk tenant add webcapture/acme --groups idp:acme
container exec authzdesk.box /authzdesk area add webcapture/acme/exemptions
container exec authzdesk.box /authzdesk manager add webcapture/acme user:idp/<sub> --by <名>
container exec authzdesk.box /authzdesk key issue webcapture   # 鍵の字は 1 度だけ出る。使い手の秘密の置き場に写す
```

<!-- 前の見出し「止める・起こし直す・版を上げる」へのリンク（roster の設定に取り込んだ写しに在る）の着く所。消さない。 -->
<div id="止める起こし直す版を上げる"></div>

## 止める・起こし直す・バージョンを上げる

```sh
container stop authzdesk.box
container start authzdesk.box
```

- 止める合図で、走っている問い合わせを終えてから閉じる。止めている間、使い手の判定は届かない（使い手には 503 か、つなげない誤りに見える）。
- バージョンを上げる時は、止めて消し、新しいバージョンの digest で「起こす」の 5 を打つ（volume `authzdesk-data` はそのまま付ける。DB の形は、起きる時に authzdesk が新しいバージョンに合わせる）。戻す時は、前のバージョンで同じことをする（ただし、新しいバージョンが DB の形を進めた後は、前のバージョンで開けない時がある。そのバージョンの CHANGELOG を見る）。
- host を起こし直すと止まったままになる。`container system start` の後に、Postgres → OpenFGA → authzdesk の順に `container start` を打ち、「確かめる」をする（roster を使う環境では、HUMAN が roster の project の folder で `roster setup` を打てば、この順に起こし、`/healthz` と 3 つが動いているかも確かめる）。

```sh
container stop authzdesk.box
container delete authzdesk.box
```

## 確かめる

起こした後（バージョンを上げた後も）に見る。DevOps Engineer メンバーは、結果のページに、それぞれの結果を書く。

確かめには、確かめ専用の登録（使い手 `devops-smoke`・組 `devops-smoke/acme`（群 `idp:acme`）・区分 `devops-smoke/acme/check`・その鍵）を使う。v0.1.0 を起こした時に作り、HUMAN の決めで残してある（2026-11-29）。バージョンを上げた後も、同じ登録で判定と区分の画面を見る（新しく作らない。Web Capture などの本当の使い手の登録には触らない）。CI の確かめ（`ci/smoke-image.sh`）は GitHub の docker で流れるので、Apple Container の名の引き方・volume の持ち主・Floci への口は、ここで初めて確かめる。

1. `container list` で 3 つが `running`。
2. `curl -s http://127.0.0.1:8805/healthz` が `{"status":"ok","version":"<version>","now":"…"}` を返す（`version` が起こしたバージョン。OpenFGA には訊かない）。
3. 確かめ専用の鍵で判定が答える: 使い手 `devops-smoke` の鍵は、repo の外の、起こす人だけが読める file（`~/.config/authzdesk/devops-smoke.key`。`600`）に置く（初めの 1 度だけ、上の「登録する」の `key issue devops-smoke` で出し、出た字を `read -rs` で受けて書く。バージョンを上げた後は新しく出さない）。鍵は命令の字に書かず、header の file で渡す:

   ```sh
   printf 'Authorization: Bearer %s\n' "$(cat ~/.config/authzdesk/devops-smoke.key)" > /tmp/authzdesk-smoke-auth && chmod 600 /tmp/authzdesk-smoke-auth
   curl -s -X POST -H @/tmp/authzdesk-smoke-auth -H 'Content-Type: application/json' \
     --data '{"subject":"user:idp/<管理者の sub>","relation":"can_manage","area":"devops-smoke/acme/check"}' \
     http://127.0.0.1:8805/api/check    # {"allowed":true} を返す
   rm /tmp/authzdesk-smoke-auth
   ```
4. `container stop authzdesk.box` と `container start authzdesk.box` の後も、3 の鍵で判定が答え、`container exec authzdesk.box /authzdesk key list devops-smoke` に鍵が残る（DB が volume に在る）。
5. `curl -s -o /dev/null -w '%{http_code} %{redirect_url}\n' http://127.0.0.1:8805/auth/login` が `303` で、`Location` が `http://127.0.0.1:8814/` で始まる（ブラウザが行ける認可の道）。
6. ブラウザでサインインし、区分の画面（`/area?name=<区分>`）で群の人の一覧が引ける（503 にならない。backchannel で IdP の `ListUsersInGroup` に届いている）。
7. `lsof -nP -iTCP:8805 -sTCP:LISTEN` が `127.0.0.1:8805` だけを出す（`*:` で始まる行があれば LAN に開いている）。
8. `container logs authzdesk.box` の頭の行が `authzdesk <version> listen=0.0.0.0:8080` で終わる。403 になる時は、`refused` の行（`reason="host"` は `Host` が `127.0.0.1`・`localhost` でない、`reason="origin"` はよその `Origin` の付いた書く要求）を読む。
