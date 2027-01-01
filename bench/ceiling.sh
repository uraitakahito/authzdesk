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
# macOS の bash（3.2）でも動く書き方にする。変数の後ろに日本語の字を続ける時は ${名} と書く（3.2 は名を読み違える）。
set -euo pipefail

OPENFGA_IMAGE=openfga/openfga:v1.10.2
POSTGRES_IMAGE=postgres:17-alpine
OHA_VERSION=v1.16.0
# release の digest（https://github.com/hatoo/oha/releases/tag/v1.16.0 の oha-linux-arm64）。
OHA_SHA256=99a790eb8c3e0feaca974bd6b32f0f8d4426a0c5b289f39e833e5b2c7529cd39
TUPLES=9300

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

ng() { echo "NG: $*" >&2; exit 1; }
load() { uptime | sed 's/.*load averages*: //'; }
sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
# 動いている container の IP。まだ付いていなければ、付くまで待つ（30 秒で尽きたら止める）。
ip_of() {
  local ip=""
  for _ in $(seq 30); do
    ip=$(container ls | awk -v n="$1" '$1==n{print $6}' | cut -d/ -f1)
    [ -n "$ip" ] && { echo "$ip"; return; }
    sleep 1
  done
  ng "$1 の IP が 30 秒たっても付かない"
}

# 0. 前の回の残り・ほかの人が流している回が無いかを見る（在れば消さずに止める。trap はこの後に掛ける）。
if container ls -a | awk '$1 ~ /^authzdesk-bench-/' | grep -q . || container network ls | awk '$1=="authzdesk-bench"' | grep -q .; then
  ng "authzdesk-bench-* の container か network が在る（前の回の残りか、ほかの人が流している）。container ls -a と container network ls で見て、自分の残りなら名を書いて消してから流し直す"
fi
# 古い結果は、何より先に消す（途中で落ちても、前の回の結果を今の回の folder に写さない）。
mkdir -p "$work/tools"
rm -f "$work"/*.json "$work"/*.jsonl "$work"/*.err "$work"/summary.txt

cleanup() {
  container stop authzdesk-bench-oha >/dev/null 2>&1 || true
  container rm authzdesk-bench-oha >/dev/null 2>&1 || true
  container stop authzdesk-bench-migrate >/dev/null 2>&1 || true
  container rm authzdesk-bench-migrate >/dev/null 2>&1 || true
  container stop authzdesk-bench-fga >/dev/null 2>&1 || true
  container rm authzdesk-bench-fga >/dev/null 2>&1 || true
  container stop authzdesk-bench-pg >/dev/null 2>&1 || true
  container rm authzdesk-bench-pg >/dev/null 2>&1 || true
  container network rm authzdesk-bench >/dev/null 2>&1 || true
}
# 写すのは、回の結果（warm は除く）と summary.txt だけ。
copy_out() {
  for f in "$work"/c*.json "$work"/q*.json "$work"/summary.txt; do
    [ -f "$f" ] && cp "$f" "$out"/
  done
  return 0
}
trap 'cleanup; copy_out' EXIT

# 1. oha（バージョンと digest を確かめる。作業の folder はほかの人も書けるので、走らせる前にも毎回見る）。
oha="$work/tools/oha-linux-arm64"
if [ ! -x "$oha" ] || [ "$(sha "$oha")" != "$OHA_SHA256" ]; then
  gh release download "$OHA_VERSION" --repo hatoo/oha -p oha-linux-arm64 -D "$work/tools" --clobber
  [ "$(sha "$oha")" = "$OHA_SHA256" ] || ng "oha の digest が違う"
  chmod +x "$oha"
fi

# 2. 使い捨ての network・Postgres・OpenFGA。名は字で書く（roster の guard は、変数で渡した名を共有の環境に当たるとみなす）。
# 同じ network でも名で引けないので、IP で指す。
container network create authzdesk-bench >/dev/null
container run -d --name authzdesk-bench-pg --network authzdesk-bench -c "$PG_CPUS" -m "$PG_MEM" \
  -e POSTGRES_HOST_AUTH_METHOD=trust -e POSTGRES_DB=openfga "$POSTGRES_IMAGE" >/dev/null
pg=$(ip_of authzdesk-bench-pg)
uri="postgres://postgres@$pg:5432/openfga?sslmode=disable"
migrated=false
for _ in $(seq 30); do
  if container run --rm --name authzdesk-bench-migrate --network authzdesk-bench "$OPENFGA_IMAGE" \
    migrate --datastore-engine postgres --datastore-uri "$uri" >"$work/migrate.err" 2>&1; then
    migrated=true
    break
  fi
  sleep 1
done
$migrated || { tail -5 "$work/migrate.err" >&2; ng "OpenFGA の migrate が 30 回とも落ちた（上の誤り）"; }
# 速かった形（docs の t1）: 問いごとの log を止め（既定の info は check ごとに 1 行書く）、DB の接続を 100 にする。
# 段 5 で起こす OpenFGA も、この形にする（段 6 の数を、この天井と比べるため）。
container run -d --name authzdesk-bench-fga --network authzdesk-bench -c "$FGA_CPUS" -m "$FGA_MEM" \
  -p "127.0.0.1:$HOST_PORT:8080" "$OPENFGA_IMAGE" run --datastore-engine postgres --datastore-uri "$uri" \
  --playground-enabled=false --log-level warn --metrics-enabled=false \
  --datastore-max-open-conns 100 --datastore-max-idle-conns 100 >/dev/null
fga_ip=$(ip_of authzdesk-bench-fga)
up=false
for _ in $(seq 30); do curl -fs "http://127.0.0.1:$HOST_PORT/healthz" >/dev/null && { up=true; break; }; sleep 1; done
$up || ng "OpenFGA が 30 秒たっても答えない"

# 3. data（組 100・区分 1,000・関係の組 9,300）と、check の本文 2 万行（鍵を散らす）。
export FGA_API_URL="http://127.0.0.1:$HOST_PORT"
fga store create --name bench --model "$root/fga/model.fga" >"$work/store.json"
store=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['store']['id'])" "$work/store.json")
model=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['model']['authorization_model_id'])" "$work/store.json")
(cd "$work" && python3 "$here/seed.py" "$store" "$model" >/dev/null)
# fga tuple write は、書けなかった組があっても 0 で終わる（出力の failed に並べる）。数を見て止める。
fga tuple write --store-id "$store" --file "$work/tuples.json" --max-tuples-per-write 100 --max-parallel-requests 8 >"$work/write.json"
python3 - "$work/write.json" "$TUPLES" <<'PY' || ng "関係の組を、みなは書けなかった（上の数）"
import json, sys
d = json.load(open(sys.argv[1]))
ok, failed = len(d.get("successful") or []), len(d.get("failed") or [])
print(f"関係の組: 書けた {ok}・書けなかった {failed}", file=sys.stderr)
sys.exit(0 if ok == int(sys.argv[2]) and failed == 0 else 1)
PY

# 4. 測る。次の回は INVALID と出す（数えない）: 200 でない答えがある・つなぎの誤りがある（oha の successRate が 1 でない。
# oha は -z の終わりで切った「aborted due to deadline」を、成功の率から除いてある）。回ごとに、始めと終わりの load average も出す。
run() {
  local name=$1; shift
  # 前の回の oha の container（--rm）が消えるまで待つ（同じ名で起こすと断られる）。
  for _ in $(seq 30); do container ls -a | awk '$1=="authzdesk-bench-oha"' | grep -q . || break; sleep 1; done
  [ "$(sha "$oha")" = "$OHA_SHA256" ] || ng "oha の digest が、確かめた後に変わった"
  local before; before=$(load)
  container run --rm --name authzdesk-bench-oha --network authzdesk-bench -c "$OHA_CPUS" -m "$OHA_MEM" \
    -v /private/tmp/authzdesk-bench:/bench --entrypoint /bench/tools/oha-linux-arm64 "$POSTGRES_IMAGE" \
    --no-tui -m POST -H 'content-type: application/json' -Z /bench/checks.jsonl --output-format json "$@" \
    "http://$fga_ip:8080/stores/$store/check" >"$work/$name.json" 2>"$work/$name.err" || true
  [ -s "$work/$name.json" ] || { tail -5 "$work/$name.err" >&2; ng "$name: oha が結果を出さなかった（上の誤り）"; }
  python3 - "$work/$name.json" "$name" "$before" "$(load)" <<'PY'
import json, sys
d = json.load(open(sys.argv[1])); s = d["summary"]; p = d["latencyPercentiles"]
codes = d.get("statusCodeDistribution") or {}
errors = {k: v for k, v in (d.get("errorDistribution") or {}).items() if k != "aborted due to deadline"}
bad = [k for k in codes if k != "200"]
why = []
if bad: why.append("200 でない答えがある")
if s["successRate"] != 1: why.append("つなぎの誤りがある")
ms = lambda v: round(v * 1000, 2)
print((f"INVALID（{'・'.join(why)}） " if why else "") +
      f"{sys.argv[2]}: {round(s['requestsPerSec'])}/秒 p50 {ms(p['p50'])} ms p99 {ms(p['p99'])} ms "
      f"答え {codes} 誤り {errors} load average {sys.argv[3]} → {sys.argv[4]}")
PY
}
{
  echo "OpenFGA -c $FGA_CPUS -m ${FGA_MEM}・Postgres -c $PG_CPUS -m ${PG_MEM}・oha -c $OHA_CPUS -m ${OHA_MEM}・1 回 ${SECONDS_PER_RUN} 秒"
  for image in "$OPENFGA_IMAGE" "$POSTGRES_IMAGE"; do
    echo "image $image: $(container image inspect "$image" | python3 -c 'import json,sys;d=json.load(sys.stdin);d=d[0] if isinstance(d,list) else d;print(d["configuration"]["descriptor"]["digest"])')"
  done
  echo "oha $OHA_VERSION: sha256:$OHA_SHA256"
  echo "始めた時の load average: $(load)"
} >"$work/summary.txt"
cat "$work/summary.txt"
run warm -z 5s -c 50 >/dev/null
for c in 1 50 200; do run "c$c" -z "${SECONDS_PER_RUN}s" -c "$c" | tee -a "$work/summary.txt"; done
# 目当て ⑩ の形（並び 50・1,000 件/秒）と、一定の数を上げた回（並び 200）。
run q1000c50 -z "${SECONDS_PER_RUN}s" -c 50 -q 1000 --latency-correction | tee -a "$work/summary.txt"
for q in 1000 5000 10000; do run "q$q" -z "${SECONDS_PER_RUN}s" -c 200 -q "$q" --latency-correction | tee -a "$work/summary.txt"; done
echo "終えた時の load average: $(load)" | tee -a "$work/summary.txt"
