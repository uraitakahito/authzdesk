#!/usr/bin/env bash
# 公開する字（README・CHANGELOG・本の docs/src）と、画面や答えの字を持つ code（crates/*/src）に、
# 読む人の機械や、ある人の手元を前提にした言い方と、兄弟の画面でやめた呼び方が無いかを見る。
# authzdesk はだれの機械でも動かせる物として公開するので、「この Mac」のように 1 台を指す字や、ある人の home の path を書かない。
# 呼び方は、兄弟（castlist・callboard）の画面で決まった字にそろえる（callboard の ci/check-wording.sh と同じ決まり）:
# 鍵と値の組（labels）は「ラベル」（前の呼び方の「札」は書かない）。
# 見る形: 語の Mac（macOS は当てない）・/Users/<名>・札
# 1 つでも当たれば、file と行を出して exit 1。見る file を読めない時も exit 1（黙って通さない）。
# 使い方: ci/check-wording.sh [path…]（既定は README.md・CHANGELOG.md・docs/src・crates/core/src・crates/server/src・crates/cli/src）
# crate を足す時は、その src も既定に足す。生成した crate は見ない。
set -euo pipefail

if [ "$#" -eq 0 ]; then
  root=$(cd "$(dirname "$0")/.." && pwd)
  set -- "$root/README.md" "$root/CHANGELOG.md" "$root/docs/src" "$root/crates/core/src" "$root/crates/server/src" "$root/crates/cli/src"
fi

# 見る path が 1 つでも無ければ止める（find の終了コードは process substitution の中で捨てられるので、先に見る）。
for p in "$@"; do
  [ -e "$p" ] || { echo "NG: 見る path が無い: $p" >&2; exit 1; }
done

# file の名に空白が在っても 1 つずつ渡るように、配列で持つ。
files=()
while IFS= read -r -d '' f; do
  files+=("$f")
done < <(find "$@" -type f -print0 | LC_ALL=C sort -z)
if [ "${#files[@]}" -eq 0 ]; then
  echo "NG: 見る file が無い: $*" >&2
  exit 1
fi

# grep の終了コード: 0 = 当たった・1 = 当たらない・2 以上 = 読めない file などの誤り。
status=0
grep -HnE '(^|[^A-Za-z])Mac([^A-Za-z]|$)|/Users/[A-Za-z]|札' "${files[@]}" >&2 || status=$?
if [ "$status" -eq 0 ]; then
  echo "NG: 公開する字に、1 台の機械やある人の手元を指す言い方か、前の呼び方（「札」）がある（上の行）。「authzdesk を動かす機械」「host」のように、どの機械でも通じる言い方にし、鍵と値の組は「ラベル」と書く" >&2
  exit 1
fi
if [ "$status" -ne 1 ]; then
  echo "NG: 見る file を読めなかった（grep の終了コード $status）" >&2
  exit 1
fi
echo "ok: 公開する字に、1 台の機械やある人の手元を指す言い方と、前の呼び方（「札」）は無い"
