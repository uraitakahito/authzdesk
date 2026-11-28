//! 置き場（SQLite）。段 2 では使い手の資格だけを持つ。付け外しの記録は段 3 で足す。
//!
//! sqlx の async の pool で読み書きする（tokio の糸を塞がない）。資格は覚えず、問いのたびに引く
//! （やめた鍵は、次の要求から 401 になる）。
use std::str::FromStr;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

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
        // memory の上の DB は接続ごとに別になるので、接続を 1 本にする。
        let max = if path == ":memory:" { 1 } else { 8 };
        let pool = SqlitePoolOptions::new()
            .max_connections(max)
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

/// 今の時刻（RFC 3339・UTC）。
fn now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}
