//! 置き場（SQLite）。使い手の資格・登録（使い手・組・区分）・付け外しの記録を持つ（表は `migrations/`）。
//!
//! sqlx の async の pool で読み書きする（tokio の糸を塞がない）。資格は覚えず、問いのたびに引く
//! （やめた鍵は、次の要求から 401 になる）。
use std::str::FromStr;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

/// 接続を待つ時間の上限。
const ACQUIRE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

/// 置き場。
#[derive(Clone, Debug)]
pub struct Db {
    pool: SqlitePool,
}

impl Db {
    /// file を開き（無ければ作り）、表を今の形に移す。`path` が `:memory:` なら memory の上（試験）。
    pub async fn open(path: &str) -> Result<Self, sqlx::Error> {
        let options = if path == ":memory:" {
            SqliteConnectOptions::from_str("sqlite::memory:")?
        } else {
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
        };
        // 接続を待つのは短く（要求ごとの締め切りの内に収める。締め切りは資格の層がさらに掛ける）。
        let pool = SqlitePoolOptions::new().acquire_timeout(ACQUIRE_TIMEOUT);
        let pool = if path == ":memory:" {
            // memory の上の DB は接続ごとに別で、接続を閉じると消える。接続を 1 本にし、閉じない（試験と手元の試しだけ）。
            pool.max_connections(1)
                .min_connections(1)
                .idle_timeout(None)
                .max_lifetime(None)
        } else {
            pool.max_connections(8)
        }
        .connect_with(options)
        .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// 鍵の hash から、やめていない資格の使い手を引く。無ければ None。
    pub async fn app_for_key_hash(&self, key_hash: &str) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT app FROM credentials WHERE key_hash = ? AND revoked_at IS NULL")
            .bind(key_hash)
            .fetch_optional(&self.pool)
            .await
    }

    /// 接続を 1 本握る（試験が、表を引けない形を作るため）。
    #[doc(hidden)]
    pub async fn hold(&self) -> sqlx::pool::PoolConnection<sqlx::Sqlite> {
        self.pool.acquire().await.expect("接続を取る")
    }

    /// 資格を足す（鍵の hash と使い手）。段 3 の `authzdesk key issue` と、試験が使う。
    pub async fn add_credential(&self, app: &str, key_hash: &str) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT INTO credentials (app, key_hash, created_at) VALUES (?, ?, ?)")
            .bind(app)
            .bind(key_hash)
            .bind(now())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// 資格をやめる（次の要求から 401）。やめた資格が在れば true。
    pub async fn revoke_credential(&self, key_hash: &str) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE credentials SET revoked_at = ? WHERE key_hash = ? AND revoked_at IS NULL",
        )
        .bind(now())
        .bind(key_hash)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }
}

/// 付け外しの記録の行。
#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct LogRow {
    pub id: i64,
    pub at: String,
    pub by: String,
    pub op: String,
    pub subject: String,
    pub relation: String,
    pub object: String,
    pub state: String,
    pub settled_at: Option<String>,
    pub note: Option<String>,
}

/// 「未」を置けなかった訳。
#[derive(Debug)]
pub enum PendingError {
    /// 同じ tuple の付け外しが途中（「未」の行が在る）。
    Busy,
    Db(sqlx::Error),
}

impl Db {
    /// 使い手の主体の種類（`people`・`actors`）。登録が無ければ None。
    pub async fn app_subjects(&self, app: &str) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT subjects FROM apps WHERE name = ?")
            .bind(app)
            .fetch_optional(&self.pool)
            .await
    }

    /// 使い手を足す。もう在れば、主体の種類を返す（足さない）。
    pub async fn add_app(&self, app: &str, subjects: &str) -> Result<Option<String>, sqlx::Error> {
        if let Some(have) = self.app_subjects(app).await? {
            return Ok(Some(have));
        }
        sqlx::query("INSERT INTO apps (name, subjects, created_at) VALUES (?, ?, ?)")
            .bind(app)
            .bind(subjects)
            .bind(now())
            .execute(&self.pool)
            .await?;
        Ok(None)
    }

    /// 組の IdP の群（`,` で区切った字）。登録が無ければ None。
    pub async fn tenant_groups(&self, tenant: &str) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT groups FROM tenants WHERE name = ?")
            .bind(tenant)
            .fetch_optional(&self.pool)
            .await
    }

    /// 組を足す（もう在れば足さず、在った群を返す）。
    pub async fn add_tenant(
        &self,
        tenant: &str,
        app: &str,
        groups: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        if let Some(have) = self.tenant_groups(tenant).await? {
            return Ok(Some(have));
        }
        sqlx::query("INSERT INTO tenants (name, app, groups, created_at) VALUES (?, ?, ?, ?)")
            .bind(tenant)
            .bind(app)
            .bind(groups)
            .bind(now())
            .execute(&self.pool)
            .await?;
        Ok(None)
    }

    /// 区分が登録してあるか。
    pub async fn area_exists(&self, area: &str) -> Result<bool, sqlx::Error> {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM areas WHERE name = ?")
            .bind(area)
            .fetch_one(&self.pool)
            .await?;
        Ok(n > 0)
    }

    /// 区分を足す（もう在れば false）。
    pub async fn add_area(&self, area: &str, tenant: &str) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "INSERT INTO areas (name, tenant, created_at) VALUES (?, ?, ?) ON CONFLICT (name) DO NOTHING",
        )
        .bind(area)
        .bind(tenant)
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// 使い手の資格の一覧（番号・作った時刻・やめた時刻）。
    pub async fn credentials(
        &self,
        app: &str,
    ) -> Result<Vec<(i64, String, Option<String>)>, sqlx::Error> {
        sqlx::query_as(
            "SELECT id, created_at, revoked_at FROM credentials WHERE app = ? ORDER BY id",
        )
        .bind(app)
        .fetch_all(&self.pool)
        .await
    }

    /// 番号で資格をやめる。やめた資格が在れば true。
    pub async fn revoke_credential_id(&self, id: i64) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE credentials SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
        )
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// 付け外しの「未」の行を置く（OpenFGA に書く前。transaction の中で OpenFGA を呼ばない）。
    /// 同じ tuple の「未」が在れば [`PendingError::Busy`]（「未」の部分の一意の index）。
    pub async fn insert_pending(
        &self,
        by: &str,
        op: &str,
        subject: &str,
        relation: &str,
        object: &str,
    ) -> Result<i64, PendingError> {
        sqlx::query_scalar(
            "INSERT INTO grant_log (at, by, op, subject, relation, object, state) \
             VALUES (?, ?, ?, ?, ?, ?, 'pending') RETURNING id",
        )
        .bind(now())
        .bind(by)
        .bind(op)
        .bind(subject)
        .bind(relation)
        .bind(object)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.is_unique_violation() => PendingError::Busy,
            _ => PendingError::Db(e),
        })
    }

    /// 「未」の行を決める（まだ「未」の時だけ）。替えたら true（false なら、照らしが先に決めた）。
    pub async fn settle(
        &self,
        id: i64,
        state: &str,
        note: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE grant_log SET state = ?, settled_at = ?, note = ? WHERE id = ? AND state = 'pending'",
        )
        .bind(state)
        .bind(now())
        .bind(note)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// 照らしが先に決めた行を、OpenFGA と合う方に直す（訳を note に残す）。
    pub async fn correct(&self, id: i64, state: &str, note: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE grant_log SET state = ?, settled_at = ?, note = ? WHERE id = ?")
            .bind(state)
            .bind(now())
            .bind(note)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// `older_than` までに置いた「未」の行（古い順）。
    pub async fn stale_pending(&self, older_than: &str) -> Result<Vec<LogRow>, sqlx::Error> {
        sqlx::query_as(
            "SELECT * FROM grant_log WHERE state = 'pending' AND at <= ? ORDER BY at, id",
        )
        .bind(older_than)
        .fetch_all(&self.pool)
        .await
    }

    /// 記録の行（新しい順）。
    pub async fn log(&self, limit: i64) -> Result<Vec<LogRow>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM grant_log ORDER BY id DESC LIMIT ?")
            .bind(limit)
            .fetch_all(&self.pool)
            .await
    }

    /// 1 行を引く。
    pub async fn log_row(&self, id: i64) -> Result<Option<LogRow>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM grant_log WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
    }
}

/// 人の session の行（表 `sessions`）。サインイン前（`login`）は state と verifier、サインインの後（`active`）は
/// sub・名・群・CSRF の token を持つ。
#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct SessionRow {
    pub kind: String,
    pub state: Option<String>,
    pub verifier: Option<String>,
    pub sub: Option<String>,
    pub name: Option<String>,
    pub groups: Option<String>,
    pub csrf: Option<String>,
    pub expires_at: String,
}

impl Db {
    /// 登録した区分の名をみな（名の順）。
    pub async fn areas(&self) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT name FROM areas ORDER BY name")
            .fetch_all(&self.pool)
            .await
    }

    /// 区分の組（登録が無ければ None）。
    pub async fn area_tenant(&self, area: &str) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT tenant FROM areas WHERE name = ?")
            .bind(area)
            .fetch_optional(&self.pool)
            .await
    }

    /// 物（`area:…`）の付け外しの記録（新しい順に `limit` 行まで）。
    pub async fn log_for_object(
        &self,
        object: &str,
        limit: i64,
    ) -> Result<Vec<LogRow>, sqlx::Error> {
        sqlx::query_as("SELECT * FROM grant_log WHERE object = ? ORDER BY id DESC LIMIT ?")
            .bind(object)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
    }

    /// サインイン前の行を置く（id は hash で持つ）。
    pub async fn put_login(
        &self,
        id_hash: &str,
        state: &str,
        verifier: &str,
        expires_at: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO sessions (id_hash, kind, state, verifier, created_at, expires_at) \
             VALUES (?, 'login', ?, ?, ?, ?)",
        )
        .bind(id_hash)
        .bind(state)
        .bind(verifier)
        .bind(now())
        .bind(expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// state の合うサインイン前の行を引いて消す（切れていない物だけを返す。1 度だけ使える）。
    /// state の違う戻り（よその頁が連れてきた物）では消さない（本物の IdP の戻りが通るように）。
    pub async fn take_login(
        &self,
        id_hash: &str,
        state: &str,
    ) -> Result<Option<SessionRow>, sqlx::Error> {
        let row: Option<SessionRow> = sqlx::query_as(
            "DELETE FROM sessions WHERE id_hash = ? AND kind = 'login' AND state = ? \
             RETURNING kind, state, verifier, sub, name, groups, csrf, expires_at",
        )
        .bind(id_hash)
        .bind(state)
        .fetch_optional(&self.pool)
        .await?;
        let now = now();
        Ok(row.filter(|r| r.expires_at > now))
    }

    /// サインインの後の行を置く。
    pub async fn put_active(
        &self,
        id_hash: &str,
        sub: &str,
        name: &str,
        groups: &str,
        csrf: &str,
        expires_at: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO sessions (id_hash, kind, sub, name, groups, csrf, created_at, expires_at) \
             VALUES (?, 'active', ?, ?, ?, ?, ?, ?)",
        )
        .bind(id_hash)
        .bind(sub)
        .bind(name)
        .bind(groups)
        .bind(csrf)
        .bind(now())
        .bind(expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// サインインの後の行を引く（切れていない物だけ）。
    pub async fn active_session(&self, id_hash: &str) -> Result<Option<SessionRow>, sqlx::Error> {
        sqlx::query_as(
            "SELECT kind, state, verifier, sub, name, groups, csrf, expires_at FROM sessions \
             WHERE id_hash = ? AND kind = 'active' AND expires_at > ?",
        )
        .bind(id_hash)
        .bind(now())
        .fetch_optional(&self.pool)
        .await
    }

    /// session の行を消す（サインアウト）。消した行が在れば true。
    pub async fn delete_session(&self, id_hash: &str) -> Result<bool, sqlx::Error> {
        let done = sqlx::query("DELETE FROM sessions WHERE id_hash = ?")
            .bind(id_hash)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// `now` までに切れた行を消す。消した行の数を返す。
    pub async fn delete_expired_sessions(&self, now: &str) -> Result<u64, sqlx::Error> {
        let done = sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
            .bind(now)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected())
    }
}

/// 時刻の字（RFC 3339・UTC・ミリ秒まで・固い長さ）。字の順で比べられる。
pub fn stamp(t: time::OffsetDateTime) -> String {
    let t = t.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.millisecond()
    )
}

/// 今の時刻（RFC 3339・UTC）。
pub fn now() -> String {
    stamp(time::OffsetDateTime::now_utc())
}
