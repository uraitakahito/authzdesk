# authzdesk の image。build の段で静的な binary 2 つ（server と登録の命令）を作り、動かす段は空の image に、
# binary 2 つ・空の /data（DB の置き場）・/licenses（配る時に残す許しの文）だけを置く。
# server は crates/server（package authzdesk-server・binary authzdesk-server）。image の中の path は /authzdesk-server。
# 登録の命令は crates/cli（package authzdesk-cli・binary authzdesk）。image の中の path は /authzdesk（container の中で打つ）。
# build の段の Rust のバージョンは rust-toolchain.toml と合わせる（合わないと、build の中で別のバージョンを取りに行く）。
# image は、Docker の公式の image の写し（Amazon の ECR Public）から取る。Docker Hub は、CI の runner の共用の login が断られると、
# code と関わりなく build が落ちる（AI-92）。digest は Docker Hub の物と同じ。上げ方は docs/src/development.md の「道具」。
# CI と release は、ECR Public が断ったら同じ digest を mirror.gcr.io から取る（ci/pull-image.sh --build-args。t-8z27）。
FROM public.ecr.aws/docker/library/rust:1.100.0-alpine@sha256:8d0e82abfdf9a38071e07cabc5afba4ddbe077631a80e4e742a760c38beadc33 AS build
RUN apk add --no-cache musl-dev curl
# cargo-about（第三者の許しの文の一覧を作る道具）の release の binary。digest を確かめてから置く。
# バージョンを上げる時は、バージョンと 2 つの digest（release の *.sha256 の字）を一緒に替える。
RUN set -eu; arch="$(uname -m)"; \
    case "$arch" in \
      aarch64) sum=eb4d9ff6ebd2518152a8308729431a04b3836e71d2bd5ead7aea69f91a71162e ;; \
      x86_64) sum=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4 ;; \
      *) echo "cargo-about の digest が無い arch: $arch" >&2; exit 1 ;; \
    esac; \
    name="cargo-about-0.9.3-$arch-unknown-linux-musl"; \
    curl -fsSLo /tmp/cargo-about.tar.gz "https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/$name.tar.gz"; \
    echo "$sum  /tmp/cargo-about.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/cargo-about.tar.gz -C /usr/local/bin --strip-components=1 "$name/cargo-about"; \
    rm /tmp/cargo-about.tar.gz
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p authzdesk-server -p authzdesk-cli
# DB の置き場（動かす時に volume を付ける。castlist と同じ）と、許しの文: 第三者の crate の一覧（cargo-about。
# about.toml・about.hbs。binary ごとに 1 つ。minicbor の BlueOak-1.0.0 の文も入る）・Rust の std とその依存（toolchain が持つ
# COPYRIGHT-library.html）・static に入る musl libc（licenses/musl-COPYRIGHT）・LICENSE も authors も持たない
# crate の著作権の行（licenses/third-party-holders.txt）・authzdesk 自身の LICENSE。
# --frozen（offline）にするため、先に cargo fetch で全ての target の crate を取る。
RUN cargo fetch --locked && mkdir /data /licenses \
 && cargo about generate --frozen --fail -m crates/server/Cargo.toml \
      -o /licenses/authzdesk-server.third-party.txt about.hbs \
 && cargo about generate --frozen --fail -m crates/cli/Cargo.toml \
      -o /licenses/authzdesk.third-party.txt about.hbs \
 && cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" /licenses/rust-std-COPYRIGHT.html \
 && cp licenses/musl-COPYRIGHT licenses/third-party-holders.txt /licenses/ \
 && cp LICENSE /licenses/authzdesk-LICENSE

FROM scratch
COPY --from=build /src/target/release/authzdesk-server /authzdesk-server
COPY --from=build /src/target/release/authzdesk /authzdesk
COPY --from=build /data /data
COPY --from=build /licenses /licenses
# OpenFGA の口・store と model の id・鍵と、サインインの設定は、動かす時に渡す（docs/src/run.md）。秘密は image に入れない。
ENV AUTHZDESK_LISTEN=0.0.0.0:8080 AUTHZDESK_DB=/data/authzdesk.db
VOLUME ["/data"]
EXPOSE 8080
ENTRYPOINT ["/authzdesk-server"]
