# authzdesk

道具（Web Capture など）が権限（見る・編集）の判定を訊き、人が画面で付け外しする、汎用の権限管理サービス。Rust で作り、OpenFGA を抱える。

今のバージョンは v0.1.1（image は `ghcr.io/uraitakahito/authzdesk:v0.1.1`。digest は GitHub の release に在る。0.1.0 に、配る時に添える許しの文の一覧を足したバージョン。初めのバージョンは v0.1.0）。入口の守りと `/healthz`・判定の API・登録の命令と付け外しの記録・人の画面とサインイン（OIDC）が在る。動かし方は本の「動かす」。変えたことは [CHANGELOG.md](CHANGELOG.md)。

- 本: https://uraitakahito.github.io/authzdesk/ （release の後に出る。原文は [docs/src/](docs/src/)。概要 [docs/src/index.md](docs/src/index.md)・開発 [docs/src/development.md](docs/src/development.md)）
- license: MIT（[LICENSE](LICENSE)）
