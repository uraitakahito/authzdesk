#!/usr/bin/env bash
# ci/pull-image.sh の試験。偽の docker を PATH の頭に置き、取れる・途中で落ちる・止まる・在らない、の形で打つ。
# 偽の sleep と date も置き、時計を作り物にする（下）。網にも本物の docker にも触らない。期待と違えば、その場合を出して exit 1。CI の job `test` が流す。
# 使い方: ci/test-pull-image.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/pull-image.sh"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0

# 偽の docker: `docker pull <ref>` の回ごとに、$FAKE_PLAN の file の次の行のとおりに振る舞い、打たれた引数を calls.txt に書く。
#   ok = 取れる・hang = 答えずに止まる・stuck = 止まり、終われの合図（TERM）も聞かない・ほかの字 = その字を誤りに出して 1 で終わる。行が尽きたら ok。
#   止まる形は本物の sleep で止まる（1 回の取りを切る timeout は、本物の時計で切るため）。
mkdir "$work/bin"
cat >"$work/bin/docker" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >>"$FAKE_DIR/calls.txt"
step=$(sed -n "$(grep -c '' "$FAKE_DIR/calls.txt")p" "$FAKE_DIR/plan.txt")
case "${step:-ok}" in
  ok) echo "Status: Downloaded newer image" ;;
  hang) exec "$REAL_SLEEP" 30 ;;
  stuck) trap '' TERM; exec "$REAL_SLEEP" 30 ;;
  *) echo "$step" >&2; exit 1 ;;
esac
FAKE
# 作り物の時計: script は長さを date +%s で数え、待ちを sleep でする。偽の sleep は待たずに clock.txt の秒を進め、偽の date +%s は
# その秒を返す。こうすると、長さの内の取りの回数が、待ちの秒だけで決まる（偽の docker を起こす手間・load の高さ・秒の境に依らない）。
# 本物の時計で数えていた時は、load が高いと偽の docker を起こす手間が長さを食い、取りが期待より少なくなって落ちた。
cat >"$work/bin/sleep" <<'FAKE'
#!/usr/bin/env bash
case "$1" in '' | *[!0-9]*) echo "偽の sleep: 整数の秒でない: $1" >&2; exit 2 ;; esac
echo $(($(cat "$FAKE_DIR/clock.txt") + $1)) >"$FAKE_DIR/clock.txt"
FAKE
cat >"$work/bin/date" <<'FAKE'
#!/usr/bin/env bash
[ "$*" = +%s ] || { echo "偽の date: +%s のほかは知らない: $*" >&2; exit 2; }
cat "$FAKE_DIR/clock.txt"
FAKE
chmod +x "$work/bin/docker" "$work/bin/sleep" "$work/bin/date"
real_sleep=$(command -v sleep)

a=public.ecr.aws/docker/library/rust:1-alpine@sha256:$(printf 'a%.0s' $(seq 1 64))
b=ghcr.io/example/b@sha256:$(printf 'b%.0s' $(seq 1 64))
printf '# FROM public.ecr.aws/docker/library/old@sha256:%s\nFROM %s AS build\nRUN true\nFROM scratch\n' "$(printf 'c%.0s' $(seq 1 64))" "$a" >"$work/Containerfile"
printf '# 注\nB_IMAGE=%s\nB_VERSION=1.0.0\n' "$b" >"$work/upstream.env"
printf '%s\n' "$b" >"$work/pushed.txt"
printf 'FROM scratch\n' >"$work/none"
printf 'FROM public.ecr.aws/docker/library/rust:1-alpine\n' >"$work/nodigest"

# $1 は場合の名、$2 は期待する exit、$3 は期待する docker pull の回数、$4 は出力に在るべき字（空なら見ない）、
# $5 は偽の docker の筋書き、残りは script の引数。時計は場合ごとに 1000 秒から始める。
expect() {
  local name=$1 want=$2 pulls=$3 text=$4 plan=$5 got=0 count
  shift 5
  printf '%s\n' "$plan" >"$work/plan.txt"
  : >"$work/calls.txt"
  echo 1000 >"$work/clock.txt"
  PATH="$work/bin:$PATH" FAKE_DIR="$work" REAL_SLEEP="$real_sleep" PULL_IMAGE_WAIT=1 PULL_IMAGE_MAX_WAIT="${max:-60}" PULL_IMAGE_TRY_SECONDS=2 PULL_IMAGE_TOTAL_SECONDS="${total:-20}" \
    "$script" "$@" >"$work/out.txt" 2>&1 || got=$?
  count=$(grep -c '' "$work/calls.txt" || true)
  if [ "$got" = "$want" ] && [ "$count" = "$pulls" ] && { [ -z "$text" ] || grep -qF -- "$text" "$work/out.txt"; }; then
    echo "ok: ${name}（exit ${got}・取りは ${count} 回）"
  else
    echo "NG: ${name}: exit ${got}・取りは ${count} 回（期待は exit ${want}・${pulls} 回・「${text}」の字）" >&2
    sed 's/^/  /' "$work/out.txt" >&2
    fail=1
  fi
}

dns='failed to do request: Get "https://public.ecr.aws/v2/": dial tcp: lookup public.ecr.aws on 127.0.0.53:53: server misbehaving'
eof='Error response from daemon: Get "https://ghcr.io/v2/": EOF'

expect "2 つの file の image を 1 度ずつ取る" 0 2 "" ok "$work/Containerfile" "$work/upstream.env"
if [ "$(cat "$work/calls.txt")" != "pull --quiet $a
pull --quiet $b" ]; then
  echo "NG: 取った image が、file に書いた物と違う（注の行は読まない）" >&2
  cat "$work/calls.txt" >&2
  fail=1
fi
expect "DNS が引けずに落ちたら、取り直す" 0 2 "::warning::" "$dns" "$work/Containerfile"
expect "EOF が 2 度続いても、取り直す" 0 3 "::warning::" "$eof
$eof" "$work/upstream.env"
expect "答えずに止まったら、切って取り直す" 0 2 "2 秒で終わらないので切った" hang "$work/Containerfile"
expect "終われの合図を聞かなくても、切って取り直す" 0 2 "2 秒で終わらないので切った" stuck "$work/Containerfile"
max=1 expect "待ちは、上限より延ばさない" 0 4 "::warning::" "$eof
$eof
$eof" "$work/upstream.env"
if [ "$(grep -cF '。1 秒待って取り直す' "$work/out.txt")" != 3 ]; then
  echo "NG: 待ちが上限（1 秒）を越えた" >&2
  cat "$work/out.txt" >&2
  fail=1
fi
# 待ちは 1 秒・2 秒。2 つ目の待ちで長さ（3 秒）に届くが、あきらめずに、その終わりでもう 1 度取る。
total=3 expect "長さを使い切るまで取り直し、それでも取れなければ落ちる" 1 3 "::error::" "$eof
$eof
$eof
$eof" "$work/upstream.env"
# 長さは 1 度の打ちの image みなで分け合う。1 つ目を取るのに長さ（3 秒）を使い切ったら、2 つ目は 1 度落ちたら取り直さない。
total=3 expect "長さは image みなで分け合い、使い切った後の image は取り直さない" 1 4 "予備の置き場を使わない取り" "$eof
$eof
ok
$eof" "$work/Containerfile" "$work/upstream.env"
expect "取りすぎの断り（login とは別）は、待って取り直す" 0 2 "::warning::" "toomanyrequests: Rate exceeded" "$work/Containerfile"
# login の断りは、待っても直らず、続けると断りが長引きうるので、取り直さずに落ちる。
expect "login が断られたら、すぐ落ちる" 1 1 "login を断った" "unauthorized: incorrect username or password" "$work/Containerfile"
expect "login の断りが続いて止められた時も、すぐ落ちる" 1 1 "login を断った" "toomanyrequests: too many failed login attempts for username or IP address" "$work/Containerfile"
expect "ただの unauthorized は、一時の断りかもしれないので、取り直す" 0 2 "::warning::" "Error response from daemon: unauthorized" "$work/pushed.txt"
# 書き違いは、待っても直らないので、取り直さずに落ちる。
expect "digest の物が無ければ、すぐ落ちる" 1 1 "::error::" "Error response from daemon: manifest unknown" "$work/upstream.env"
expect "在らない image は、すぐ落ちる" 1 1 "::error::" "Error response from daemon: pull access denied for nope, repository does not exist or may require 'docker login'" "$work/Containerfile"
expect "ghcr.io は、在らない image に denied とだけ返す" 1 1 "::error::" 'Error response from daemon: Get "https://ghcr.io/v2/example/b/manifests/sha256:0": denied' "$work/upstream.env"
expect "その CPU の image が無ければ、すぐ落ちる" 1 1 "::error::" "no matching manifest for linux/arm64/v8 in the manifest list entries" "$work/Containerfile"
# release の push の段は、置いた image の名（tag の無い <image>@<digest>）だけを書いた file を渡す。
expect "置いた image を見る時も、切れたら取り直す" 0 3 "::warning::" "$eof
$eof" "$work/pushed.txt"
if [ "$(sort -u "$work/calls.txt")" != "pull --quiet $b" ]; then
  echo "NG: 取った image が、置いた物と違う" >&2
  cat "$work/calls.txt" >&2
  fail=1
fi
expect "置いた image が無ければ、すぐ落ちる" 1 1 "::error::" "Error response from daemon: manifest unknown" "$work/pushed.txt"
expect "manifest が digest と違えば、すぐ落ちる" 1 1 "::error::" "manifest verification failed for digest sha256:0" "$work/pushed.txt"
expect "層が digest と違えば、すぐ落ちる" 1 1 "::error::" "filesystem layer verification failed for digest sha256:0" "$work/pushed.txt"
expect "設定が digest と違えば、すぐ落ちる" 1 1 "::error::" "image config verification failed for digest sha256:0" "$work/pushed.txt"
expect "取った物が digest と違えば、すぐ落ちる（containerd の字）" 1 1 "::error::" "failed commit on ref \"layer-sha256:0\": unexpected commit digest sha256:1, expected sha256:0: failed precondition" "$work/pushed.txt"
expect "1 つ目が在らなければ、2 つ目は取らない" 1 1 "::error::" "Error response from daemon: $a: not found" "$work/Containerfile" "$work/upstream.env"
# 何も取らないまま通ると、後の docker build が取り直しの無い取りに戻る。
expect "digest の付いた image の無い file は断る" 1 0 "NG: " ok "$work/Containerfile" "$work/none"
expect "digest の無い FROM だけの file は断る" 1 0 "NG: " ok "$work/nodigest"
expect "在らない file は断る" 1 0 "NG: " ok "$work/no-such-file"
expect "引数が無ければ断る" 2 0 "使い方" ok

# --build-args（AI-123）: ECR Public の docker/library の image は、月の上限の断りなら待たずに、ほかの落ちで長さを使い切ったら落ちる前に、
# 同じ digest を予備から取り、build に渡す差し替えの旗を file に書く。予備を使わなければ、file は空。
m=mirror.gcr.io/library/rust@sha256:$(printf 'a%.0s' $(seq 1 64))
ctx="--build-context=$a=docker-image://$m"
limit='429 Too Many Requests - Server message: toomanyrequests: Data limit exceeded'
# $1 は場合の名、$2 は旗の file に在るべき中身。expect の後に呼ぶ。
args_is() {
  if [ "$(cat "$work/args.txt")" != "$2" ]; then
    echo "NG: $1: 旗の file が「$(cat "$work/args.txt")」（期待は「$2」）" >&2
    fail=1
  fi
}
printf 'old\n' >"$work/args.txt"
expect "--build-args で取れたら、旗の file を空にする" 0 1 "取った: $a" ok --build-args "$work/args.txt" "$work/Containerfile"
args_is "取れた時" ""
expect "--build-args で月の上限に断られたら、待たずに予備から取る" 0 2 "Data limit exceeded" "$limit" --build-args "$work/args.txt" "$work/Containerfile"
args_is "月の上限の時" "$ctx"
if [ "$(cat "$work/calls.txt")" != "pull --quiet $a
pull --quiet $m" ] || grep -qF '秒待って取り直す' "$work/out.txt"; then
  echo "NG: 月の上限の後に、待たずに予備から同じ digest を取っていない" >&2
  cat "$work/calls.txt" "$work/out.txt" >&2
  fail=1
fi
total=3 expect "--build-args で長さを使い切ったら、落ちる前に予備から取る" 0 4 "落ちる前に、同じ digest を $m から取る" "$eof
$eof
$eof" --build-args "$work/args.txt" "$work/Containerfile"
args_is "使い切った時" "$ctx"
total=3 expect "予備でも長さを使い切れば落ちる" 1 6 "::error::予備の $m も取れなかった" "$eof
$eof
$eof
$eof
$eof
$eof" --build-args "$work/args.txt" "$work/Containerfile"
expect "予備に digest の物が無ければ、予備が持っていないと分けて出し、すぐ落ちる" 1 2 "::error::予備の $m が、この digest を持っていない" "$limit
Error response from daemon: manifest unknown" --build-args "$work/args.txt" "$work/Containerfile"
expect "--build-args でも、1 秒に 1 回の上限の断りは、同じ置き場で待って取り直す" 0 2 "::warning::" "toomanyrequests: Rate exceeded" --build-args "$work/args.txt" "$work/Containerfile"
args_is "1 秒に 1 回の上限の時" ""
if [ "$(sort -u "$work/calls.txt")" != "pull --quiet $a" ]; then
  echo "NG: 1 秒に 1 回の上限の断りで、予備に替えた" >&2
  cat "$work/calls.txt" >&2
  fail=1
fi
expect "ECR Public の docker/library の外の image は、月の上限で断られても予備を持たずに落ちる" 1 1 "予備の置き場を使わない取り" "$limit" --build-args "$work/args.txt" "$work/upstream.env"
total=3 expect "ECR Public の docker/library の外の image は、予備を持たずに落ちる" 1 3 "予備の置き場を使わない取り" "$eof
$eof
$eof" --build-args "$work/args.txt" "$work/upstream.env"
# --build-args の無い取り（release で置いた image の取り直しなど）は、月の上限も今までどおり待って取り直す。
expect "--build-args が無ければ、月の上限も同じ置き場で取り直す" 0 2 "::warning::" "$limit" "$work/Containerfile"
expect "--build-args の file の名が無ければ断る" 2 0 "使い方" ok --build-args

if [ "$fail" -ne 0 ]; then
  echo "pull-image.sh の試験に落ちた" >&2
  exit 1
fi
echo "pull-image.sh の試験: 通った"
