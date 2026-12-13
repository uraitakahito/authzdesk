//! 人の session（cookie `authzdesk_session`）と、書く道（form の POST）の守り。
//!
//! - cookie には乱数の id だけを置き、表 `sessions` にはその SHA-256 の hash を持つ（[`crate::db`]）。
//! - cookie は `HttpOnly`・`SameSite=Lax`（IdP からの戻りで付く要がある）・`Path=/`。`Secure` は付けない
//!   （authzdesk は host の中の http だけで答える）。
//! - サインイン前の行は [`LOGIN_TTL`]、サインインの後の行は [`SESSION_TTL`] で切れる。
//! - 書く道は、`Origin` を必須にして authzdesk 自身の origin だけを通し、`Sec-Fetch-Site` が在れば `same-origin` だけを通し、
//!   form の隠れた欄の CSRF の token を、session の行の token と字で照らす（[`check_write`]）。
use std::time::Duration;

use axum::http::{HeaderMap, header};

use crate::db::Db;

/// cookie の名。
pub const COOKIE: &str = "authzdesk_session";
/// サインイン前の行の命。
pub const LOGIN_TTL: Duration = Duration::from_secs(10 * 60);
/// サインインの後の行の命。
pub const SESSION_TTL: Duration = Duration::from_secs(8 * 60 * 60);

/// サインインした人の session。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// cookie の id の hash（サインアウトで行を消す）。
    pub id_hash: String,
    pub sub: String,
    pub name: String,
    pub csrf: String,
}

impl Session {
    /// 付け外しの記録に残す、する人（`user:idp/<sub>`）。
    pub fn by(&self) -> String {
        format!("user:idp/{}", self.sub)
    }
}

/// 要求の cookie から、session の id を読む（乱数の id の形の物だけ）。
/// 同じ名の cookie が 2 つ以上来たら、どれも使わない（同じ host の別の口の頁が、Path を長くして置いた cookie を
/// 先に送らせる形（cookie tossing）を塞ぐ。サインインし直しになる）。
pub fn cookie_id(headers: &HeaderMap) -> Option<String> {
    let mut values = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == COOKIE)
        .map(|(_, value)| value);
    let first = values.next()?;
    if values.next().is_some() {
        tracing::info!("同じ名の session の cookie が 2 つ以上来たので、どれも使わない");
        return None;
    }
    looks_like_id(first).then(|| first.to_owned())
}

/// 乱数の id の形（32 byte の base64url の 43 字）。
fn looks_like_id(value: &str) -> bool {
    value.len() == 43
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// id の hash（表に置く物。SHA-256 の 16 進）。
pub fn id_hash(id: &str) -> String {
    authzdesk_core::credential::key_hash(id)
}

/// cookie を置く `Set-Cookie` の値（`max_age` で切れる）。
pub fn set_cookie(id: &str, max_age: Duration) -> String {
    format!(
        "{COOKIE}={id}; Max-Age={}; Path=/; HttpOnly; SameSite=Lax",
        max_age.as_secs()
    )
}

/// cookie を消す `Set-Cookie` の値。
pub fn clear_cookie() -> String {
    format!("{COOKIE}=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax")
}

/// 今から `ttl` 後の時刻の字（表の期限）。
pub fn expires_in(ttl: Duration) -> String {
    let ttl = time::Duration::try_from(ttl).unwrap_or(time::Duration::ZERO);
    crate::db::stamp(time::OffsetDateTime::now_utc() + ttl)
}

/// 要求の cookie の、サインインした人の session を引く（無い・切れた・サインイン前なら None）。
pub async fn current(db: &Db, headers: &HeaderMap) -> Result<Option<Session>, sqlx::Error> {
    let Some(id) = cookie_id(headers) else {
        return Ok(None);
    };
    let hash = id_hash(&id);
    Ok(db.active_session(&hash).await?.and_then(|row| {
        Some(Session {
            sub: row.sub?,
            name: row.name?,
            csrf: row.csrf?,
            id_hash: hash,
        })
    }))
}

/// 書く道を断る訳。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteRefused {
    /// `Origin` が無い・authzdesk 自身の origin でない。
    Origin,
    /// `Sec-Fetch-Site` が `same-origin` でない。
    FetchSite,
    /// CSRF の token が session の物と違う。
    Csrf,
}

/// 書く道（form の POST）の守り。`csrf` は form の隠れた欄の値。
pub fn check_write(headers: &HeaderMap, session: &Session, csrf: &str) -> Result<(), WriteRefused> {
    check_origin(headers)?;
    if csrf.is_empty() || !same_bytes(csrf.as_bytes(), session.csrf.as_bytes()) {
        return Err(WriteRefused::Csrf);
    }
    Ok(())
}

/// `Origin` と `Sec-Fetch-Site` だけを見る（session の無いサインアウトの POST も、これは見る）。
/// 守りの層は `Origin` の無い POST を通す（使い手の process のため）ので、session で認める道だけ、さらに絞る。
pub fn check_origin(headers: &HeaderMap) -> Result<(), WriteRefused> {
    let origin = headers.get(header::ORIGIN).ok_or(WriteRefused::Origin)?;
    if !crate::guard::same_origin(origin, headers.get(header::HOST)) {
        return Err(WriteRefused::Origin);
    }
    if let Some(site) = headers.get("sec-fetch-site")
        && site.as_bytes() != b"same-origin"
    {
        return Err(WriteRefused::FetchSite);
    }
    Ok(())
}

/// 字の比べ（長さが同じなら、違う所に依らず同じ手間で比べる）。
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
