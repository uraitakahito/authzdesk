-- 使い手の資格（authzdesk が出す鍵）。鍵そのものは持たず、SHA-256 の hash だけを持つ（authzdesk-core の credential）。
-- 出す・やめるのは登録の命令（段 3 の authzdesk key issue・key rotate）。判定の API は、やめていない鍵の hash だけを受ける。
CREATE TABLE credentials (
    id INTEGER PRIMARY KEY,
    app TEXT NOT NULL,
    key_hash TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    revoked_at TEXT
) STRICT;
