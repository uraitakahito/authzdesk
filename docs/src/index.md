# authzdesk

道具（使い手。Web Capture など）が、権限（見る・編集）の判定を訊き、人が画面で付け外しする、汎用の権限管理のサービス。

- 判定は OpenFGA に訊く。authzdesk は OpenFGA を抱え、使い手 › 組 › 区分 の共通の model を持つ。判定のたびに OpenFGA に強い一貫で訊き、答えを覚えない（外した権限は、次の要求から効く）。
- 付け外しは、authzdesk の画面から人がする。誰が誰に何をいつ付けたかを記録に残す。
- Rust で作り、castlist・pagetray・usagescope と同じ作り（axum・API の定義・container の image）にする。

まだ release は無い。今あるのは、サーバーの骨だけ: 入口の守りと、生きているかを答える道（`GET /healthz`）と、画面がまだ無いことを書いた入口（`GET /`）と、登録の命令の骨（`authzdesk --version`）。判定・付け外し・記録・画面は、段ごとに足す（変えたことは repo の `CHANGELOG.md`）。

## 守り

castlist・pagetray・callboard と同じ守りを、authzdesk の入口に持つ。

- `Host` が `127.0.0.1`・`localhost`（port は問わない）でない要求は 403（外の site が名前を付け替えて届ける要求を断る物）。
- `GET`・`HEAD` のほかの要求に `Origin` が付いていれば、それが authzdesk 自身の origin（`http://` と要求の `Host` の値）の時だけ通し、ほかは 403（browser で開いたよその site のページからの書き込みを断る物）。authzdesk は自分の画面から付け外しを書くので、castlist と違い、自分の origin は通す。`Origin` を付けない要求（使い手の process・`curl`）は通す。
- 画面（HTML）の応答には Content-Security-Policy を付け、authzdesk 自身が配る script と style だけを許す（inline の script と style・JavaScript の `eval` も断る。form を送れるのは authzdesk 自身へだけ）。
- どの答えにも、型の推し量りを止める header（`X-Content-Type-Options: nosniff`）と、referrer を送らせない header（`Referrer-Policy: no-referrer`）を付ける。
- 1 つの問い合わせは 5 秒まで（過ぎれば 503）、本文は 2 MiB まで（超えれば 413）。
- 断る答えと、無い道（404）・道が受けない method（405）の答えは、castlist・pagetray・callboard と同じ形の JSON（header `X-Amzn-Errortype` に型の名、本文に `message`・`code`・`values`）。`Host`・`Origin` で断った要求は、記録（stdout）に 1 行残す。
