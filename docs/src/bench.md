# 速さの測り

authzdesk は判定のたびに OpenFGA に訊き、答えを覚えない（R1）。だから、判定の速さの上限は OpenFGA で決まる。速さは 2 か所で測る:

1. **OpenFGA の天井**（段 1c）: authzdesk を通さず、OpenFGA の check だけ。手順は `bench/ceiling.sh`。
2. **authzdesk の通し**（段 6）: authzdesk の `/api/check` と、使い手から見た往復。手順は `bench/through.sh`。

どちらも CI では測らない（共有の runner では数が揺れる）。測った数は、版ごとにこのページに足す。

## 目当て

**並び 50・1,000 件/秒・使い手から見た p99 20 ms 以下**（目当て ⑩。2026-11-29 に Product Manager が決めた。AUTHZ-2 の confirm-1）。

初めの目当て（並び 200・1 万件/秒・p99 5 ms）は、段 1c で OpenFGA だけでも届かなかった（下の数）。そこで、R2（答えを覚える）は入れずに R1 のまま、目当てを下げた。最初の使い手（Web Capture の例外の画面）は、人の操作ごとに数件を訊くだけなので、この目当てで足りる。1 秒に数千件を訊く使い手が来たら、その時に測り直す。段 6 で、authzdesk を通した数をこの目当てで確かめる。

## OpenFGA の天井を測る

```sh
bench/ceiling.sh <結果を置く folder>
```

- 使い捨ての container（名は `authzdesk-bench-*`・network `authzdesk-bench`）で、Postgres 17 と OpenFGA v1.10.2 を起こす。共有の環境（`authzdesk.box` など）には当てない。終わったら消す。
- 組 100・区分 1,000・関係の組 9,300 を書く（`bench/seed.py`）。check の本文 2 万行で鍵を散らし、許すと許さないを混ぜる。一貫は authzdesk が使う `HIGHER_CONSISTENCY`。
- 同じ network の Linux の container から、oha（版と digest を固める）で OpenFGA の check を直に投げる（host の中継を通さない）。並び 1・50・200 と、目当ての形（並び 50・1,000 件/秒を一定に）と、1,000・5,000・10,000 件/秒を一定に（並び 200）。1 回 20 秒。
- container の `-c`・`-m` は環境変数で替えられる（既定は OpenFGA・Postgres・oha とも 4 CPU・1 GB）。結果の `summary.txt` の頭に、大きさと、使った image の digest と oha の版が出る。回ごとの行に、その回の始めと終わりの load average が出る。数は、そのとき同じ機械で動いていたほかの仕事に左右されるので、load average と一緒に読む。
- 200 でない答えか、つなぎの誤り（時間切れ・切られた）が混ざった回は `INVALID` と出る（数えない）。関係の組を 9,300 みな書けなかった時・待ちが尽きた時は、測らずに止まる。
- 前の回の残り（`authzdesk-bench-*` の container か network）が在ると、消さずに止まる。自分の残りなら、名を書いて消してから流し直す。
- 要る物: Apple の container・`fga`（OpenFGA の CLI）・`python3`・`curl`・`gh`。口は seed に `127.0.0.1:18851` を使う（`HOST_PORT` で替えられる）。作業の folder は `/private/tmp/authzdesk-bench`。

OpenFGA の形は、試した中で一番速かった物（問いごとの log を止め、DB の接続を 100 に。下の t1）にしてある。**段 5 で起こす OpenFGA も、この形にする**（段 6 の数を、この天井と比べるため。metrics を切るかは、見張りと照らして段 5 で決める）。

## 測った数（段 1c・2026-11-29）

10 CPU の機械で、ほかの仕事（dev の stack・browser など）も動いていた。load average は、手で控えた所だけを書いた（— は控えていない）。OpenFGA・Postgres・oha は、みな `-c 4 -m 1G`（t2 だけ OpenFGA を `-c 8 -m 2G`）。

t1〜t5 は、`bench/ceiling.sh` を書く前に、同じ形（同じ image・data・本文・oha の旗）を手で打って取った。t6 は `bench/ceiling.sh` で取った。t1 の形（script の既定）は、段 6 の前の空いた時に、script で取り直して足す。

| 回 | OpenFGA の形 | 並び 1 | 並び 50 | 並び 200 | 1 万件/秒を一定に | load average |
|---|---|---|---|---|---|---|
| base | 既定（問いごとに log） | 1,208/秒・p99 2.2 ms | 5,823/秒・p99 25 ms | 7,640/秒・p99 78 ms | 7,099/秒・p99 5.8 秒 | — |
| t1 | log を warn・DB の接続 100 | 1,268/秒・p99 3.3 ms | 9,157/秒・p99 16 ms | 8,105/秒・p99 59 ms | 8,413/秒・p99 3.2 秒 | — |
| t2 | t1 ＋ CPU 8・memory 2G | — | 5,223/秒・p99 25 ms | 8,045/秒・p99 63 ms | 6,680/秒・p99 6.6 秒 | 終わり 36 |
| t3 | t1 を 2 台に配る | — | 5,809/秒・p99 24 ms | 3,873/秒・p99 135 ms | 7,198/秒・p99 5.6 秒 | 36 → 39 |
| t4 | datastore を SQLite に | 1,449/秒・p99 1.8 ms | 1,638/秒・p99 249 ms | 1,827/秒・p99 382 ms | 1,991/秒・p99 15.9 秒 | 終わり 8 |
| t5 | t1 をもう 1 度 | 1,046/秒・p99 3.8 ms | 9,483/秒・p99 15 ms | 8,648/秒・p99 55 ms | 7,151/秒・p99 5.7 秒 | 7 → 9 |
| t6 | t1 を `bench/ceiling.sh` で（機械がひどく混んだ時。load average 48→94） | 420/秒・p99 6.9 ms | 3,334/秒・p99 49 ms | 2,671/秒・p99 185 ms | 2,348/秒・p99 15 秒 | 48 → 94 |

t5 で一定の数を下げると、1,000 件/秒は p99 7.1 ms（p50 1.1 ms）、5,000 件/秒は p99 25 ms（p50 1.2 ms）。

- OpenFGA が受けられるのは、1 秒に 9,500 件ほど。1 万件/秒を一定に投げると待ちが積もる。
- 一番重いのは OpenFGA で、CPU 4 を使い切っていた（Postgres は 2.4 CPU ほど）。CPU を 8 にしても、2 台に配っても速くならなかった。この機械では、CPU を足してもほかの仕事と取り合いになる。
- SQLite は、Postgres の 5 分の 1 ほどに遅い。
- 機械が混むと、数は大きく落ちる。t6 は、ほかの仕事（別の課題の container が CPU 4 を使い切り、Rust の build も並んでいた）と重なり、1,000 件/秒でも p99 80 ms だった（t5 は 7.1 ms）。目当てを確かめる測り（段 6）は、機械が空いている時に、load average と一緒に取る。

## authzdesk の通しを測る（段 6）

```sh
bench/through.sh <結果を置く folder>
```

- **TPM と決めた空いた時に流す**（ほかの課題の container・build と重ねない）。数は同じ機械のほかの仕事に大きく左右される（上の t6）。回ごとの load average が `summary.txt` に残るので、数と一緒に読む。
- 使い捨ての container（名は `authzdesk-bench-*`・network `authzdesk-bench`・volume `authzdesk-bench-appdata`）で、Postgres 17 と OpenFGA v1.10.2（天井の測りと同じ形と旗）と、release の authzdesk の image（`ghcr.io/uraitakahito/authzdesk:v0.1.0` を digest で取る。手元では作らない）を起こす。共有の環境には当てない。終わったら container と volume と network を消す。
- OpenFGA には天井の測りと同じ data（組 100・区分 1,000・関係の組 9,300）を書く。authzdesk には、使い手 `webcapture`（`--subjects people`）と、その鍵だけを登録する（判定の API が要るのは資格だけで、区分の使い手は名の頭で決まる）。鍵は回ごとに使い捨ての DB で出し、作業の folder の file（`600`）にだけ置く（画面にも `summary.txt` にも出さない）。サインインの設定は渡さない（画面は出さない）。
- 本文は `/api/check` の形（`{"subject":"user:idp/…","relation":"can_view|can_edit|can_manage","area":"webcapture/t###/a#"}`）で 2 万行。問いの並びは天井の測りと同じ（`bench/seed.py --through`）。
- 2 つの組で、同じ回を流す（並び 1・50・200、目当ての形（並び 50・1,000 件/秒を一定に）、1,000・5,000・10,000 件/秒を一定に（並び 200）。1 回 20 秒）:
  - **②**（`net-*`）: 同じ network の Linux の container の oha から、authzdesk の container に直に投げる（host の中継を通さない。`Host: 127.0.0.1` を付ける）。同じ条件で取った天井の数と比べれば、authzdesk が足した分の見当になる（下の「読み方」）。
  - **③**（`host-*`）: host の oha（macOS の物。版と digest を固める）から `127.0.0.1:18857` に投げる。使い手から見た往復（目当て ⑩ はこれで決める）。
- 最後に、目当て ⑩ を ③ の `host-q1000c50` で決めて `PASS` か `FAIL` を出す（990 件/秒以上・答えがみな 200・つなぎの誤りが無い・p99 20 ms 以下。`FAIL` の時も数を出す）。
- `INVALID` の決まり・前の回の残りで止まること・`-c`・`-m` を環境変数で替えられること（authzdesk は `APP_CPUS`・`APP_MEM`。既定 4 CPU・1 GB）は、天井の測りと同じ。口は host の `127.0.0.1` の 18851（OpenFGA。seed に使う）と 18857（authzdesk）。

### 測った数（段 6）

2026-11-29 09:07〜09:12（JST）。TPM 担当が、ほかの課題の container の試験・build・e2e を止めた窓（dev の stack と共有の環境は動いたまま）。authzdesk は v0.1.0 の image（digest `sha256:ac06a7ae…a4652b`）。OpenFGA・Postgres・authzdesk・oha の container は、みな `-c 4 -m 1G`。10 CPU の機械。始めた時の load average 5.63、終えた時 14.43（測りの container 自身の分を含む）。

**目当て ⑩: PASS**（③ `host-q1000c50`: 1,000 件/秒・p99 4.49 ms・p50 1.55 ms・みな 200・誤り無し）。

| 回 | ② 同じ network から | ③ host から（使い手から見た往復） |
|---|---|---|
| 並び 1 | 299/秒・p99 6.4 ms | 256/秒・p99 17.2 ms |
| 並び 50 | 8,366/秒・p99 12.9 ms | 6,470/秒・p99 20.5 ms |
| 並び 200 | 7,855/秒・p99 51 ms | INVALID（7,069/秒・つなぎの誤り 約 6,800） |
| **並び 50・1,000 件/秒（目当ての形）** | 1,000/秒・p99 13.2 ms | **1,000/秒・p99 4.49 ms** |
| 並び 200・1,000 件/秒 | 1,000/秒・p99 7.3 ms | 1,000/秒・p99 1,084 ms |
| 並び 200・5,000 件/秒 | 4,999/秒・p99 46 ms | 4,999/秒・p99 101 ms |
| 並び 200・10,000 件/秒 | 6,133/秒・p99 7.5 秒 | INVALID（6,746/秒・つなぎの誤り 約 110） |

- 回ごとの load average は、測りの途中で 12〜17 まで上がった（②の並び 200 から）。③ の数は、その上がった中で取れた。
- **並び 200 を host から投げると、Apple の container の publish した口（`127.0.0.1:18857`）で、接続を切られる誤り（`Connection reset by peer` など）が出る**。② の同じ並びでは出ないので、authzdesk でなく、host の口の中継の限りと見る。今の使い手（capture-ledger）の並びは数件で、目当ても並び 50 なので届かない。並びの多い使い手を host から足す時は、ここを測り直す。
- ③ の並び 200・1,000 件/秒で p99 が 1 秒を越えた（p50 は 1.6 ms）。同じ形の ② は 7.3 ms なので、これも host の口の中継で、待たされた接続が少しあった形と見る（並び 200 の時だけ。目当ての並び 50 では 4.5 ms）。
- **読み方の限り**: ② と ③ は、それぞれ別の container・別の道具（Linux の oha と macOS の oha）で投げ、同じ回でも load average が違う時に取れた。だから、② と ③ の差を「host の中継の分」とは読めない（目当ての形では、③ の p99 4.5 ms が ② の 13.2 ms より速い）。同じく、② の並び 50 の 8,366 件/秒と、段 1c の天井（t5 の 9,483 件/秒）は、別の日の別の load の数なので、その比から authzdesk の手間の割合は言えない。天井を同じ窓で script で取り直す約束（上の「OpenFGA の天井を測る」）は、まだ済んでいない。次に測る時は、同じ窓で ceiling.sh と through.sh を続けて流して比べる。
- 目当て ⑩ の判定は、この限りに依らない（③ の目当ての形で、p99 4.5 ms が 20 ms の内。② の同じ形も 13.2 ms で内）。
