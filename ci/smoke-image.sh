#!/usr/bin/env bash
# image が、空の image の中で起き、本物の OpenFGA と並べて動くかを見る:
#   /healthz に答え、外の Host を 403 で断り、鍵の無い判定を 401 で断る。container の中の命令（/authzdesk）で
#   使い手・組・区分・管理者・鍵を登録し、出した鍵で判定が答える。止める合図で自分から終わり（終わりの code 0）、
#   同じ volume で新しい container を起こしても、鍵と登録が残る。OpenFGA に無い model を指すと、訳を出して起きない。
# OpenFGA は v1.10.2（digest で固定・memory の datastore）を同じ network に起こし、store と model（fga/model.fga）は
# OpenFGA の CLI の fga で作る（fga は PATH に在ること。CI では workflow がバージョンと checksum を固定して入れる）。
# 使い方: ci/smoke-image.sh <image>
# docker・curl・jq・fga が要る（GitHub の runner の docker で流す。手元では重い image を作らない）。
# container・volume・network の名は smoke-authzdesk で始める（共有の環境の名（authzdesk.box・authzdesk-openfga.box・
# authzdesk-pg.box・volume authzdesk-data・authzdesk-pg-data）を含まない。.claude/roles/config.jsonc の守りに当てないため）。
# 名と port は SMOKE_NAME・SMOKE_PORT・SMOKE_FGA_PORT で替えられる（既定は smoke-authzdesk と 18855・18856。
# 共有の authzdesk の口 8805 とは別の、手元の試しの帯 18850〜18859 から）。
set -euo pipefail

usage='使い方: ci/smoke-image.sh <image>'
image=${1:?$usage}
if [ $# -ne 1 ]; then
  echo "$usage" >&2
  exit 2
fi
name=${SMOKE_NAME:-smoke-authzdesk}
port=${SMOKE_PORT:-18855}
fga_port=${SMOKE_FGA_PORT:-18856}
url=http://127.0.0.1:$port
tmp=$(mktemp -d)
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
# openfga/openfga:v1.10.2 の manifest list の digest（取り先も digest も、ci.yml の job openfga と同じ）。
openfga_image=ghcr.io/openfga/openfga:v1.10.2@sha256:5f53b133cb310f9014c4f85b702ce488b8fbd625933b86de0c54365e9f5e9139
net=$name-net
volume=$name-db
openfga=$name-openfga
# 起こし直しの container（同じ volume の、新しい container）と、無い model を指す container。
second=$name-again
nomodel=$name-nomodel
# 形は正しいが、どの store にも無い model の id。
missing_model=01ARZ3NDEKTSV4RRFFQ69G5FAV

ng() {
  echo "NG: $*" >&2
  exit 1
}
up() {
  for _ in $(seq 1 40); do
    if curl -fsS "$url/healthz"; then return; fi
    sleep 0.5
  done
  return 1
}
# 後片付け: container と volume と network を消す（消す前に log を出す）。
cleanup() {
  for c in "$name" "$second" "$nomodel" "$openfga"; do
    if docker inspect "$c" >/dev/null 2>&1; then docker logs "$c" || true; fi
    docker rm -f -v "$c" >/dev/null 2>&1 || true
  done
  docker volume rm "$volume" >/dev/null 2>&1 || true
  docker network rm "$net" >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT

# OpenFGA（memory）。authzdesk は同じ network の名で gRPC の口（8081）に届く。fga は host から HTTP の口（8080）に届く。
docker network create "$net" >/dev/null
docker volume create "$volume" >/dev/null
docker run -d --name "$openfga" --network "$net" -p "127.0.0.1:$fga_port:8080" \
  "$openfga_image" run --playground-enabled=false
ready=no
for _ in $(seq 1 60); do
  if curl -fsS "http://127.0.0.1:$fga_port/healthz" >/dev/null 2>&1; then
    ready=yes
    break
  fi
  sleep 0.5
done
[ "$ready" = yes ] || ng "OpenFGA が起きない"
fga store create --api-url "http://127.0.0.1:$fga_port" --name authzdesk-smoke --model "$root/fga/model.fga" >"$tmp/store.json"
store_id=$(jq -r '.store.id' "$tmp/store.json")
model_id=$(jq -r '.model.authorization_model_id' "$tmp/store.json")
for id in "$store_id" "$model_id"; do
  if [ -z "$id" ] || [ "$id" = null ]; then ng "store か model の id が取れない: $(cat "$tmp/store.json")"; fi
done

# authzdesk を、DB の volume を /data に付けて起こす（$1 は container の名・$2 は model の id）。
start() {
  docker run -d --name "$1" --network "$net" -p "127.0.0.1:$port:8080" -v "$volume:/data" \
    -e "AUTHZDESK_OPENFGA_URL=http://$openfga:8081" \
    -e "AUTHZDESK_OPENFGA_STORE_ID=$store_id" \
    -e "AUTHZDESK_OPENFGA_MODEL_ID=$2" \
    "$image" >/dev/null
}
code() { curl -s -o /dev/null -w '%{http_code}' "$@"; }
tenant=webcapture/smoke
area=$tenant/exemptions
manager=user:idp/smoke-manager
# 判定を訊く（$1 は鍵。空なら Authorization を付けない）。答えの本文を $tmp/check.json に置き、状態を返す。
ask() {
  local auth=()
  if [ -n "$1" ]; then auth=(-H "Authorization: Bearer $1"); fi
  curl -s -o "$tmp/check.json" -w '%{http_code}' -X POST -H 'Content-Type: application/json' ${auth[@]+"${auth[@]}"} \
    --data "{\"subject\":\"$manager\",\"relation\":\"can_manage\",\"area\":\"$area\"}" "$url/api/check"
}

start "$name" "$model_id"
up | tee "$tmp/healthz.json"
echo
jq -e '.status == "ok" and (.version | length > 0) and (.now | length > 0)' "$tmp/healthz.json" >/dev/null

# 守り: 外の Host は 403。鍵の無い判定は 401。
test "$(code -H 'Host: evil.example' "$url/healthz")" = 403 || ng "外の Host が 403 でない"
test "$(ask '')" = 401 || ng "鍵の無い判定が 401 でない: $(cat "$tmp/check.json")"

# 登録は container の中の命令で（server と同じ環境変数で、同じ DB と OpenFGA に当たる）。
reg() { docker exec "$1" /authzdesk "${@:2}"; }
reg "$name" app add webcapture --subjects people
reg "$name" tenant add "$tenant" --groups idp:smoke
reg "$name" area add "$area"
reg "$name" manager add "$tenant" "$manager" --by smoke
key=$(reg "$name" key issue webcapture)
[ -n "$key" ] || ng "key issue が鍵を出さない"
test "$(ask "$key")" = 200 || ng "出した鍵の判定が 200 でない: $(cat "$tmp/check.json")"
test "$(cat "$tmp/check.json")" = '{"allowed":true}' || ng "管理者の can_manage が true でない: $(cat "$tmp/check.json")"

# 止める合図（SIGTERM）で、自分から終わるか（PID 1 は受け口が無いと合図を無視し、docker が 10 秒後に SIGKILL で落とす:
# 終わりの code が 137 になる）。
docker stop "$name" >/dev/null
test "$(docker inspect -f '{{.State.ExitCode}}' "$name")" = 0 || ng "止める合図で 0 で終わらない"
# 起きた時の行と、止める合図の行（grep -q に pipe でつながない: grep が先に終わると、書く側が SIGPIPE で落ちる）。
docker logs "$name" >"$tmp/logs.txt" 2>&1
grep -q 'authzdesk .* listen=0.0.0.0:8080' "$tmp/logs.txt" || ng "起きた時の行が無い"
grep -q 'signal SIGTERM' "$tmp/logs.txt" || ng "止める合図の行が無い"
docker rm "$name" >/dev/null

# 同じ volume の新しい container でも、鍵と登録が残る（DB は volume に在り、container の中には無い）。
start "$second" "$model_id"
up >/dev/null || ng "起こし直した container が答えない"
test "$(ask "$key")" = 200 || ng "起こし直した後、前の鍵の判定が 200 でない: $(cat "$tmp/check.json")"
test "$(cat "$tmp/check.json")" = '{"allowed":true}' || ng "起こし直した後、管理者の can_manage が true でない: $(cat "$tmp/check.json")"
reg "$second" key list webcapture >"$tmp/keys.txt"
grep -q '使える' "$tmp/keys.txt" || ng "起こし直した後、key list に使える鍵が無い"
docker stop "$second" >/dev/null

# OpenFGA に無い model を指すと、受ける前に訳を出して、0 でない code で終わる（volume は付けない）。
status=0
out=$(docker run --name "$nomodel" --network "$net" \
  -e "AUTHZDESK_OPENFGA_URL=http://$openfga:8081" \
  -e "AUTHZDESK_OPENFGA_STORE_ID=$store_id" \
  -e "AUTHZDESK_OPENFGA_MODEL_ID=$missing_model" \
  "$image" 2>&1) || status=$?
echo "$out"
[ "$status" -ne 0 ] || ng "無い model を指しても 0 で終わった"
case "$out" in
  *"OpenFGA の model を"*) ;;
  *) ng "無い model を指した時に「OpenFGA の model を」の訳が出ない" ;;
esac
echo "image は動く: ${image}"
