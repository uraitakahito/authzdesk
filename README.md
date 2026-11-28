# authzdesk

道具（Web Capture など）が権限（見る・編集）の判定を訊き、人が画面で付け外しする、汎用の権限管理サービス。Rust で作り、OpenFGA を抱える。

まだ release は無い。今あるのは、サーバーの骨だけ（入口の守りと `/healthz`。判定・付け外し・画面は、まだ無い）。変えたことは [CHANGELOG.md](CHANGELOG.md)。

- 本: https://uraitakahito.github.io/authzdesk/ （release の後に出る。原文は [docs/src/](docs/src/)。概要 [docs/src/index.md](docs/src/index.md)・開発 [docs/src/development.md](docs/src/development.md)）
- license: MIT（[LICENSE](LICENSE)）
