#!/usr/bin/env bash
# authzdesk の通しの測り（段 6）。authzdesk の /api/check を通して、1 秒に何件・どの速さで答えるかを、2 か所から見る:
#   ② 同じ network の Linux の container から authzdesk の container に直に投げる（host の中継を通さない）。
#   ③ host から 127.0.0.1 の口に投げる（使い手から見た往復。目当て ⑩ はこちらで決める）。
# 手順と読み方は docs/src/bench.md。
#
# 使い捨ての container（名は authzdesk-bench-*・network authzdesk-bench・volume authzdesk-bench-appdata）で、
# Postgres 17 と OpenFGA v1.10.2（bench/ceiling.sh と同じ形）と、release の authzdesk の image（取るだけ。手元では作らない）を起こす。
# OpenFGA に bench/seed.py と同じ data（組 100・区分 1,000・関係の組 9,300）を書き、authzdesk には使い手 webcapture と
# その鍵だけを登録する（判定の API が要るのは資格だけ。区分の使い手は名の頭で決まる）。共有の環境（DevOps の 3 つの container）には
# 当てない。終わったら container と volume と network を消す。
#
# 要る物: Apple の container（1.7 以上）・fga（OpenFGA の CLI）・python3・curl・gh（oha を取る）。
# 使い方: bench/through.sh <結果を置く folder>（終えたら、回ごとの oha の JSON と summary.txt を folder に写す）
# 作業の folder は /private/tmp/authzdesk-bench に決めてある（bench/ceiling.sh と同じ。oha の container に字で渡す）。
# 口は host の 127.0.0.1 の 18851（OpenFGA。seed に使う）と 18857（authzdesk）に決めてある（18850〜18859 の内）。
# 環境変数: FGA_CPUS・FGA_MEM（OpenFGA の container の -c・-m。既定 4・1G）、PG_CPUS・PG_MEM（既定 4・1G）、
#           APP_CPUS・APP_MEM（authzdesk。既定 4・1G）、OHA_CPUS・OHA_MEM（② の oha。既定 4・1G）、SECONDS_PER_RUN（既定 20）
# 鍵は、回ごとに使い捨ての DB で出す物。作業の folder の file（600）にだけ置き、画面にも summary.txt にも出さない。
# macOS の bash（3.2）でも動く書き方にする。変数の後ろに日本語の字を続ける時は ${名} と書く（3.2 は名を読み違える）。
set -euo pipefail

OPENFGA_IMAGE=openfga/openfga:v1.10.2
POSTGRES_IMAGE=postgres:17-alpine
APP_IMAGE=ghcr.io/uraitakahito/authzdesk:v0.1.0@sha256:ac06a7aecfbbde8a03f91e3fd0168d7105060b488c2fdc9fb0e2bc6d4da4652b
OHA_VERSION=v1.16.0
# release の digest（https://github.com/hatoo/oha/releases/tag/v1.16.0 の oha-linux-arm64 と oha-macos-arm64）。
OHA_LINUX_SHA256=99a790eb8c3e0feaca974bd6b32f0f8d4426a0c5b289f39e833e5b2c7529cd39
OHA_MACOS_SHA256=7dea53ecb8342a7a067e1976fd0aef44ac33d9cc6b1e65c53637ffb932da63c4
TUPLES=9300
FGA_PORT=18851

out=${1:?使い方: bench/through.sh <結果を置く folder>}
FGA_CPUS=${FGA_CPUS:-4}; FGA_MEM=${FGA_MEM:-1G}
PG_CPUS=${PG_CPUS:-4}; PG_MEM=${PG_MEM:-1G}
APP_CPUS=${APP_CPUS:-4}; APP_MEM=${APP_MEM:-1G}
OHA_CPUS=${OHA_CPUS:-4}; OHA_MEM=${OHA_MEM:-1G}
SECONDS_PER_RUN=${SECONDS_PER_RUN:-20}
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=/private/tmp/authzdesk-bench
key="$work/app.key"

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

# 0. 前の回の残り・ほかの人が流している回（bench/ceiling.sh も含む）が無いかを見る（在れば消さずに止める。trap はこの後に掛ける）。
if container ls -a | awk '$1 ~ /^authzdesk-bench-/' | grep -q . \
  || container network ls | awk '$1=="authzdesk-bench"' | grep -q . \
  || container volume ls | awk '$1=="authzdesk-bench-appdata"' | grep -q .; then
  ng "authzdesk-bench-* の container か network authzdesk-bench か volume authzdesk-bench-appdata が在る（前の回の残りか、ほかの人が流している）。container ls -a・container network ls・container volume ls で見て、自分の残りなら名を書いて消してから流し直す"
fi
# 古い結果と前の鍵は、何より先に消す（途中で落ちても、前の回の結果を今の回の folder に写さない）。
mkdir -p "$work/tools"
rm -f "$work"/*.json "$work"/*.jsonl "$work"/*.err "$work"/summary.txt "$key"

cleanup() {
  container stop authzdesk-bench-oha >/dev/null 2>&1 || true
  container rm authzdesk-bench-oha >/dev/null 2>&1 || true
  container stop authzdesk-bench-migrate >/dev/null 2>&1 || true
  container rm authzdesk-bench-migrate >/dev/null 2>&1 || true
  container stop authzdesk-bench-app >/dev/null 2>&1 || true
  container rm authzdesk-bench-app >/dev/null 2>&1 || true
  container stop authzdesk-bench-fga >/dev/null 2>&1 || true
  container rm authzdesk-bench-fga >/dev/null 2>&1 || true
  container stop authzdesk-bench-pg >/dev/null 2>&1 || true
  container rm authzdesk-bench-pg >/dev/null 2>&1 || true
  container volume rm authzdesk-bench-appdata >/dev/null 2>&1 || true
  container network rm authzdesk-bench >/dev/null 2>&1 || true
  rm -f "$key"
}
# 写すのは、回の結果（warm は除く）と summary.txt だけ（鍵の file は写さない）。
copy_out() {
  for f in "$work"/net-*.json "$work"/host-*.json "$work"/summary.txt; do
    [ -f "$f" ] && cp "$f" "$out"/
  done
  return 0
}
trap 'cleanup; copy_out' EXIT

# 1. oha（② は Linux、③ は macOS の物。バージョンと digest を確かめる。作業の folder はほかの人も書けるので、走らせる前にも毎回見る）。
oha_linux="$work/tools/oha-linux-arm64"
oha_macos="$work/tools/oha-macos-arm64"
if [ ! -x "$oha_linux" ] || [ "$(sha "$oha_linux")" != "$OHA_LINUX_SHA256" ]; then
  gh release download "$OHA_VERSION" --repo hatoo/oha -p oha-linux-arm64 -D "$work/tools" --clobber
  [ "$(sha "$oha_linux")" = "$OHA_LINUX_SHA256" ] || ng "oha（Linux）の digest が違う"
  chmod +x "$oha_linux"
fi
if [ ! -x "$oha_macos" ] || [ "$(sha "$oha_macos")" != "$OHA_MACOS_SHA256" ]; then
  gh release download "$OHA_VERSION" --repo hatoo/oha -p oha-macos-arm64 -D "$work/tools" --clobber
  [ "$(sha "$oha_macos")" = "$OHA_MACOS_SHA256" ] || ng "oha（macOS）の digest が違う"
  chmod +x "$oha_macos"
fi

# 2. 使い捨ての network・Postgres・OpenFGA（bench/ceiling.sh と同じ形）。名は字で書く（roster の guard は、変数で渡した名を
# 共有の環境に当たるとみなす）。同じ network でも名で引けないので、IP で指す。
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
# 段 1c で速かった形（docs の t1）。天井の数と比べるため、bench/ceiling.sh と同じ旗にする。
container run -d --name authzdesk-bench-fga --network authzdesk-bench -c "$FGA_CPUS" -m "$FGA_MEM" \
  -p "127.0.0.1:18851:8080" "$OPENFGA_IMAGE" run --datastore-engine postgres --datastore-uri "$uri" \
  --playground-enabled=false --log-level warn --metrics-enabled=false \
  --datastore-max-open-conns 100 --datastore-max-idle-conns 100 >/dev/null
fga_ip=$(ip_of authzdesk-bench-fga)
up=false
for _ in $(seq 30); do curl -fs "http://127.0.0.1:$FGA_PORT/healthz" >/dev/null && { up=true; break; }; sleep 1; done
$up || ng "OpenFGA が 30 秒たっても答えない"

# 3. data（組 100・区分 1,000・関係の組 9,300）と、/api/check の本文 2 万行（bench/seed.py と同じ問いの並び）。
export FGA_API_URL="http://127.0.0.1:$FGA_PORT"
fga store create --name bench --model "$root/fga/model.fga" >"$work/store.json"
store=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['store']['id'])" "$work/store.json")
model=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['model']['authorization_model_id'])" "$work/store.json")
(cd "$work" && python3 "$here/seed.py" --through >/dev/null)
# fga tuple write は、書けなかった組があっても 0 で終わる（出力の failed に並べる）。数を見て止める。
fga tuple write --store-id "$store" --file "$work/tuples.json" --max-tuples-per-write 100 --max-parallel-requests 8 >"$work/write.json"
python3 - "$work/write.json" "$TUPLES" <<'PY' || ng "関係の組を、みなは書けなかった（上の数）"
import json, sys
d = json.load(open(sys.argv[1]))
ok, failed = len(d.get("successful") or []), len(d.get("failed") or [])
print(f"関係の組: 書けた {ok}・書けなかった {failed}", file=sys.stderr)
sys.exit(0 if ok == int(sys.argv[2]) and failed == 0 else 1)
PY

# 4. authzdesk（release の image を取って起こす。サインインの設定は渡さない＝画面は出さない。判定の API はそのまま動く）。
# 起きる時に OpenFGA の model を見るので、store と model を作った後に起こす。
container image pull "$APP_IMAGE" >/dev/null
container volume create authzdesk-bench-appdata >/dev/null
container run -d --name authzdesk-bench-app --network authzdesk-bench -c "$APP_CPUS" -m "$APP_MEM" \
  -p 127.0.0.1:18857:8080 -v authzdesk-bench-appdata:/data \
  -e "AUTHZDESK_OPENFGA_URL=http://$fga_ip:8081" \
  -e "AUTHZDESK_OPENFGA_STORE_ID=$store" -e "AUTHZDESK_OPENFGA_MODEL_ID=$model" \
  -e AUTHZDESK_LISTEN=0.0.0.0:8080 "$APP_IMAGE" >/dev/null
app_ip=$(ip_of authzdesk-bench-app)
up=false
for _ in $(seq 30); do curl -fs http://127.0.0.1:18857/healthz >/dev/null && { up=true; break; }; sleep 1; done
$up || { container logs authzdesk-bench-app 2>&1 | tail -5 >&2; ng "authzdesk が 30 秒たっても答えない（上の記録）"; }

# 5. 使い手 webcapture と、その鍵（鍵の字は stdout に 1 度だけ出る。file にだけ受け、画面には出さない）。
container exec authzdesk-bench-app /authzdesk app add webcapture --subjects people >/dev/null
(umask 077; container exec authzdesk-bench-app /authzdesk key issue webcapture >"$key" 2>"$work/key.err") \
  || { tail -5 "$work/key.err" >&2; ng "鍵を出せなかった（上の誤り）"; }
chmod 600 "$key"
[ "$(wc -l <"$key" | tr -d ' ')" = 1 ] || ng "鍵の file が 1 行でない"
# 測る前に、鍵で 1 件だけ答えるかを見る（200 でなければ、測らずに止める。答えの本文も鍵も出さない）。
# 鍵は命令の字に書かない（header の file で渡す。file は作業の folder の中で 600）。
printf 'Authorization: Bearer %s\n' "$(cat "$key")" > "$work/app.auth"
chmod 600 "$work/app.auth"
code=$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'content-type: application/json' \
  -H @"$work/app.auth" --data "$(head -1 "$work/through.jsonl")" http://127.0.0.1:18857/api/check)
rm -f "$work/app.auth"
[ "$code" = 200 ] || ng "試しの判定が 200 でない（${code}）"

# 6. 測る。次の回は INVALID と出す（数えない）: 200 でない答えがある・つなぎの誤りがある（oha の successRate が 1 でない。
# oha は -z の終わりで切った「aborted due to deadline」を、成功の率から除いてある）。回ごとに、始めと終わりの load average も出す。
report() {
  python3 - "$work/$1.json" "$1" "$2" "$(load)" <<'PY'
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
# ② 同じ network の container から。鍵は oha の引数に要る（oha v1.16.0 に header を file から読む旗は無い）ので、
# container の中の sh で file から読んで渡す（host の process の一覧には鍵の字を出さない）。Host は守りの層が 127.0.0.1 だけを受ける。
run_net() {
  local name=$1; shift
  # 前の回の oha の container（--rm）が消えるまで待つ（同じ名で起こすと断られる）。
  for _ in $(seq 30); do container ls -a | awk '$1=="authzdesk-bench-oha"' | grep -q . || break; sleep 1; done
  [ "$(sha "$oha_linux")" = "$OHA_LINUX_SHA256" ] || ng "oha（Linux）の digest が、確かめた後に変わった"
  local before; before=$(load)
  # shellcheck disable=SC2016 # $(cat …) と "$@" は container の中の sh が展開する。
  container run --rm --name authzdesk-bench-oha --network authzdesk-bench -c "$OHA_CPUS" -m "$OHA_MEM" \
    -v /private/tmp/authzdesk-bench:/bench --entrypoint /bin/sh "$POSTGRES_IMAGE" -c \
    'exec /bench/tools/oha-linux-arm64 --no-tui -m POST -H "content-type: application/json" -H "Host: 127.0.0.1" \
       -H "Authorization: Bearer $(cat /bench/app.key)" -Z /bench/through.jsonl --output-format json "$@"' \
    oha "$@" "http://$app_ip:8080/api/check" >"$work/$name.json" 2>"$work/$name.err" || true
  [ -s "$work/$name.json" ] || { tail -5 "$work/$name.err" >&2; ng "$name: oha が結果を出さなかった（上の誤り）"; }
  report "$name" "$before"
}
# ③ host から 127.0.0.1 の口へ（使い手から見た往復）。鍵は -H で渡す（使い捨ての鍵。host の process の一覧には出る）。
run_host() {
  local name=$1; shift
  [ "$(sha "$oha_macos")" = "$OHA_MACOS_SHA256" ] || ng "oha（macOS）の digest が、確かめた後に変わった"
  local before; before=$(load)
  "$oha_macos" --no-tui -m POST -H 'content-type: application/json' -H "Authorization: Bearer $(cat "$key")" \
    -Z "$work/through.jsonl" --output-format json "$@" http://127.0.0.1:18857/api/check \
    >"$work/$name.json" 2>"$work/$name.err" || true
  [ -s "$work/$name.json" ] || { tail -5 "$work/$name.err" >&2; ng "$name: oha が結果を出さなかった（上の誤り）"; }
  report "$name" "$before"
}
# 組ごとに同じ回を流す: 並び 1・50・200、目当て ⑩ の形（並び 50・1,000 件/秒）、一定の数を上げた回（並び 200）。
measure() {
  local set=$1
  "run_$set" "warm-$set" -z 5s -c 50 >/dev/null
  for c in 1 50 200; do "run_$set" "$set-c$c" -z "${SECONDS_PER_RUN}s" -c "$c" | tee -a "$work/summary.txt"; done
  "run_$set" "$set-q1000c50" -z "${SECONDS_PER_RUN}s" -c 50 -q 1000 --latency-correction | tee -a "$work/summary.txt"
  for q in 1000 5000 10000; do
    "run_$set" "$set-q$q" -z "${SECONDS_PER_RUN}s" -c 200 -q "$q" --latency-correction | tee -a "$work/summary.txt"
  done
}
digest_of() {
  container image inspect "$1" | python3 -c 'import json,sys;d=json.load(sys.stdin);d=d[0] if isinstance(d,list) else d;print(d["configuration"]["descriptor"]["digest"])'
}
{
  echo "authzdesk -c $APP_CPUS -m ${APP_MEM}・OpenFGA -c $FGA_CPUS -m ${FGA_MEM}・Postgres -c $PG_CPUS -m ${PG_MEM}・oha（②）-c $OHA_CPUS -m ${OHA_MEM}・1 回 ${SECONDS_PER_RUN} 秒"
  for image in "$APP_IMAGE" "$OPENFGA_IMAGE" "$POSTGRES_IMAGE"; do echo "image $image: $(digest_of "$image")"; done
  echo "oha $OHA_VERSION: linux sha256:${OHA_LINUX_SHA256}・macos sha256:$OHA_MACOS_SHA256"
  echo "始めた時の load average: $(load)"
} >"$work/summary.txt"
cat "$work/summary.txt"
echo "② 同じ network の container から（http://<authzdesk の IP>:8080/api/check）" | tee -a "$work/summary.txt"
measure net
echo "③ host から（http://127.0.0.1:18857/api/check。使い手から見た往復）" | tee -a "$work/summary.txt"
measure host
echo "終えた時の load average: $(load)" | tee -a "$work/summary.txt"

# 7. 目当て ⑩（並び 50・1,000 件/秒・使い手から見た p99 20 ms 以下）を、③ の host-q1000c50 で決める。
python3 - "$work/host-q1000c50.json" <<'PY' | tee -a "$work/summary.txt"
import json, sys
d = json.load(open(sys.argv[1])); s = d["summary"]; p = d["latencyPercentiles"]
codes = d.get("statusCodeDistribution") or {}
rps, p99 = s["requestsPerSec"], p["p99"] * 1000
ok = rps >= 990 and list(codes) == ["200"] and s["successRate"] == 1 and p99 <= 20
print(f"目当て ⑩（③ host-q1000c50）: {'PASS' if ok else 'FAIL'} "
      f"{round(rps)}/秒（990 以上）・p99 {round(p99, 2)} ms（20 以下）・答え {codes}（200 だけ）・成功の率 {s['successRate']}（1）")
PY
