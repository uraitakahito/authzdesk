# 権限の形と API

## 共通の model

authzdesk は、どの使い手（Web Capture・pagetray など）も、1 つの共通の形で足す。原文は repo の `fga/model.fga`（OpenFGA の権限の型の定義）。

| 型 | 中身 | 例 |
|---|---|---|
| `user` | IdP の利用者 | `user:idp/<sub>` |
| `actor` | castlist のアクター（柵の使い手の区分だけ） | `actor:<UUID>` |
| `app` | 使い手。登録の命令だけが作る | `app:webcapture` |
| `tenant` | 組。`app`（どの使い手の組か）と `manager`（組の権限を付け外しする者）を持つ | `tenant:webcapture/acme` |
| `area` | 区分。`tenant`・`viewer`・`editor` を持つ | `area:webcapture/acme/robots-exemptions` |
| `actor_role` | roster の役割。`member` は保存せず、authzdesk が castlist から引いて問いごとに渡す | `actor_role:tpm` |

判定の API が訊くのは、区分の 3 つの関係だけ:

| 関係 | 許す者 |
|---|---|
| `can_view` | 区分の `viewer`・`editor`、組の `manager` |
| `can_edit` | 区分の `editor`、組の `manager` |
| `can_manage` | 組の `manager` |

型の定義では書き分けられない決まりは、authzdesk の書く口で守る（段 3 で足す）:

- 組と区分の結び付き（`tenant` の `app`・`area` の `tenant`）は、登録の命令だけが書く。
- 付け外しの API が書いてよいのは、区分の `viewer`・`editor` だけ（`manager` は登録の命令）。
- `actor_role#member` を経る関係は、登録で「柵の使い手」と宣言した使い手の組と区分にだけ付けられる。人の使い手の組の `manager` にも区分にも付けられない（組の `manager` に付くと、組の区分をみな管理できる）。castlist のアクターの役割は、誰でも名乗れるラベルなので、守りの境でなく柵として使う。

model の試験は `fga/model.fga.yaml`（OpenFGA の server は要らない）。閲覧だけでは編集できない・組の管理者は区分を見る・編集する・管理できる・組 X の管理者は組 Y に何もできない・役割を付けていない区分では役割の member でも何もできない、などを見る。

## API の定義

API は Smithy で定義する（repo の `model/`）。castlist と同じく、定義から smithy-rs が server の骨（`crates/authzdesk-sdk/`）を作り、repo に入れる（手で直さない。作り直すのは `ci/gen.sh`）。

| 操作 | 道 | 中身 |
|---|---|---|
| `GetHealth` | `GET /healthz` | 生きているか・版・今の時刻。資格は要らない |
| `Check` | `POST /api/check` | 主体（`subject`）が区分（`area`）に関係（`relation`）を持つか（`allowed`） |
| `CheckBatch` | `POST /api/check-batch` | 問いを 50 件まで 1 度に。答えは問いと同じ順で、項目ごとに `allowed` か `error` |

- 資格は `Authorization: Bearer <使い手の鍵>`。無い・違う時は 401。資格の使い手のでない区分を訊くと 403（一括では、その項目の `error`）。よその使い手の区分かは、区分の名の頭（`<使い手>/`）で決める（登録の命令が、組の名の頭をその使い手にそろえる）。
- 判定のたびに OpenFGA に強い一貫で訊き、答えを覚えない。OpenFGA が答えない・混んでいる時は 503 で、`code` で分ける（`errors.unavailable`・`errors.overloaded`）。許さない（`allowed: false`）とは違い、判定できなかったことを言う。
- 一括は、受けるかを一括ごとに決める: 混んでいれば全体を 503 `errors.overloaded`。受けた後に OpenFGA が答えない項目は、その項目の `error`。
- 誤りの本文は `message`・`code`（字の鍵）・`values` の形。400（定義に合わない本文）だけは smithy の形（`message`・`fieldList`）で、`code` を持たない（castlist と同じ）。
- 主体の形は `user:idp/<sub>` か `actor:<UUID>`、区分の名は `<使い手>/<組>/<区分>`（251 字まで。OpenFGA の object の上限 256 字から `area:` を引いた長さ。組の名は `.` で始めない）。関係は `can_view`・`can_edit`・`can_manage` だけ（`viewer` などの元の関係は訊けない）。

### 判定の決まり

- **資格**: authzdesk は鍵の SHA-256 の hash だけを持ち（SQLite の `AUTHZDESK_DB`）、問いのたびに引く（覚えない）。やめた鍵は、次の要求から 401。`Authorization` の scheme（`Bearer`）は大文字と小文字を問わない。資格の表を読めない時は 503 `errors.storeUnavailable`。鍵を出す命令（`authzdesk key issue`）は段 3 で足す。
- **道**: 判定の 2 つの道は `POST` だけを受ける。ほかの method は、守りの層と同じ形の 405 `errors.method`。
- **一貫**: 毎回 `HIGHER_CONSISTENCY` で訊く。一括は OpenFGA の `BatchCheck` を 1 回呼び、答えを問いの番号（`correlation_id`）で並べ直す。OpenFGA の check の cache は既定（無効）のままでよい（`HIGHER_CONSISTENCY` は cache を通らない）。
- **背圧**: 受け入れの件数（一括は件数で数える）が上限（既定 256）を越えれば、待たずに 503 `errors.overloaded`。OpenFGA に同時に訊く件数も上限（既定 100。一括の 50 件より大きくする）で絞り、空くまで待つ。使い手ごとの枠は無い（1 つの使い手が上限を使い切ると、ほかの使い手も 503 になる。2 つ目の使い手を足す時に見直す）。枠は来た順に渡すので、一括の 50 件が枠を待つ間は、後から来た 1 件も待つ（段 6 の測りで見る）。受け入れの上限は 50 以上にする（一括の 50 件より小さいと、一括がいつも混んでいる扱いになる）。
- **一括の道**: 一括は、自分の区分の問いが 1 件だけでも OpenFGA の一括の道（`BatchCheck`）で訊く。OpenFGA が項目の誤りを返したら、その項目の `error`。OpenFGA に届かない時は、一括の全体を 503。
- **締め切り**: 受けてから 1.5 秒（既定。4 秒まで）。資格を引く待ちも含める。資格を引く待ちか枠の待ちで尽きれば 503 `errors.overloaded`、OpenFGA の答えの待ちで尽きれば 503 `errors.unavailable`。使い手の時間切れ（Web Capture の capture-ledger は 2 秒）より短くしてあるので、使い手は自分の時間切れでなく、503 の印で「判定できない」を知る。
- **アクターの主体**（`actor:<UUID>`）: castlist から役割を引いて問いに渡すのは、柵の使い手を足す時（まだ支えていない）。今はみな `allowed: false` になる（「許さない」と「まだ支えていない」が同じ答えになる）。訊かれたら、記録（stdout）に、要求ごとに使い手とアクターの問いの数を 1 行残す。
- **起きる時**: OpenFGA の model を読めるかを見る。つなぐのは 5 秒、読むのは 10 秒まで待ち、読めなければ訳を出して止まる（口が開いたまま答えない相手でも、止まり続けない）。
