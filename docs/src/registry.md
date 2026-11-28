# 登録と付け外し

## 登録の命令

登録は、binary `authzdesk`（登録の命令）でする。server と同じ環境変数（`AUTHZDESK_DB`・`AUTHZDESK_OPENFGA_*`）で、置き場（SQLite）と OpenFGA に当たる。container で動かす時は、authzdesk の container の中で打つ（起こし方と打ち方は段 5 の「動かす」）。

| 命令 | する事 |
|---|---|
| `authzdesk app add <使い手> --subjects people\|actors` | 使い手を足す。`people` は人だけ（Web Capture など）、`actors` は castlist のアクターの役割も付けられる（roster の兄弟の柵） |
| `authzdesk tenant add <使い手>/<組> --groups idp:<群>[,…]` | 組を足す（OpenFGA に `tenant#app`）。群は、画面で人を選ぶ所（「画面とサインイン」） |
| `authzdesk area add <使い手>/<組>/<区分>` | 区分を足す（OpenFGA に `area#tenant`） |
| `authzdesk manager add\|remove <使い手>/<組> <主体> --by <名>` | 組の管理者を付ける・外す（OpenFGA の `tenant#manager`）。`--by` は、記録に `cli:<名>` で残す（命令は container の中で動き、OS の利用者は誰がしたかを言わない） |
| `authzdesk key issue <使い手>` | 使い手の資格の鍵を出す。字は 1 度だけ出る（置き場には hash だけ） |
| `authzdesk key list <使い手>` | 鍵の番号・作った時刻・やめたか（鍵の字は出ない） |
| `authzdesk key revoke <番号>` | 鍵をやめる（次の要求から 401） |

- 終わり方: 0 = 足した・もう在った（流し直してよい）／ 2 = 使い方・名や値の形の誤り・前の登録と食い違う／ 1 = 前に要る登録が無い・同じ tuple の付け外しが途中・DB か OpenFGA に届かない。
- 登録の順は app → tenant → area → manager → key。組の名の頭は、その使い手にそろえる（区分の名の頭で使い手を決めるため）。
- 名の形は、判定の API の定義と同じ（使い手と区分の節は英小文字・数字・-、組の節は英数字・.・_・- で、`.` と `_` で始めない。区分の名は 251 字まで）。
- `tenant add`・`area add` は、OpenFGA に先に書き、それから表に足す。表に在っても OpenFGA を書くので、途中で落ちた後は、同じ命令を流し直せば両方に在るようになる。
- 人だけの使い手の組の管理者に、アクターの役割（`actor_role:<役割>#member`）は付けられない（組の区分をみな管理できてしまう）。
- **鍵の取り替え**: `key issue` で新しい鍵を出す → 使い手を新しい鍵に替える → `key list` で古い鍵の番号を見て `key revoke`（2 本を並べて持つ間がある）。
- **組・区分を消す命令は無い**（v0.1.0）。間違えて足した時は、手で直す（OpenFGA の tuple と表の行の両方）。

## 付け外しと記録

区分の閲覧（`viewer`）・編集（`editor`）を付け外すのは、組の管理者（画面から。「画面とサインイン」）。決まりは、この順に見る:

1. する人が、書く相手の区分に `can_manage` を持つ（OpenFGA に強い一貫で訊く）。無ければ断る（区分が在るかも漏らさない）。
2. 付け外せる関係は `viewer`・`editor` だけ（`manager`・`tenant`・`app` は登録の命令だけ）。
3. 主体の種類が、使い手の登録に合う（人だけの使い手には `user:idp/<sub>` だけ）。
4. 区分が登録してある（無ければ、表と OpenFGA が食い違った印）。

付け外しのたびに、記録（表 `grant_log`）に 1 行を置く: 誰が（`by`）・何を（`op` と tuple）・いつ（`at`）・どうなったか（`state`）。

| state | 意味 |
|---|---|
| `pending`（未） | OpenFGA に書く前に置いた。書けたら決まる |
| `done`（済み） | 付けた・外した |
| `unchanged`（変化無し） | もう付いていた・もう無かった |
| `abandoned`（やめた） | 照らし直しで、書けていなかったと分かった |

- OpenFGA の読み書きは、1 回 10 秒まで待つ（越えれば 503 で返り、行は「未」のまま照らし直しが決める）。
- 記録の行は消さない。同じ tuple の付け外しは 1 本ずつ（「未」の行が在る間に、server か命令が同じ tuple を付け外すと断る）。
- **照らし直し**: server は、起きた時と `AUTHZDESK_RECONCILE_SECS`（既定 60 秒）ごとに、置いてから 30 秒たった「未」の行を、OpenFGA の tuple の在る無しで決める（書けていれば済み、書けていなければやめた）。書いている途中の行は決めない（30 秒は、読み書きの時間切れ 10 秒より十分長い）。もし照らしが先に決めた後に書き終えたら（書き込みが誤って終わった時も）、書いた側が読み直して、OpenFGA と合う方に直す（訳を `note` に残す）。読めない行（OpenFGA が問いの誤りを返す）が在っても、その行を「未」のまま残して後ろの行を決める（OpenFGA に届かない時は、その回を止めて次の回にする）。
- 付け外しの HTTP の道と画面は「画面とサインイン」（`POST /grant`・`POST /revoke`。人のサインインの後ろ）。
