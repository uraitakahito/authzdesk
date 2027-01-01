#!/usr/bin/env bash
# file に書いた image（<registry>/<名>@sha256:<digest>）を、先に手元（runner）に取る。取り損ねたら、取りだけをやり直す。
# 後の docker build は、取ってある物を使う。token-usage-view の ci/pull-image.sh（AI-123 のバージョン）を写した物（t-8z27）。直す時は、あちらとそろえる。
# 訳: registry（ECR Public など）との通信は、たまに切れる。2026-12-16 は、docker build が元の image の層を取る途中で
# 4 分止まり、DNS も引けずに落ちた（AI-90。その時の取り先は Docker Hub）。build ごとやり直すと、本物の落ちも 2 度流れて見えにくくなるので、やり直すのは取りだけ。
# digest で固めてあるので、取り直しても中身は変わらない。
#   - 1 回の取りは PULL_IMAGE_TRY_SECONDS 秒で切る（止まったまま待たない。ふつうは 10 秒ほど）。
#   - 待ちは PULL_IMAGE_WAIT 秒から倍ずつ、PULL_IMAGE_MAX_WAIT 秒まで延ばす。始めから PULL_IMAGE_TOTAL_SECONDS 秒たつまで
#     取り直す（数分続く不調を越えられる長さ。回数で切ると、DNS の誤りはすぐ返るので、数十秒で尽きる）。この長さは、初めの置き場の取りでは
#     1 度の打ちの image みなで分け合い（script の始めから数える）、予備の取りでは、予備に替えた時から数える。その終わりの 1 回も取れなければ落ちる
#     （--build-args の時の ECR Public の docker/library の image は、落ちる前に予備から取る。下）。
#   - 在らない image・digest・CPU の違い（書き違い）と、取った物が digest と違う時は、待っても直らないので、やり直さずに落ちる。
#   - login が断られた時（incorrect username or password・too many failed login attempts）も、やり直さずに落ちる。待っても直らず、続けて取りに行くと
#     断りが長引きうる（AI-92。Docker Hub が、runner の共用の login を断った）。unauthorized の字だけでは止めない。
#   - 1 秒に 1 回の上限の断り（toomanyrequests: Rate exceeded）は、待てば越えられるので取り直す。
# 予備の置き場（AI-123）: ECR Public は、login 無しの取りを送り元の IP ごとに月 500 GB までに限る（上げられない）。GitHub の runner は
# IP を共用するので、上限に届いた runner に当たると「toomanyrequests: Data limit exceeded」で断られ、同じ runner では待っても直らない
# （2026-12-26 に、この断りが 480 秒続いて落ちた）。--build-args <file> を付けた時は、ECR Public の docker/library/<名> の image を、
# この断りなら待たずに、ほかの落ちで長さを使い切ったら落ちる前に、同じ digest の予備 mirror.gcr.io/library/<名>（Google の、Docker Hub の
# 公式の image の写し）から取り、docker build に渡す旗（--build-context=<file の字>=docker-image://<予備>@<digest>）を <file> に書く。
#   - digest で取るので、中身は変わらない。Docker Hub を予備にしないのは、上の login の断りのため（AI-92）。docker/library の外の image は予備を持たない。
#   - 予備は写し（cache）なので、古い digest やまだ写していない digest を持たないことがある。予備に無い時は、書き違いと分けて出す。
#   - --build-args の無い時は、予備を使わない（取った物を build が使わないため）。
# やり直した時・予備に替えた時は warning を出す（通った回でも、起きたことが run の画面に残る）。
# 使い方: ci/pull-image.sh [--build-args <file>] <file>…（例: ci/pull-image.sh --build-args "$RUNNER_TEMP/base-image.args" Containerfile）
#   --build-args の file は、いつも作り直す（予備を使わなければ空）。docker build には、1 行を 1 つの引数として渡す:
#     mapfile -t base < "$RUNNER_TEMP/base-image.args"; docker build "${base[@]}" … -f Containerfile .
set -euo pipefail

args_file=
if [ "${1:-}" = --build-args ]; then
  if [ $# -lt 2 ]; then
    echo "使い方: ci/pull-image.sh [--build-args <file>] <file>…" >&2
    exit 2
  fi
  args_file=$2
  shift 2
fi
if [ $# -eq 0 ]; then
  echo "使い方: ci/pull-image.sh [--build-args <file>] <file>…" >&2
  exit 2
fi
try_seconds=${PULL_IMAGE_TRY_SECONDS:-120}
first_wait=${PULL_IMAGE_WAIT:-10}
max_wait=${PULL_IMAGE_MAX_WAIT:-60}
total_seconds=${PULL_IMAGE_TOTAL_SECONDS:-480}
ecr_library=public.ecr.aws/docker/library/
mirror_library=mirror.gcr.io/library/

# 取る前に、どの file にも image が在るかを見る（黙って 0 個を取って通らない）。注の行は読まない。
refs=()
for file in "$@"; do
  found=$(sed '/^[[:space:]]*#/d' "$file" | grep -oE '[a-z0-9.-]+\.[a-z]+/[A-Za-z0-9._/:-]+@sha256:[0-9a-f]{64}') || {
    echo "NG: $file に、digest の付いた image が無い" >&2
    exit 1
  }
  while IFS= read -r ref; do refs+=("$ref"); done <<<"$found"
done

[ -z "$args_file" ] || : >"$args_file"
# 長さは、時計（date +%s）で数える。bash の SECONDS でなく date で読むのは、試験（ci/test-pull-image.sh）が偽の date と sleep で
# 時計を作り物にし、取りの回数を load の高さに依らずに決めるため（本物の時計で数えると、load が高い時に偽の docker を起こす手間が
# 長さを食い、取りの回数が減って試験が揺れた）。
now() { date +%s; }
started=$(now)
log=$(mktemp)
trap 'rm -f "$log"' EXIT

# 1 つの置き場から取る（$2 は、予備なら mirror。$3 は長さを数え始めた時刻（date +%s））。
# 0 = 取れた・3 = 月の上限で断られた・4 = 長さを使い切っても取れなかった。
# login の断りと書き違いは、その場で落ちる。
pull() {
  local src=$1 kind=$2 start=$3 wait=$first_wait last=false code why left spent
  while true; do
    code=0
    timeout -k 5 "$try_seconds" docker pull --quiet "$src" >"$log" 2>&1 || code=$?
    [ "$code" -ne 0 ] || return 0
    cat "$log" >&2
    if grep -qiE 'incorrect username or password|too many failed login attempts' "$log"; then
      echo "::error::$src の registry が login を断った（待っても直らず、続けて取りに行くと断りが長引きうるので、やり直さない）"
      exit 1
    fi
    if grep -qiE 'manifest unknown|no matching manifest|not found|denied|repository does not exist|invalid reference|(manifest|layer|config) verification failed|unexpected commit digest' "$log"; then
      if [ "$kind" = mirror ]; then
        echo "::error::予備の $src が、この digest を持っていないか、digest と違う（予備は写しなので、古い digest やまだ写していない digest を持たないことがある。元の image を替えた時は docs/src/development.md の「道具」の確かめをする）"
        exit 1
      fi
      echo "::error::$src が registry に無いか、取る許しが無いか、digest と違う（名か digest の書き違いなど。やり直さない）"
      exit 1
    fi
    if [ -n "$args_file" ] && grep -qiE 'data limit exceeded' "$log"; then
      return 3
    fi
    why="誤りが返った"
    # 124 は timeout が切った印。TERM で終わらず KILL で切った時は 137。
    case "$code" in 124 | 137) why="${try_seconds} 秒で終わらないので切った" ;; esac
    spent=$(($(now) - start))
    left=$((total_seconds - spent))
    # 長さの終わりまで待った後の回（下の last）なら、時計を読み直さずに終える。終わりの回は長さのちょうど境に来るので、
    # 1 秒刻みの壁の時計で決めると、時計が少しでも戻る・遅れて読めると「まだ残りがある」と出て、取りが 1 回増える
    # （token-usage-view の AI-123 の review-11 の container で、試験が 1 度落ちた訳。待ちの後の「始めから」が 3 秒でなく 2 秒と出た）。
    if $last || [ "$left" -le 0 ]; then
      echo "::warning::$src を取れないまま ${spent} 秒たった（終わりの回は、${why}）"
      return 4
    fi
    [ "$wait" -le "$max_wait" ] || wait=$max_wait
    if [ "$wait" -ge "$left" ]; then
      wait=$left
      last=true
    fi
    echo "::warning::$src を取り損ねた（${why}。始めから ${spent} 秒）。${wait} 秒待って取り直す"
    sleep "$wait"
    wait=$((wait * 2))
  done
}

for ref in "${refs[@]}"; do
  code=0
  pull "$ref" "" "$started" || code=$?
  if [ "$code" -eq 0 ]; then
    echo "取った: $ref"
    continue
  fi
  # code は 3（月の上限。--build-args の時だけ）か 4（長さを使い切った）だけが来る。
  if [ -z "$args_file" ] || [ "${ref#"$ecr_library"}" = "$ref" ]; then
    echo "::error::$ref を取れなかった（予備の置き場を使わない取り）"
    exit 1
  fi
  name=${ref#"$ecr_library"}
  digest=${name##*@}
  name=${name%@*}
  name=${name%%:*}
  mirror="${mirror_library}${name}@${digest}"
  case "$code" in
    3) echo "::warning::$ref を、ECR Public が送り元の IP の月の上限（Data limit exceeded）で断った。同じ digest を $mirror から取る" ;;
    *) echo "::warning::$ref を ECR Public から取れなかった。落ちる前に、同じ digest を $mirror から取る" ;;
  esac
  code=0
  pull "$mirror" mirror "$(now)" || code=$?
  if [ "$code" -ne 0 ]; then
    echo "::error::予備の $mirror も取れなかった"
    exit 1
  fi
  echo "取った: ${mirror}（${ref} の代わり）"
  echo "--build-context=${ref}=docker-image://${mirror}" >>"$args_file"
done
