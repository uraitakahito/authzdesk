#!/usr/bin/env bash
# ci/gen.sh --diff の試験: 定義を壊す形に変えると exit 1 になり、変えなければ通るか、を見る（AI-70）。
# 壊す変わりは 3 つ: 必須の項目を足す・項目の型を替える・操作を外す。それぞれ smithy diff の事の名（AddedRequiredMember など）が出るかも見る。
# repo を一時の folder に clone し（release の tag も付いてくる）、今の ci/gen.sh と model/ を写してから、定義を書き替えて流す。
# repo の中の物は変えない。Smithy の CLI と jar は ci/gen.sh の cache を使う（CI では job model の cache）。
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# repo ごとに違う所: 書き替える定義の file と、壊す変わり 3 つの書き替え（perl の s///。1 つ目に当たった所だけ替える）。
model=model/model/authzdesk.smithy
add_required='s/(\noperation Check \{\n    input := with \[CheckItem\] \{)\}/$1\n        \@required\n        addedForTest: String\n    }/'
change_type='s/(\n        status): String\n/$1: Integer\n/'
remove_operation='s/(\n    operations: \[\n        GetHealth\n)        \w+\n/$1/'

ng() {
  echo "NG: $*" >&2
  exit 1
}

# 試すたびに、今の repo の写しを作り直す。
fresh() {
  rm -rf "$work/repo"
  git clone --quiet "$root" "$work/repo"
  rm -rf "$work/repo/model"
  (cd "$root" && tar -c --exclude model/build ci/gen.sh model) | tar -x -C "$work/repo"
}

# 定義を perl の置き換え（1 つ）で書き替える。当たらなければ試験の誤り。
edit() {
  cp "$work/repo/$model" "$work/before"
  perl -0pi -e "$1" "$work/repo/$model"
  ! cmp -s "$work/before" "$work/repo/$model" || ng "試験の書き替えが定義に当たらない: $1"
}

# 名: 書き替え（空なら書き替えない）: 待つ終わりのコード: 出るはずの事の名
run_case() {
  local name=$1 subst=$2 want=$3 event=$4 code
  fresh
  [ -z "$subst" ] || edit "$subst"
  set +e
  "$work/repo/ci/gen.sh" --diff >"$work/out" 2>&1
  code=$?
  set -e
  if [ "$code" != "$want" ] || { [ -n "$event" ] && ! grep -q -- "$event" "$work/out"; }; then
    cat "$work/out" >&2
    ng "ci/gen.sh --diff が「${name}」を見分けなかった（終わりのコード ${code}。${want} のはず${event:+。$event が出るはず}）"
  fi
  echo "ok: ${name}（終わりのコード ${code}）"
}

run_case "定義を変えない" "" 0 ""
run_case "必須の項目を足す" "$add_required" 1 AddedRequiredMember
run_case "項目の型を替える" "$change_type" 1 ChangedMemberTarget
run_case "操作を外す" "$remove_operation" 1 RemovedOperationBinding
echo "ci/gen.sh --diff は、壊す変わり 3 つを止め、変えない定義を通した"
