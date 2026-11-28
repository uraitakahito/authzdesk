# authzdesk の image。build の段で静的な binary 2 つ（server と登録の命令）を作り、動かす段は空の image に、
# binary 2 つ・空の /data（DB の置き場）・/licenses（配る時に残す許しの文）だけを置く。
# server は crates/server（package authzdesk-server・binary authzdesk-server）。image の中の path は /authzdesk-server。
# 登録の命令は crates/cli（package authzdesk-cli・binary authzdesk）。image の中の path は /authzdesk（container の中で打つ）。
# build の段の Rust の版は rust-toolchain.toml と合わせる（合わないと、build の中で別の版を取りに行く）。
FROM docker.io/library/rust:1.100.0-alpine@sha256:8d0e82abfdf9a38071e07cabc5afba4ddbe077631a80e4e742a760c38beadc33 AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p authzdesk-server -p authzdesk-cli
# DB の置き場（動かす時に volume を付ける。castlist と同じ）と、許しの文。
# minicbor（BlueOak-1.0.0。deny.toml）は「許しの文を残す」ことを求めるので、build が使った版の LICENSE.md を
# cargo の registry から写す（1 つに決まらなければ止める）。authzdesk 自身の LICENSE も一緒に置く。
RUN set -eu; \
    found=$(find "${CARGO_HOME:?}/registry/src" -path '*/minicbor-[0-9]*/LICENSE.md'); \
    count=$(printf '%s\n' "$found" | grep -c .) || true; \
    if [ "$count" -ne 1 ]; then echo "minicbor の LICENSE.md が 1 つに決まらない（${count} 個）: $found" >&2; exit 1; fi; \
    mkdir /data /licenses; \
    cp "$found" /licenses/minicbor-LICENSE.md; \
    cp LICENSE /licenses/authzdesk-LICENSE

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
