# 使い手を足す

authzdesk に判定を訊く道具（使い手）を 1 つ足す時の流れ。登録の命令の中身は「[登録と付け外し](registry.md)」、container の起こし方と命令の打ち方は「[動かす](run.md)」。ここでは、それらをどの順に誰がするかと、IdP（人の身元を出すサービス）と container の間で気をつける所を書く。

## 流れ

| 段 | 誰が | する事 |
|---|---|---|
| 1. 形を決める | 使い手を作る人 | 使い手の名・組と区分の名・組の群（IdP の群）・組の管理者・人だけか柵か（`--subjects people\|actors`）・使い手が host で動くか container で動くかを決める。区分ごとに付くのは閲覧と編集だけで、管理は組にしか付かない（「[権限の形と API](model.md)」） |
| 2. IdP の用意 | IdP の持ち主と使い手を作る人 | 使い手が人の token を受けるなら、その app client を作る。組の群と、群に入れる利用者を作る（下の「IdP の app client」） |
| 3. 登録 | DevOps Engineer メンバー | authzdesk.box の中で `app` → `tenant` → `area` → `manager` → `key` の順に打つ（「動かす」の「登録する」）。`key issue` の鍵の字は 1 度だけ出るので、使い手の秘密の置き場にじかに写す（命令の字・ページ・メッセージに書かない） |
| 4. 使い手を起こす | 使い手を作る人（共有の環境なら DevOps Engineer メンバー） | 使い手に、authzdesk の URL と使い手の鍵を渡す。container の中で動くなら、`Host: 127.0.0.1` を付けて訊く（下の「container の中から訊く」） |
| 5. 付ける | 組の管理者 | 画面にサインインし、区分の閲覧・編集を、群の人に付ける（「[画面とサインイン](ui.md)」） |
| 6. 確かめる | DevOps Engineer メンバー | 使い手の鍵で、使い手の区分の判定が答えるかを見る（「動かす」の「確かめる」の 3 と同じ形で、鍵と区分を替える）。判定の API は読むだけなので、共有の authzdesk に当ててよい |

- 使い手ごとの受け入れの枠は無い（1 つの使い手が受け入れの上限を使い切ると、ほかの使い手も 503 になる。「権限の形と API」の「背圧」）。混みそうな使い手を足す時は、先に測る。
- 組・区分を消す命令は無い（「登録と付け外し」）。名は 1 で決め切ってから 3 を打つ。

## IdP の app client

- **authzdesk は使い手の app client を見ない。** 判定の API が受けるのは、使い手の鍵と、主体の字（`user:idp/<sub>`）だけ。人の token を確かめて、その `sub` から主体の字を作るのは使い手の仕事。authzdesk が token を確かめるのは自分の画面のサインインだけで、そこでは `client_id` が authzdesk の client の token しか受けない（使い手の client の token で authzdesk の画面には入れない）。
- 使い手が人の token を受けるなら、使い手ごとに app client を作る（前例: capture-ledger は、画面・CLI・機械の呼び手ごとに client を分けている。authzdesk も自分の client を 1 つ持つ）。
- **client は、authzdesk が群を引くプールと同じプールに作る。** 主体の字は発行元を持たず（`user:idp/<sub>`）、authzdesk が群の人を引くのは `AUTHZDESK_IDP_USER_POOL_ID` の 1 つのプールだけ。別のプールの利用者は、どの群にも居ない人として扱われ、画面で付けられない。
- 手元の IdP は、Amazon Cognito を真似る代役の Floci の共有の container `idp.box`（host からは `http://127.0.0.1:8814`、同じ default の network の container からは `http://idp.box:4566`）で、authzdesk の物ではない。プールは 1 つ（名 `shared-dev`）で、手元で人を名乗らせる製品が全て同じプールを使う。IdP を立てる・プールと人の利用者と群を作るのは IdP の持ち主で、形と手順は capture-ledger の本の「共有の IdP」の頁に在る。
- authzdesk 自身の client（名 `authzdesk-ui`）は、IdP の持ち主が Cognito の API（`CreateUserPoolClient`）で作った（public・client secret 無し・認可 code の流れ・scope `openid`・戻り先は `http://127.0.0.1:8805/auth/callback`）。authzdesk は client を作る道具を持たない。
- **ほかの使い手の client は、使い手が自分の道具で作る（名は `<使い手>-<役>`。capture-ledger は `idp:bootstrap` で作る）。道具を持たない使い手は、IdP の持ち主に頼む。** 作った形（client の名・流れ・戻り先）は使い手の本に残す。プールが 1 つなので、client・群・利用者は消さない（使わなくなった client も残す）。
- 手元の代役の身元の確かめは、本物の Cognito ほど強くない（capture-ledger の本が書くとおり、Floci に届く process は、だれでも利用者を作り、その token を取れる）。手元では、authzdesk の判定は「token を出した者が本人か」までは守らない。

## IdP を作り直した時

共有の IdP は、プールと利用者を volume（今は `idp-data-v1`）に持つ。container を止めて起こしても、消して同じ volume で作り直しても、プールの id・app client の id・群と利用者・利用者の `sub`・署名の鍵は替わらない（IdP の持ち主が 2027-01-01 に確かめた。capture-ledger の本の「共有の IdP」）。だから authzdesk の側では、設定も、付けた権限（`user:idp/<sub>`）も、そのままでよい。

- バージョンを上げる時は、IdP の持ち主が、上げた後もこれらが前と同じかを確かめる（capture-ledger の本の「共有の IdP」の「バージョンを上げる」）。替わっていたら、下の「プールを新しく作った時」の手順をする。
- 控えから戻した時は、プール・client・利用者・`sub` は控えの時のまま残り、控えの後に足した client・群・利用者だけが無くなる。無くなった物は、IdP の持ち主に作り直しを頼む（利用者は、前と同じ `sub` で作ってもらう。下の「プールを新しく作った時」）。

- 残らないのは、サインインの途中の状態（認可の code など）だけ。IdP を起こし直した時にサインインの途中だった人は、サインインをやり直す。
- IdP が止まっている間は、authzdesk の画面のサインインと、区分の画面の群の人の一覧と、人を付ける操作が通らない（「[画面とサインイン](ui.md)」の「人を選ぶ（IdP の群）」）。判定の API は IdP に行かないので、そのまま答える。IdP が戻れば、authzdesk を起こし直さずに通る。

### プールを新しく作った時

volume が失われ、控えからも戻せずに、IdP の持ち主がプールを新しく作った時（IdP の決まりではプールも volume も消さないので、ふだんは起きない）は、次が替わる:

- プールの id（issuer の終わりと `AUTHZDESK_IDP_USER_POOL_ID`）。出ていた token は全て通らなくなる。
- app client。authzdesk の物も、ほかの使い手の物も、作り直すまで無い。
- 全ての利用者の `sub`（同じ名で作り直されても、`sub` は替わる）。群と利用者も、作り直すまで無い。

前の `sub` が分かれば、IdP の持ち主は、利用者を前と同じ `sub` で作れる（今のバージョンの Floci では `AdminCreateUser` に `sub` を渡す。capture-ledger の本の「共有の IdP」）。全ての人を前の `sub` で作れたら、付けた権限はそのまま当たり、下の 5 と 6 は要らない。

authzdesk に付けた権限（組の管理者・区分の閲覧と編集）は古い `sub` を指したまま残り、新しい `sub` の人には何も付いていない。新しくサインインした人には、付け直すまで、使い手の書く操作と、authzdesk の画面の付け外しは通らない（作り直しの前に authzdesk の画面にサインインしていた session は、古い `sub` のまま 8 時間まで残る。session は volume の表に在り、起こし直しでも消えない）。戻す手順（1〜5 は DevOps Engineer メンバー。2 と 3 は IdP の持ち主に頼む。authzdesk.box を起こし直すので、止まる間を使い手に前もって知らせる）:

- 作り直しの前から起きている authzdesk では、区分の画面に付いた人が全て「群に居ない」（`sub` のまま）で出る（authzdesk はプールが在るかを起きた後に 1 度だけ見るので、プールが無い間も、新しいプールができた後も、4 で起こし直すまで同じ）。authzdesk を起こし直した後にプールが無ければ「IdP にプールが無い」の 503 になる。どちらでも、管理者は 6 まで画面で人を外さない。プールが無いままなら、IdP の持ち主がプールを作り直すのを待ってから、下の 1 に進む。

1. 新しいプールの id を引く（Floci の `ListUserPools` で、プールの名 `shared-dev` から引く。IdP の持ち主から受けてもよい）。
2. authzdesk の client（`authzdesk-ui`）を、前と同じ形で作り直す（上の「IdP の app client」）。ほかの使い手の client も、それぞれの道具か IdP の持ち主が、それぞれの形で作り直す。
3. 組の群と、群に入れる利用者を作り直す。群の名は、組の登録（`tenant add --groups`）と字で同じにする（組の群を替える命令は無い）。
4. authzdesk.box を新しい値で起こし直す: 止めて消し、「動かす」の「起こす」の 5 を、新しい `AUTHZDESK_OIDC_ISSUER`・`AUTHZDESK_OIDC_BACKCHANNEL`・`AUTHZDESK_OIDC_CLIENT_ID`・`AUTHZDESK_IDP_USER_POOL_ID` で打つ（volume `authzdesk-data` はそのまま付ける。登録と付け外しの記録は残る）。使い手の設定（issuer・client の id）も替えて起こし直す。
5. 組の管理者を付け直す: 新しい `sub` を Floci の `AdminGetUser`（利用者の名から）で引き、`manager add <使い手>/<組> user:idp/<新しい sub> --by <名>` で付けてから、`manager remove <使い手>/<組> user:idp/<古い sub> --by <名>` で古い方を外す。
6. 組の管理者が、画面でサインアウトしてからサインインし直し（作り直しの前の session は古い `sub` のままで、5 の後は管理者でないので、区分が一覧に出ない）、区分の閲覧と編集を付け直す。古い `sub` は、区分の画面で「群に居ない」の印で `sub` のまま出るので、外してから、新しい人を付ける。
7. 「動かす」の「確かめる」の 3（新しい管理者の `sub` で）・5・6 をする。

- 古い `sub` が誰だったかは、authzdesk からは引けない（画面は「群に居ない」人の名を出せない。記録の `by` は、命令なら `cli:<名>`、画面ならした人の `user:idp/<sub>`）。作り直しを前もって知れた時は、区分の画面で、付いている人の名と `sub` の対を控えておくと、6 で付け直す相手を決めやすい。
- 使い手が自分の記録に主体を残すなら、`sub` と並べて利用者の名と発行元も残すと、作り直しの後も誰だったかを引ける。

## container の中から訊く

authzdesk.box は兄弟と同じ default の network に居て、同じ network の container からは `http://authzdesk.box:8080` で届く。ただし入口の守りは `Host` が `127.0.0.1`・`localhost`（port は問わない）の要求だけを通すので（「[概要](index.md)」の「守り」）、**container の中から訊く時は `Host: 127.0.0.1` を付ける**。付けないと、`Host` は `authzdesk.box:8080` になり、403（`errors.host`）で断られる。

- host の上の process は、今までどおり `http://127.0.0.1:8805` に訊く（`Host` は `127.0.0.1:8805` になるので、そのまま通る）。
- container の中の `127.0.0.1` は container 自身なので、container の中から `127.0.0.1:8805` には届かない。
- `Origin` は付けない（書く要求に authzdesk 自身でない `Origin` が付くと 403。判定の API の `POST` も当たる）。
- 同じ形は castlist にもある（同じ network の container は `Host: 127.0.0.1` を付けて castlist に訊く）。
- 2027-01-01 に、使い捨ての container（busybox）から `GET http://authzdesk.box:8080/healthz` を打って確かめた: `Host: 127.0.0.1` を付けると 200、付けないと 403。

判定を訊く例（鍵は命令の字に書かず、header の file で渡す。「動かす」の「確かめる」の 3 と同じ形）:

```sh
curl -s -X POST -H 'Host: 127.0.0.1' -H @<鍵の header の file> -H 'Content-Type: application/json' \
  --data '{"subject":"user:idp/<sub>","relation":"can_edit","area":"<使い手>/<組>/<区分>"}' \
  http://authzdesk.box:8080/api/check
```
