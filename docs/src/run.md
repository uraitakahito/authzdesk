# 動かす

Apple Container（`container` CLI）で、release の image と、それが抱える OpenFGA とその Postgres を動かす。authzdesk だけを host（authzdesk を動かす機械）の `127.0.0.1` に出し、LAN にもインターネットにも開かない。OpenFGA と Postgres は host に出さない（authzdesk だけが container の名で届く）。

> [!WARNING]
> 3 つの container（`authzdesk.box`・`authzdesk-openfga.box`・`authzdesk-pg.box`）と volume（`authzdesk-data`・`authzdesk-pg-data`）を起こす・止める・消す・版を上げるのは、roster では **DevOps Engineer 担当だけ**がする（repo の `.claude/roles/config.jsonc` の `infra.authzdesk` は `tpm` で、`--name authzdesk.box`・`container stop authzdesk-openfga.box`・`-v authzdesk-pg-data` などに当たる命令は、ほかの担当には断られる）。ほかの担当は `roster ask devops` で頼む。

| 物 | 値 |
|---|---|
| image | `ghcr.io/uraitakahito/authzdesk:v<version>`（release に digest がある。arm64。起こす時は digest で書く） |
| container | `authzdesk.box`（`127.0.0.1:8805` → 中の 8080）・`authzdesk-openfga.box`（OpenFGA v1.10.2。publish しない）・`authzdesk-pg.box`（Postgres 17。publish しない） |
| network | 兄弟と同じ default の network（自前の network は作らない）。名でつなぐ（Apple Container の DNS は、domain の付いた名（`.box` など）だけを答える） |
| URL | 判定の API は `http://127.0.0.1:8805/api/check`。画面は host のブラウザから `http://127.0.0.1:8805/` |
| data | volume `authzdesk-data`（`/data/authzdesk.db`: 使い手・組・区分・資格の hash・付け外しの記録・session）と、volume `authzdesk-pg-data`（OpenFGA の store・model・tuple） |
| 記録 | `container logs authzdesk.box`（stdout だけ。起きた時の行・止める合図・守りが断った要求の行・付け外しと照らし直しの行。判定ごとの行は出さない） |

image に入っているのは、server の binary `/authzdesk-server`（ENTRYPOINT）・登録の命令の binary `/authzdesk`・空の `/data`・許しの文の `/licenses/`（authzdesk の LICENSE と minicbor の LICENSE.md）だけ。秘密は image に入れない（OpenFGA の鍵は、起こす時の環境で渡す）。

## 設定

環境変数で渡す。起きる時に 1 度読み、形が違えば、訳を出して起きない。表は `crates/server/src/config.rs` の頭（サインインの物は「[画面とサインイン](ui.md)」の「設定」）。

| 名 | authzdesk.box に渡す値 |
|---|---|
| `AUTHZDESK_LISTEN` | 書かない（image の既定の `0.0.0.0:8080`） |
| `AUTHZDESK_DB` | 書かない（image の既定の `/data/authzdesk.db`。volume `authzdesk-data` を `/data` に付ける） |
| `AUTHZDESK_OPENFGA_URL` | `http://authzdesk-openfga.box:8081`（OpenFGA の gRPC の口） |
| `AUTHZDESK_OPENFGA_STORE_ID`・`AUTHZDESK_OPENFGA_MODEL_ID` | 下の「store と model を作る」で出た id |
| `AUTHZDESK_OPENFGA_TOKEN` | OpenFGA の preshared key（OpenFGA に渡した物と同じ字） |
| `AUTHZDESK_OIDC_ISSUER` | `http://127.0.0.1:4566/us-east-1_43d2d07e0`（ブラウザが行く認可の道の頭で、token の `iss` と字で照らす値） |
| `AUTHZDESK_OIDC_BACKCHANNEL` | `http://idp.capture-ledger:4566/us-east-1_43d2d07e0`（IdP の Floci の container の名。同じ default の network） |
| `AUTHZDESK_OIDC_CLIENT_ID` | IdP に登録した authzdesk の client |
| `AUTHZDESK_PUBLIC_URL` | `http://127.0.0.1:8805` |
| `AUTHZDESK_IDP_USER_POOL_ID` | IdP のプール（`us-east-1_43d2d07e0`） |

- Floci の discovery は、要求の `Host` に依らず、認可・token・JWKS の道を `http://127.0.0.1:4566/…` で返す（2026-11-29 に 2 つの `Host` で確かめた）。だから、認可の道はブラウザが行ける名のままで、token と JWKS は backchannel（`idp.capture-ledger:4566`）に読み替わる。
- container の中の `127.0.0.1` は container 自身なので、server が行く先（OpenFGA・IdP）は、みな container の名で書く。

## 起こす

順は Postgres → OpenFGA の migrate → OpenFGA → store と model → authzdesk。`<pg の鍵>` と `<OpenFGA の鍵>` は、起こす人が作る乱数の字（環境だけに置き、repo にも結果のページにも書かない）。

```sh
# 1. Postgres 17（publish しない）
container run -d --name authzdesk-pg.box -v authzdesk-pg-data:/var/lib/postgresql/data \
  -e POSTGRES_USER=openfga -e POSTGRES_PASSWORD=<pg の鍵> -e POSTGRES_DB=openfga \
  postgres:17-alpine

# 2. OpenFGA の migrate（使い捨て。表を作る・版を上げる）
container run --rm openfga/openfga:v1.10.2@sha256:5f53b133cb310f9014c4f85b702ce488b8fbd625933b86de0c54365e9f5e9139 \
  migrate --datastore-engine postgres \
  --datastore-uri 'postgres://openfga:<pg の鍵>@authzdesk-pg.box:5432/openfga?sslmode=disable'

# 3. OpenFGA v1.10.2（publish しない。preshared key を付ける）
container run -d --name authzdesk-openfga.box \
  -e OPENFGA_AUTHN_METHOD=preshared -e OPENFGA_AUTHN_PRESHARED_KEYS=<OpenFGA の鍵> \
  openfga/openfga:v1.10.2@sha256:5f53b133cb310f9014c4f85b702ce488b8fbd625933b86de0c54365e9f5e9139 \
  run --datastore-engine postgres \
  --datastore-uri 'postgres://openfga:<pg の鍵>@authzdesk-pg.box:5432/openfga?sslmode=disable' \
  --playground-enabled=false --log-level warn \
  --datastore-max-open-conns 100 --datastore-max-idle-conns 100

# 4. store と model（fga/model.fga）。OpenFGA は host に出さないので、OpenFGA の CLI も同じ network の container で打つ
container run --rm -v "$PWD/fga:/fga:ro" openfga/cli:v0.8.2 \
  store create --api-url http://authzdesk-openfga.box:8080 --api-token <OpenFGA の鍵> \
  --name authzdesk --model /fga/model.fga
# 出た JSON の .store.id と .model.authorization_model_id を、下の authzdesk.box の環境に書く

# 5. authzdesk（release の digest で）
container image pull ghcr.io/uraitakahito/authzdesk@sha256:<digest>
container run -d --name authzdesk.box -p 127.0.0.1:8805:8080 -v authzdesk-data:/data \
  -e AUTHZDESK_OPENFGA_URL=http://authzdesk-openfga.box:8081 \
  -e AUTHZDESK_OPENFGA_STORE_ID=<store> -e AUTHZDESK_OPENFGA_MODEL_ID=<model> \
  -e AUTHZDESK_OPENFGA_TOKEN=<OpenFGA の鍵> \
  -e AUTHZDESK_OIDC_ISSUER=http://127.0.0.1:4566/us-east-1_43d2d07e0 \
  -e AUTHZDESK_OIDC_BACKCHANNEL=http://idp.capture-ledger:4566/us-east-1_43d2d07e0 \
  -e AUTHZDESK_OIDC_CLIENT_ID=<client> \
  -e AUTHZDESK_PUBLIC_URL=http://127.0.0.1:8805 \
  -e AUTHZDESK_IDP_USER_POOL_ID=us-east-1_43d2d07e0 \
  ghcr.io/uraitakahito/authzdesk@sha256:<digest>
```

- OpenFGA の形は、段 1c で一番速かった物（[速さの測り](bench.md)。問いごとの log を止め、DB の接続を 100 に）。check の cache は既定（無効）のまま（authzdesk は毎回 `HIGHER_CONSISTENCY` で訊くので、cache を有効にしても効かない）。
- authzdesk は、起きる時に OpenFGA の model が在るかを見る（10 秒の内に読めなければ、訳「OpenFGA の model を…」を出して起きない）。OpenFGA より先に起こすと起きないので、3 と 4 の後に起こす。
- model を替えた時は、4 と同じ CLI の container で `model write --store-id <store> --file /fga/model.fga` を打って新しい model を書き、出た id で authzdesk.box を起こし直す（環境を替えるので、止めて消し、5 の `container run` を打ち直す。volume はそのまま）。

> [!WARNING]
> `-p` には必ず `127.0.0.1:` を書く。`-p 8805:8080` と書くと LAN に開く。OpenFGA と Postgres には `-p` を書かない。

## 登録する

登録は、authzdesk.box の中の命令 `/authzdesk` で打つ（server と同じ環境変数で、同じ DB と OpenFGA に当たる。命令の一覧と順は「[登録と付け外し](registry.md)」）。

```sh
container exec authzdesk.box /authzdesk app add webcapture --subjects people
container exec authzdesk.box /authzdesk tenant add webcapture/acme --groups idp:acme
container exec authzdesk.box /authzdesk area add webcapture/acme/exemptions
container exec authzdesk.box /authzdesk manager add webcapture/acme user:idp/<sub> --by <名>
container exec authzdesk.box /authzdesk key issue webcapture   # 鍵の字は 1 度だけ出る。使い手の秘密の置き場に写す
```

## 止める・起こし直す・版を上げる

```sh
container stop authzdesk.box
container start authzdesk.box
```

- 止める合図で、走っている問い合わせを終えてから閉じる。止めている間、使い手の判定は届かない（使い手には 503 か、つなげない誤りに見える）。
- 版を上げる時は、止めて消し、新しい版の digest で「起こす」の 5 を打つ（volume `authzdesk-data` はそのまま付ける。DB の形は、起きる時に authzdesk が新しい版に合わせる）。戻す時は、前の版で同じことをする（ただし、新しい版が DB の形を進めた後は、前の版で開けない時がある。その版の CHANGELOG を見る）。
- host の機械を起こし直すと止まったままになる。`container system start` の後に、Postgres → OpenFGA → authzdesk の順に `container start` を打ち、「確かめる」をする。

```sh
container stop authzdesk.box
container delete authzdesk.box
```

## 確かめる

起こした後（版を上げた後も）に見る。DevOps Engineer 担当は、結果のページに、それぞれの結果を書く。CI の確かめ（`ci/smoke-image.sh`）は GitHub の docker で流れるので、Apple Container の名の引き方・volume の持ち主・Floci への口は、ここで初めて確かめる。

1. `container list` で 3 つが `running`。
2. `curl -s http://127.0.0.1:8805/healthz` が `{"status":"ok","version":"<version>","now":"…"}` を返す（`version` が起こした版。OpenFGA には訊かない）。
3. 試しの鍵で判定が答える: 上の「登録する」で試しの使い手・組・区分・管理者と鍵を作り、`curl -s -X POST -H 'Authorization: Bearer <鍵>' -H 'Content-Type: application/json' --data '{"subject":"user:idp/<sub>","relation":"can_manage","area":"<区分>"}' http://127.0.0.1:8805/api/check` が `{"allowed":true}` を返す。
4. `container stop authzdesk.box` と `container start authzdesk.box` の後も、3 の鍵で判定が答え、`container exec authzdesk.box /authzdesk key list <使い手>` に鍵が残る（DB が volume に在る）。
5. `curl -s -o /dev/null -w '%{http_code} %{redirect_url}\n' http://127.0.0.1:8805/auth/login` が `303` で、`Location` が `http://127.0.0.1:4566/` で始まる（ブラウザが行ける認可の道）。
6. ブラウザでサインインし、区分の画面（`/area?name=<区分>`）で群の人の一覧が引ける（503 にならない。backchannel で IdP の `ListUsersInGroup` に届いている）。
7. `lsof -nP -iTCP:8805 -sTCP:LISTEN` が `127.0.0.1:8805` だけを出す（`*:` で始まる行があれば LAN に開いている）。
8. `container logs authzdesk.box` の頭の行が `authzdesk <version> listen=0.0.0.0:8080` で終わる。403 になる時は、`refused` の行（`reason="host"` は `Host` が `127.0.0.1`・`localhost` でない、`reason="origin"` はよその `Origin` の付いた書く要求）を読む。
