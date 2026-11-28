//! IdP の群の人（Cognito の `ListUsersInGroup`）。区分の画面が、人を選ぶ一覧と「群に居ない」の印に使い、
//! 付ける前に相手が組の群に居るかを確かめるのにも使う。任意の人を引く口は出さない。
//!
//! 手元の IdP（Floci）は署名を見ないので、署名の形だけの `Authorization` を付けて backchannel の頭に送る。
//! 本物の IdP（IAM の役割と SigV4 の署名）は v0.1.0 に入れない。

/// 群の人 1 人。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// IdP の利用者の id（主体は `user:idp/<sub>`）。
    pub sub: String,
    /// 表示の名（IdP の `Username`）。
    pub username: String,
}

/// 群の人を引く係。
#[derive(Clone, Debug)]
pub struct Idp {
    endpoint: String,
    pool: String,
}

impl Idp {
    /// `backchannel` は IdP の頭（API は、その origin の `/` に送る）、`pool` はプールの id。
    pub fn new(backchannel: &str, pool: &str, http: reqwest::Client) -> Self {
        let _ = http;
        Self {
            endpoint: backchannel.to_owned(),
            pool: pool.to_owned(),
        }
    }

    /// 群（`idp:` を外した名）の人をみな引く（同じ人は 1 度だけ。名の順）。
    pub async fn members(&self, groups: &[&str]) -> Result<Vec<Member>, String> {
        let _ = (groups, &self.endpoint, &self.pool);
        Err("まだ".to_owned())
    }
}
