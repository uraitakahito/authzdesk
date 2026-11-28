#!/usr/bin/env bash
# OpenFGA の天井の測り（段 1c）。authzdesk を通さず、OpenFGA の check だけが 1 秒に何件・どの速さで答えるかを見る。
# 手順と読み方は docs/src/bench.md。
#
# 使い捨ての container（名は authzdesk-bench-*・network authzdesk-bench）で Postgres 17 と OpenFGA v1.10.2 を起こし、
# 組 100・区分 1,000・関係の組 9,300 を書き、同じ network の Linux の container から oha で check を直に投げる
# （host の中継を通さない）。共有の環境（authzdesk.box など）には当てない。終わったら container と network を消す。
#
# 要る物: Apple の container（1.7 以上）・fga（OpenFGA の CLI）・python3・curl・gh（oha を取る）。
# 使い方: bench/ceiling.sh <結果を置く folder>（終えたら、回ごとの oha の JSON と summary.txt を folder に写す）
# 作業の folder は /private/tmp/authzdesk-bench に決めてある（oha の container に字で渡す。roster の guard は、変数で渡した
# -v の値を共有の環境に当たるとみなすので、変数で渡さない）。
# 環境変数: FGA_CPUS・FGA_MEM（OpenFGA の container の -c・-m。既定 4・1G）、PG_CPUS・PG_MEM（既定 4・1G）、
#           OHA_CPUS・OHA_MEM（既定 4・1G）、SECONDS_PER_RUN（既定 20）、HOST_PORT（seed に使う口。既定 18851）
# macOS の bash（3.2）でも動く書き方にする。
set -euo pipefail

OPENFGA_IMAGE=openfga/openfga:v1.10.2
POSTGRES_IMAGE=postgres:17-alpine
OHA_VERSION=v1.16.0
# release の digest（https://github.com/hatoo/oha/releases/tag/v1.16.0 の oha-linux-arm64）。
OHA_SHA256=99a790eb8c3e0feaca974bd6b32f0f8d4426a0c5b289f39e833e5b2c7529cd39

out=${1:?使い方: bench/ceiling.sh <結果を置く folder>}
FGA_CPUS=${FGA_CPUS:-4}; FGA_MEM=${FGA_MEM:-1G}
PG_CPUS=${PG_CPUS:-4}; PG_MEM=${PG_MEM:-1G}
OHA_CPUS=${OHA_CPUS:-4}; OHA_MEM=${OHA_MEM:-1G}
SECONDS_PER_RUN=${SECONDS_PER_RUN:-20}
HOST_PORT=${HOST_PORT:-18851}
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=/private/tmp/authzdesk-bench
mkdir -p "$work/tools"

ng() { echo "NG: $*" >&2; exit 1; }
ip_of() { container ls | awk -v n="$1" '$1==n{print $6}' | cut -d/ -f1; }

cleanup() {
  container stop authzdesk-bench-fga >/dev/null 2>&1 || true
  container rm authzdesk-bench-fga >/dev/null 2>&1 || true
  container stop authzdesk-bench-pg >/dev/null 2>&1 || true
  container rm authzdesk-bench-pg >/dev/null 2>&1 || true
  container network rm authzdesk-bench >/dev/null 2>&1 || true
}
trap 'cleanup; cp "$work"/*.json "$work"/summary.txt "$out"/ 2>/dev/null || true' EXIT

# 1. oha（版と digest を確かめる）。
oha="$work/tools/oha-linux-arm64"
if [ ! -x "$oha" ] || [ "$(shasum -a 256 "$oha" | cut -d' ' -f1)" != "$OHA_SHA256" ]; then
  gh release download "$OHA_VERSION" --repo hatoo/oha -p oha-linux-arm64 -D "$work/tools" --clobber
  [ "$(shasum -a 256 "$oha" | cut -d' ' -f1)" = "$OHA_SHA256" ] || ng "oha の digest が違う"
  chmod +x "$oha"
fi

# 2. 使い捨ての network・Postgres・OpenFGA。名は字で書く（roster の guard は、変数で渡した名を共有の環境に当たるとみなす）。
# 同じ network でも名で引けないので、IP で指す。
container network create authzdesk-bench >/dev/null
container run -d --name authzdesk-bench-pg --network authzdesk-bench -c "$PG_CPUS" -m "$PG_MEM" \
  -e POSTGRES_HOST_AUTH_METHOD=trust -e POSTGRES_DB=openfga "$POSTGRES_IMAGE" >/dev/null
pg=$(ip_of authzdesk-bench-pg)
uri="postgres://postgres@$pg:5432/openfga?sslmode=disable"
for _ in $(seq 30); do
  container run --rm --name authzdesk-bench-migrate --network authzdesk-bench "$OPENFGA_IMAGE" \
    migrate --datastore-engine postgres --datastore-uri "$uri" >/dev/null 2>&1 && break
  sleep 1
done
# ① の形: 問いごとの log を止め（既定の info は check ごとに 1 行書く）、DB の接続を 100 にする。
container run -d --name authzdesk-bench-fga --network authzdesk-bench -c "$FGA_CPUS" -m "$FGA_MEM" \
  -p "127.0.0.1:$HOST_PORT:8080" "$OPENFGA_IMAGE" run --datastore-engine postgres --datastore-uri "$uri" \
  --playground-enabled=false --log-level warn --metrics-enabled=false \
  --datastore-max-open-conns 100 --datastore-max-idle-conns 100 >/dev/null
fga_ip=$(ip_of authzdesk-bench-fga)
for _ in $(seq 30); do curl -fs "http://127.0.0.1:$HOST_PORT/healthz" >/dev/null && break; sleep 1; done

# 3. data（組 100・区分 1,000・関係の組 9,300）と、check の本文 2 万行（鍵を散らす）。
export FGA_API_URL="http://127.0.0.1:$HOST_PORT"
rm -f "$work"/*.json "$work"/*.jsonl "$work"/*.err "$work"/summary.txt
fga store create --name bench --model "$root/fga/model.fga" >"$work/store.json"
store=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['store']['id'])" "$work/store.json")
model=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['model']['authorization_model_id'])" "$work/store.json")
(cd "$work" && python3 "$here/seed.py" "$store" "$model")
fga tuple write --store-id "$store" --file "$work/tuples.json" --max-tuples-per-write 100 --max-parallel-requests 8 >/dev/null

# 4. 測る。どの回も、200 でない答えがあれば「INVALID」と出す（本文の model の id の取り違えなどで 400 を数えないため）。
run() {
  local name=$1; shift
  # 前の回の oha の container（--rm）が消えるまで待つ（同じ名で起こすと断られる）。
  for _ in $(seq 30); do container ls -a | awk '$1=="authzdesk-bench-oha"' | grep -q . || break; sleep 1; done
  container run --rm --name authzdesk-bench-oha --network authzdesk-bench -c "$OHA_CPUS" -m "$OHA_MEM" \
    -v /private/tmp/authzdesk-bench:/bench --entrypoint /bench/tools/oha-linux-arm64 "$POSTGRES_IMAGE" \
    --no-tui -m POST -H 'content-type: application/json' -Z /bench/checks.jsonl --output-format json "$@" \
    "http://$fga_ip:8080/stores/$store/check" >"$work/$name.json" 2>"$work/$name.err" || true
  [ -s "$work/$name.json" ] || { tail -5 "$work/$name.err" >&2; ng "$name: oha が結果を出さなかった（上の誤り）"; }
  python3 - "$work/$name.json" "$name" <<'PY' | tee -a "$work/summary.txt"
import json, sys
d = json.load(open(sys.argv[1])); s = d["summary"]; p = d["latencyPercentiles"]
codes = d.get("statusCodeDistribution") or {}
bad = {k: v for k, v in codes.items() if k != "200"}
ms = lambda v: round(v * 1000, 2)
print(("INVALID（200 でない答えがある） " if bad else "") +
      f"{sys.argv[2]}: {round(s['requestsPerSec'])}/秒 p50 {ms(p['p50'])} ms p99 {ms(p['p99'])} ms 答え {codes}")
PY
}
{
  echo "OpenFGA -c $FGA_CPUS -m ${FGA_MEM}・Postgres -c $PG_CPUS -m ${PG_MEM}・oha -c $OHA_CPUS -m ${OHA_MEM}・1 回 ${SECONDS_PER_RUN} 秒"
  echo "始めた時の load average: $(uptime | sed 's/.*load averages*: //')"
} | tee "$work/summary.txt"
run warm -z 5s -c 50 >/dev/null
for c in 1 50 200; do run "c$c" -z "${SECONDS_PER_RUN}s" -c "$c"; done
for q in 1000 5000 10000; do run "q$q" -z "${SECONDS_PER_RUN}s" -c 200 -q "$q" --latency-correction; done
echo "終えた時の load average: $(uptime | sed 's/.*load averages*: //')" | tee -a "$work/summary.txt"
