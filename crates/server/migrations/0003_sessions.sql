-- 人のサインイン（段 4）。cookie には乱数の id だけを置き、表にはその SHA-256 の hash を持つ。
--
-- kind: login（サインイン前。OIDC の state と PKCE の verifier を持つ。10 分で切れる）・
--       active（サインインの後。sub・名・群・CSRF の token を持つ。8 時間で切れる）。
-- サインインの後は、サインイン前の行を消し、新しい id の active の行を置く（session fixation を防ぐ）。
-- 期限の切れた行は、server の照らし直しの回しが消す。
CREATE TABLE sessions (
    id_hash TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('login', 'active')),
    state TEXT,
    verifier TEXT,
    sub TEXT,
    name TEXT,
    groups TEXT,
    csrf TEXT,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    CHECK (kind = 'login' AND state IS NOT NULL AND verifier IS NOT NULL
        OR kind = 'active' AND sub IS NOT NULL AND name IS NOT NULL AND csrf IS NOT NULL)
) STRICT;

-- 期限の切れた行を消す。
CREATE INDEX sessions_expires_at ON sessions (expires_at);

-- 区分の画面が、その区分の付け外しの記録の新しい行を引く。
CREATE INDEX grant_log_object ON grant_log (object, id);
