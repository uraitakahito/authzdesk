#!/usr/bin/env bash
# 字の見張り（ci/check-wording.sh）が、悪い例を「当たった」訳で落とすかを見る（当てなければ落とす）。
# 終了コードだけでなく、当たった file と行と NG の行が stderr に出ることまで見る（script が壊れて落ちただけ、を通さない）。
# 空白を含む folder に置いた file も当てること（file の名を 1 つずつ渡せているか）も見る。
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

fail() {
  echo "NG: $*" >&2
  exit 1
}

# 悪い例 1 つ: exit 1 で、stderr に「<file>:<行>:」と「NG: 公開する字に」が出る。
expect_hit() {
  local file=$1 err status=0
  err=$("$here/check-wording.sh" "$file" 2>&1 >/dev/null) || status=$?
  [ "$status" -eq 1 ] || fail "$file: exit 1 でない（${status}）"
  printf '%s\n' "$err" | grep -qF "$file:3:" || fail "$file: 当たった file と行が出ない: $err"
  printf '%s\n' "$err" | grep -q '^NG: 公開する字に' || fail "$file: NG の行が出ない: $err"
}

for name in bad-wording bad-home bad-label bad-machine-run bad-machine-this bad-machine-same bad-machine-load; do
  expect_hit "$here/testdata/$name.md"
done

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/with space"
cp "$here/testdata/bad-wording.md" "$tmp/with space/bad.md"
expect_hit "$tmp/with space/bad.md"

# 当たらない file は exit 0。
printf '# 見張りの試し\n\nmacOS でも動く。ラベルで絞り込む。\n' > "$tmp/good.md"
"$here/check-wording.sh" "$tmp/good.md" >/dev/null 2>&1 || fail "当たらない file で落ちた"

# コンピューターを指さない「機械」（OAuth の機械の token・機械的に）は当てない（t-3xtr）。
printf '# 見張りの試し\n\n機械の token（sub が client_id）を断る。機械的に書き出す。\n' > "$tmp/machine-ok.md"
"$here/check-wording.sh" "$tmp/machine-ok.md" >/dev/null 2>&1 || fail "コンピューターを指さない「機械」で落ちた"

# CHANGELOG.md の「機械」は当てない（出したバージョンの記録）。
mkdir "$tmp/log"
printf '# 変えたこと\n\nauthzdesk を動かす機械の外からの要求を断るバージョン。\n' > "$tmp/log/CHANGELOG.md"
"$here/check-wording.sh" "$tmp/log/CHANGELOG.md" >/dev/null 2>&1 || fail "CHANGELOG.md の「機械」で落ちた"

# 見る file が無ければ exit 1。
status=0
"$here/check-wording.sh" "$tmp/nothing-here" >/dev/null 2>&1 || status=$?
[ "$status" -eq 1 ] || fail "見る file が無いのに exit 1 でない（${status}）"

# 見る path の 1 つが無ければ、ほかが在っても exit 1。
status=0
"$here/check-wording.sh" "$tmp/good.md" "$tmp/nothing-here" >/dev/null 2>&1 || status=$?
[ "$status" -eq 1 ] || fail "無い path が混ざっているのに exit 1 でない（${status}）"

echo "ok: 字の見張りは、悪い例 7 つと空白のある path を当て、当たらない file・コンピューターを指さない「機械」・CHANGELOG.md の「機械」を通し、無い path を断る"
