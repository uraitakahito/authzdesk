-- 登録（使い手・組・区分）と、付け外しの記録。
--
-- 使い手の主体の種類: people（人だけ。Web Capture など）・actors（castlist のアクターの役割も。roster の兄弟の柵）。
CREATE TABLE apps (
    name TEXT PRIMARY KEY,
    subjects TEXT NOT NULL CHECK (subjects IN ('people', 'actors')),
    created_at TEXT NOT NULL
) STRICT;

-- 組（name は <使い手>/<組>）。groups は IdP の群（idp:<群>。, で区切る。段 4 の画面が人を選ぶ所）。
CREATE TABLE tenants (
    name TEXT PRIMARY KEY,
    app TEXT NOT NULL REFERENCES apps (name),
    groups TEXT NOT NULL,
    created_at TEXT NOT NULL
) STRICT;

-- 区分（name は <使い手>/<組>/<区分>）。
CREATE TABLE areas (
    name TEXT PRIMARY KEY,
    tenant TEXT NOT NULL REFERENCES tenants (name),
    created_at TEXT NOT NULL
) STRICT;

-- 付け外しの記録（誰が・誰に・何を・いつ）。行は消さない。
-- state: pending（未。OpenFGA に書く前に置く）→ done（済み）・unchanged（変化無し）・abandoned（やめた: 照らしで、書けていなかったと分かった）。
CREATE TABLE grant_log (
    id INTEGER PRIMARY KEY,
    at TEXT NOT NULL,
    by TEXT NOT NULL,
    op TEXT NOT NULL CHECK (op IN ('grant', 'revoke')),
    subject TEXT NOT NULL,
    relation TEXT NOT NULL,
    object TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'done', 'unchanged', 'abandoned')),
    settled_at TEXT,
    note TEXT
) STRICT;

-- 同じ tuple への付け外しは 1 本ずつ（server も命令も、この index 1 つで）。
CREATE UNIQUE INDEX grant_log_one_pending ON grant_log (subject, relation, object) WHERE state = 'pending';
-- 照らし直しが「未」を古い順に引く。
CREATE INDEX grant_log_pending_at ON grant_log (at) WHERE state = 'pending';
