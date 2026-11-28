# 変えたこと

版ごとに、API と画面と、呼ぶ先（OpenFGA）の要る版と、動かし方（設定）が変わったかを書く。release の tag は、その版の節（`## <版>`）が無いと通らない（`ci/check-release-version.sh`）。

## 0.1.0

まだ出していない。段ごとに足す。今入っている物:

- **サーバーの骨**: binary `authzdesk-server`。設定は環境変数 `AUTHZDESK_LISTEN`（待ち受ける所。既定は `0.0.0.0:8080`）。`GET /healthz`（生きているかと版と今の時刻の JSON）と、画面がまだ無いことを書いた入口（`GET /`）。止める合図（SIGTERM・SIGINT）で、走っている物を終えてから閉じる。
- **守り**: castlist・pagetray・callboard と同じ（`Host` が `127.0.0.1`・`localhost` だけ・時間切れ 5 秒・本文 2 MiB・`nosniff`・`no-referrer`・画面の応答に CSP）。書く要求の `Origin` は、authzdesk 自身の origin だけを通し、よその origin は 403（自分の画面から付け外しを書くため）。無い道は 404、道が受けない method は 405 で、どちらも断る答えと同じ JSON の形。
- **登録の命令の骨**: binary `authzdesk`。今は `--version` だけ。
- **共通の model**（`fga/model.fga`）: 使い手 › 組 › 区分 › 主体（`user`・`actor`・`app`・`tenant`・`area`・`actor_role`）。区分の `can_view`・`can_edit`・`can_manage`。
- **API の定義**（`model/`。Smithy）: `GetHealth`・`Check`（`POST /api/check`）・`CheckBatch`（`POST /api/check-batch`・50 件まで）と、定義から作った server の骨（`crates/authzdesk-sdk/`）。server に判定の道を付けるのは、まだ。
- **判定の API**: `POST /api/check`・`POST /api/check-batch`（50 件まで）。資格は `Authorization: Bearer <使い手の鍵>`（authzdesk は hash だけを SQLite に持つ）。毎回 OpenFGA に `HIGHER_CONSISTENCY` で訊く（答えを覚えない）。よその使い手の区分は 403、混んでいる・OpenFGA が答えない時は 503（`errors.overloaded`・`errors.unavailable`。締め切りは受けてから 1.5 秒で、資格を引く待ちも含む）。設定は `AUTHZDESK_DB`・`AUTHZDESK_OPENFGA_URL`・`AUTHZDESK_OPENFGA_STORE_ID`・`AUTHZDESK_OPENFGA_MODEL_ID`・`AUTHZDESK_OPENFGA_TOKEN`・`AUTHZDESK_MAX_INFLIGHT`・`AUTHZDESK_OPENFGA_CONCURRENCY`・`AUTHZDESK_DEADLINE_MS`。起きる時に OpenFGA の model が在るかを見る（10 秒の内に読めなければ起きない）。
- **登録の命令**（binary `authzdesk`）: `app add`・`tenant add`・`area add`・`manager add|remove --by`・`key issue|list|revoke`。組と区分は OpenFGA を先に書き、流し直しで欠けが直る。
- **付け外しと記録**（server の lib。HTTP の道は段 4）: 決まり（`can_manage`・`viewer` と `editor` だけ・主体の種類・区分の登録）と、記録 `grant_log`（未を先に置き、済み・変化無し・やめた）と、照らし直し（`AUTHZDESK_RECONCILE_SECS`。既定 60 秒）。
- 付け外しの HTTP の道と画面は、まだ無い。
