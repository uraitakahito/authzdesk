# authzdesk

道具（使い手。Web Capture など）が、権限（見る・編集）の判定を訊き、人が画面で付け外しする、汎用の権限管理のサービス。

- 判定は OpenFGA に訊く。authzdesk は OpenFGA を抱え、使い手 › 組 › 区分 の共通の model を持つ。判定のたびに OpenFGA に強い一貫で訊き、答えを覚えない（外した権限は、次の要求から効く）。
- 付け外しは、authzdesk の画面から人がする。誰が誰に何をいつ付けたかを記録に残す。
- Rust で作り、castlist・pagetray・heptascope と同じ作り（axum・API の定義・container の image）にする。

今のバージョンは v0.1.1（image は `ghcr.io/uraitakahito/authzdesk:v0.1.1`。digest は GitHub の release に在る。0.1.0 に、配る時に添える許しの文の一覧を足したバージョン。初めのバージョンは v0.1.0）。在る物: 入口の守り・生きているかを答える道（`GET /healthz`）・判定の API（「権限の形と API」）・登録の命令と付け外しの記録（「登録と付け外し」）・人の画面とサインイン（「画面とサインイン」）。動かし方は「[動かす](run.md)」、変えたことは repo の `CHANGELOG.md`。

## 守り

castlist・pagetray・callboard と同じ守りを、authzdesk の入口に持つ。

- `Host` が `127.0.0.1`・`localhost`（port は問わない）でない要求は 403（外の site が名前を付け替えて届ける要求を断る物）。
- `GET`・`HEAD` のほかの要求に `Origin` が付いていれば、それが authzdesk 自身の origin（`http://` と要求の `Host` の値）の時だけ通し、ほかは 403（browser で開いたよその site のページからの書き込みを断る物）。authzdesk は自分の画面から付け外しを書くので、castlist と違い、自分の origin は通す。`Origin` を付けない要求（使い手の process・`curl`）は通す。
- 画面（HTML）の応答には Content-Security-Policy を付け、authzdesk 自身が配る script と style だけを許す（inline の script と style・JavaScript の `eval` も断る。form を送れるのは authzdesk 自身へだけ）。
- `form-action 'self'` は、form を送った後の redirect の先にも当たる。だから、よその origin（IdP）へ送る所は form にしない: サインインは `<a href="/auth/login">` の link にする。サインアウトの `POST` の後は、自分の `/` へ 303 で戻す。
- どの答えにも、型の推し量りを止める header（`X-Content-Type-Options: nosniff`）と、referrer の決まり（`Referrer-Policy`）を付ける。JSON などは `no-referrer`、画面（HTML）だけは `same-origin`（`no-referrer` の頁から送る form には、ブラウザが同じ origin へでも `Origin: null` を付けるので、書く道の `Origin` の照らしがみな断ってしまう。`same-origin` なら、よその site へは referrer を送らない）。`Origin: null` は受けない。
- 画面から書く道（`POST /grant`・`POST /revoke`・`POST /auth/logout`。session の cookie で認める道）は、さらに絞る: `Origin` を必須にして authzdesk 自身の origin だけを通し、`Sec-Fetch-Site` が在れば `same-origin` だけを通し、form の隠れた欄の CSRF の token を session の行の token と字で照らす（cookie に写した値とは照らさない。同じ host の別の口から置き替えられるため）。どれかが違えば 403。`GET` では状態を変えない（サインアウトも `POST`）。
- session の cookie `authzdesk_session` は `HttpOnly`・`SameSite=Lax`（IdP からの戻りで付く要がある）・`Path=/`。`Secure` は付けない（host の中の http だけで答える）。cookie には乱数の id だけを置き、server は id の hash と、sub・名・CSRF の token・期限（8 時間）を表 `sessions` に持つ。
- **残る危うさ**: cookie は port で分かれない。だから、ブラウザが開く同じ host の兄弟の server（pagetray・castlist など、`127.0.0.1` の別の口）にも、authzdesk の session の cookie が届く。兄弟が要求の header を記録に書くと、session がそこに残る。今の作り（`127.0.0.1` の http だけ）では避けきれないので、session の期限を 8 時間に保ち、サインアウトで行を消す。兄弟の記録が `Cookie` の header を出さないことを、container で動かす段で一度見る。同じ理由で、兄弟の頁は同じ名の cookie を置けるが、サインインの state と PKCE の verifier は server の行に持ち、cookie には行の id しか置かないので、cookie を置き替えても state は作れない。同じ名の cookie が 2 つ以上来た時は、どれも使わない（Path を長くして先に送らせる形を塞ぐ。サインインし直しになる）。
- 1 つの問い合わせは 5 秒まで（過ぎれば 503）、本文は 2 MiB まで（超えれば 413）。
- 断る答えと、無い道（404）・道が受けない method（405）の答えは、castlist・pagetray・callboard と同じ形の JSON（header `X-Amzn-Errortype` に型の名、本文に `message`・`code`・`values`）。`Host`・`Origin` で断った要求は、記録（stdout）に 1 行残す。
