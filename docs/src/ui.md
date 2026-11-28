# 画面とサインイン

組の管理者が、IdP にサインインし、authzdesk の画面で区分の閲覧（`viewer`）・編集（`editor`）を付け外しする。付け外しは「登録と付け外し」の決まりのまま（する人は、session の `user:idp/<sub>`）。

## 道

| 道 | 中身 |
|---|---|
| `GET /` | サインインしていなければ、サインインの link。していれば、自分が管理する区分の一覧 |
| `GET /area?name=<区分>` | 区分に付いている主体（名・関係・「群に居ない」の印）・人を足す form・外す button・最近の付け外し（記録の新しい 20 行）。管理者でなければ 403 |
| `POST /grant`・`POST /revoke` | 付け外し（form の欄 `area`・`relation`・`subject`・`csrf`。柵の使い手の区分は `subject` の代わりに `role`）。済めば 303 で区分の画面へ。誤りは字の画面で、400（形・群に居ない）・403（管理していない）・404（区分が無い）・409（同じ tuple の付け外しが途中）・503（OpenFGA か IdP に届かない） |
| `GET /auth/login`・`GET /auth/callback`・`POST /auth/logout` | サインインとサインアウト |
| `GET /static/app.css` | 画面の CSS（authzdesk が配る file 1 つ） |

- 区分の名は `/` を含むので、道に置かず、query と form の欄に置く。名の形は、判定の API の定義と同じ物で先に確かめる（違えば 400）。
- 画面の道は、判定の API の資格（Bearer の鍵）の層を通らない。入口の守り（`Host`・`Origin`・CSP・時間切れ・本文の上限）の後ろに在る。
- 入口の区分の一覧は、登録した区分ごとに `can_manage` を、判定の API と同じ係（受け入れの件数・OpenFGA の枠・締め切り）を通して、50 件ずつ一括で訊く。限り: どの使い手の区分も含めて登録したすべての区分を訊き、すべての一括が 1 つの締め切り（既定 1.5 秒）を分け合い、一括ごとに受け入れの枠を待たずに取る。だから、区分が数百になるか、判定の API が混んで枠の空きが足りないと、入口は 503「混んでいる」（OpenFGA に届かない時は「判定の係に届かない」）になる。v0.1.0 の区分は数個なので起きない。区分が多くなる前に、組の管理者の組を先に引いて絞るか、OpenFGA の ListObjects を使う形にする（後の課題）。
- 区分の画面の主体は、OpenFGA の Read を強い一貫で引く（`viewer`・`editor` だけを出す）。
- 字は日本語だけ。

## サインイン

OIDC の認可 code ＋ PKCE（`S256`）・`scope=openid`・public の client（client secret は持たない）。

1. `GET /auth/login`: state と PKCE の verifier を作り、表 `sessions` に「サインイン前」の行（10 分で切れる）として置く。cookie には、その行の乱数の id だけを置く。ブラウザを IdP の認可の道へ送る。
2. `GET /auth/callback`: cookie の id と戻りの state の両方が合う行だけを引いて消す（1 度だけ使える。よその頁が違う state で連れてきても行は消さず、本物の IdP の戻りは通る）。code を access token に替え、確かめる。
3. 確かめが通れば、新しい id の「サインインの後」の行（8 時間で切れる）を置き、cookie を新しい id に替える（session fixation を防ぐ。サインイン前の id はもう使えない）。
4. `POST /auth/logout`: 行を消し、cookie を消して、自分の `/` へ 303 で戻す（IdP の logout の道へは送らない）。

token の確かめ（access token だけを使う）:

- 署名は RS256 だけを受ける。token の頭の `alg` には従わない（`none`・`HS256` を断る）。
- 鍵は IdP の JWKS。覚えておき、知らない `kid` の token が来た時だけ取り直す（取り直しは 1 分に 1 度まで。IdP が鍵を替えた時に通る）。
- `iss` が `AUTHZDESK_OIDC_ISSUER` と字で同じ・期限（時計のずれは 60 秒まで許す）・`nbf`（まだ効かない）と `iat`（出した時刻が先）が今より 60 秒を越えて後なら断る・`token_use` が `access`（ID token を断る）・`client_id` が authzdesk の client（よその client を断る）・`sub` が `client_id` と違う（機械の token を断る）。
- 名は `username`（無ければ `sub`）。記録と tuple は `sub` で持ち、名は表示だけに使う（IdP のプールを作り直すと `sub` が替わり、名と食い違うことがある）。

## 人を選ぶ（IdP の群）

組の登録の群（`tenant add --groups idp:<群>`）の人を、IdP の `ListUsersInGroup` で引き、人を足す form の一覧にする（`sub` と名）。任意の人を引く口は、API にも画面にも出さない。

- 付ける前に、相手がその組の群に居るかを server で確かめる（居なければ 400「群に居ない人は付けられない」）。外すのは、群から外れた人も外せる。
- 区分の画面では、付いている人のうち組の群に居ない人に「群に居ない」の印を出す（名が分からないので `sub` を出す）。群から外れた人を消すのは、管理者の手。
- 柵の使い手（`--subjects actors`）の区分では、castlist の役割の名を打つ欄も出す（`actor_role:<役割>#member`。群は引かない）。
- 呼び方は、手元の IdP（Floci）の Cognito の JSON の API: backchannel の origin の `/` に `POST`、`x-amz-target: AWSCognitoIdentityProviderService.ListUsersInGroup`、本文 `{"UserPoolId", "GroupName"}`（続きは `NextToken`）。Floci は署名を見ないので、`Authorization` は署名の形だけの値を送る。IdP に無い群は、人の居ない群として扱う（記録に 1 行残す）。
- 初めに 1 度、`DescribeUserPool` でプールが在るかを見る。無ければ（`AUTHZDESK_IDP_USER_POOL_ID` の誤り）、区分の画面と付ける form は 503「プールが無い」になる（みなの「群に居ない」に化けさせない）。IdP がその操作を持たない（`UnsupportedOperation`）時は、記録に残して確かめを飛ばす。手元の Floci は `DescribeUserPool` を持つ（無いプールには `ResourceNotFoundException` を返す。2026-11-29 に、在るプールを読まない問いで確かめた）。
- 1 つの群は 20 頁（1 頁は IdP の既定で 60 人まで）まで引く。越えたら打ち切らずに 503「群の人が多すぎる」にする（打ち切った先の人が「群に居ない」に化けないように）。
- IdP に届かない時の頁には「IdP に届かない」だけを出し、URL や誤りの字は記録（stdout）だけに残す。
- 本番の IdP（IAM の役割で `ListUsersInGroup` だけを許し、SigV4 で署名する）と、IdP に TLS（https）で行くことは、v0.1.0 に入れない（server が IdP に行く HTTP の client は、http だけを持つ）。

## 設定

サインインの設定は、みな書くか、みな書かない（`AUTHZDESK_OIDC_BACKCHANNEL` だけは書かなくてよい）。欠けていれば、訳を出して起きない。みな無ければ、画面は「サインインが設定されていない」を出し、判定の API はそのまま動く。

| 名 | 中身 | 既定 |
|---|---|---|
| `AUTHZDESK_OIDC_ISSUER` | IdP の issuer。token の `iss` と字で照らす値で、ブラウザが行く認可の道の頭でもある | 無い |
| `AUTHZDESK_OIDC_BACKCHANNEL` | server が IdP に行く頭（discovery `<頭>/.well-known/openid-configuration`・JWKS・token の取り替え・群の一覧）。discovery が返す token と JWKS の道のうち、issuer と同じ origin の物だけを、これに読み替える（別の origin の道と、認可の道は読み替えない） | issuer と同じ |
| `AUTHZDESK_OIDC_CLIENT_ID` | IdP に登録した authzdesk の client（public・secret 無し・code ＋ PKCE） | 無い |
| `AUTHZDESK_PUBLIC_URL` | ブラウザが authzdesk に来る頭。callback は `<頭>/auth/callback`（IdP の登録と字で合わせる） | 無い |
| `AUTHZDESK_IDP_USER_POOL_ID` | 群の人を引く IdP のプール | 無い |

container の中で authzdesk を動かすと、issuer の `127.0.0.1:4566` は container 自身を指す。その時は、`AUTHZDESK_OIDC_BACKCHANNEL` に container から IdP に届く名を入れる（issuer はブラウザと token の `iss` に合わせたまま）。

期限の切れた session の行は、付け外しの照らし直しの回し（`AUTHZDESK_RECONCILE_SECS`）ごとに消す。
