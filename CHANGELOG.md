# 変えたこと

版ごとに、API と画面と、呼ぶ先（OpenFGA）の要る版と、動かし方（設定）が変わったかを書く。release の tag は、その版の節（`## <版>`）が無いと通らない（`ci/check-release-version.sh`）。

## 0.1.0

まだ出していない。段ごとに足す。今入っている物:

- **サーバーの骨**: binary `authzdesk-server`。設定は環境変数 `AUTHZDESK_LISTEN`（待ち受ける所。既定は `0.0.0.0:8080`）。`GET /healthz`（生きているかと版と今の時刻の JSON）と、画面がまだ無いことを書いた入口（`GET /`）。止める合図（SIGTERM・SIGINT）で、走っている物を終えてから閉じる。
- **守り**: castlist・pagetray・callboard と同じ（`Host` が `127.0.0.1`・`localhost` だけ・時間切れ 5 秒・本文 2 MiB・`nosniff`・`no-referrer`・画面の応答に CSP）。書く要求の `Origin` は、authzdesk 自身の origin だけを通し、よその origin は 403（自分の画面から付け外しを書くため）。無い道は 404、道が受けない method は 405 で、どちらも断る答えと同じ JSON の形。
- **登録の命令の骨**: binary `authzdesk`。今は `--version` だけ。
- **共通の model**（`fga/model.fga`）: 使い手 › 組 › 区分 › 主体（`user`・`actor`・`app`・`tenant`・`area`・`actor_role`）。区分の `can_view`・`can_edit`・`can_manage`。
- **API の定義**（`model/`。Smithy）: `GetHealth`・`Check`（`POST /api/check`）・`CheckBatch`（`POST /api/check-batch`・50 件まで）と、定義から作った server の骨（`crates/authzdesk-sdk/`）。server に判定の道を付けるのは、まだ。
- 判定・付け外し・記録・画面は、まだ無い。
