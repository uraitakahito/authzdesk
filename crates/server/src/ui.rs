//! 人の画面とサインイン（askama のテンプレート `templates/`。inline の script と style は書かない。CSS は
//! [`APP_CSS`] を `/static/app.css` で配る）。
//!
//! | 道 | 中身 |
//! |---|---|
//! | `GET /` | サインインしていなければサインインの link、していれば自分が管理する区分の一覧 |
//! | `GET /area?name=<区分>` | 区分に付いている主体・人を足す form・外す button・最近の付け外し（管理者でなければ 403） |
//! | `POST /grant`・`POST /revoke` | 付け外し（form の欄 `area`・`relation`・`subject`・`csrf`。柵の使い手の区分は `role` も）。済めば 303 で区分の画面へ |
//! | `GET /auth/login`・`GET /auth/callback`・`POST /auth/logout` | サインインとサインアウト |
//!
//! 判定の API の資格（Bearer の鍵）の層は通さない。入口の守りの層（Host・Origin・CSP・時間切れ）の後ろに置く。
//! 区分の名は `/` を含むので、道に置かず、query と form の欄に置く（[`authzdesk_core::area::valid`] で先に確かめる）。
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use askama::Template;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};

use crate::check::{Checker, Outcome, Refusal};
use crate::config::OidcSettings;
use crate::db::{Db, LogRow};
use crate::decider::{Question, Tuples};
use crate::grants::{GrantError, Grants, Op};
use crate::idp::{Idp, IdpError, Member};
use crate::oidc::{Oidc, SignInError};
use crate::session::{self, Session};

/// 画面が読む CSS（authzdesk が配る file 1 つ。CSP の `style-src 'self'`）。
pub const APP_CSS: &str = include_str!("../static/app.css");

/// IdP に行く 1 回の時間の上限（守りの層の時間切れ 5 秒より短く）。
pub const IDP_TIMEOUT: Duration = Duration::from_secs(3);
/// 区分の tuple を読む時間の上限（守りの層の時間切れ 5 秒より短く）。
pub const READ_TIMEOUT: Duration = Duration::from_secs(3);
/// 入口で、1 度に訊く区分の数（判定の API の一括と同じ上限）。
pub const CHUNK: usize = 50;
/// 区分の画面に出す、付け外しの記録の行の数。
pub const RECENT: i64 = 20;

/// サインインと画面の係（設定が在る時だけ作る）。
#[derive(Clone)]
pub struct Ui {
    oidc: Arc<Oidc>,
    idp: Idp,
    grants: Grants,
    tuples: Arc<dyn Tuples>,
}

impl std::fmt::Debug for Ui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ui")
            .field("oidc", &self.oidc)
            .finish_non_exhaustive()
    }
}

impl Ui {
    /// 設定と、付け外しの係と、tuple を読む所から作る。
    pub fn new(
        settings: OidcSettings,
        grants: Grants,
        tuples: Arc<dyn Tuples>,
    ) -> Result<Self, String> {
        // IdP の redirect には付いて行かない（discovery・token・JWKS・群の一覧は、みな直に答える道）。
        let http = reqwest::Client::builder()
            .timeout(IDP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("IdP に行く HTTP の client を作れない: {e}"))?;
        Ok(Self {
            idp: Idp::new(&settings.backchannel, &settings.user_pool_id, http.clone()),
            oidc: Arc::new(Oidc::new(settings, http)),
            grants,
            tuples,
        })
    }
}

struct Screens {
    db: Db,
    checker: Checker,
    ui: Option<Ui>,
}

/// 画面の道（[`crate::app_with`] が、守りの層の内に入れる）。
pub(crate) fn routes(db: Db, checker: Checker, ui: Option<Ui>) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/area", get(area))
        .route("/grant", post(grant))
        .route("/revoke", post(revoke))
        .route("/auth/login", get(login))
        .route("/auth/callback", get(callback))
        .route("/auth/logout", post(logout))
        .route("/static/app.css", get(css))
        .with_state(Arc::new(Screens { db, checker, ui }))
}

// --- テンプレート ---

/// サインインした人（上の帯の名とサインアウトの form）。
struct Who {
    name: String,
    csrf: String,
}

impl From<&Session> for Who {
    fn from(s: &Session) -> Self {
        Self {
            name: s.name.clone(),
            csrf: s.csrf.clone(),
        }
    }
}

struct AreaLink {
    name: String,
    href: String,
}

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    who: Option<Who>,
    configured: bool,
    areas: Vec<AreaLink>,
}

#[derive(Template)]
#[template(path = "message.html")]
struct Message {
    who: Option<Who>,
    title: String,
    text: String,
    back: String,
}

struct SubjectRow {
    subject: String,
    relation: String,
    relation_label: &'static str,
    name: String,
    /// 組の群に居ない人（confirm-8 の ④。消すのは管理者の手）。
    outside: bool,
}

struct MemberOption {
    subject: String,
    username: String,
}

struct LogLine {
    at: String,
    by: String,
    op: &'static str,
    relation: String,
    subject: String,
    state: &'static str,
}

#[derive(Template)]
#[template(path = "area.html")]
struct AreaPage {
    who: Option<Who>,
    area: String,
    tenant: String,
    groups: String,
    csrf: String,
    subjects: Vec<SubjectRow>,
    members: Vec<MemberOption>,
    actors: bool,
    log: Vec<LogLine>,
}

fn render(status: StatusCode, page: &impl Template) -> Response {
    match page.render() {
        Ok(html) => (status, Html(html)).into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "画面を組めない");
            (StatusCode::INTERNAL_SERVER_ERROR, "画面を組めない").into_response()
        }
    }
}

/// 字だけの画面（誤りと、設定が無い時）。`back` は戻る link。
fn message(status: StatusCode, title: &str, text: &str, back: &str, who: Option<Who>) -> Response {
    render(
        status,
        &Message {
            who,
            title: title.to_owned(),
            text: text.to_owned(),
            back: back.to_owned(),
        },
    )
}

fn not_configured() -> Response {
    message(
        StatusCode::SERVICE_UNAVAILABLE,
        "サインインが設定されていない",
        "サインインが設定されていない（AUTHZDESK_OIDC_* が無い）。判定の API はそのまま使える。",
        "/",
        None,
    )
}

fn see_other(to: &str) -> Response {
    let mut response = StatusCode::SEE_OTHER.into_response();
    if let Ok(v) = HeaderValue::from_str(to) {
        response.headers_mut().insert(header::LOCATION, v);
    }
    response
}

fn with_cookie(mut response: Response, cookie: &str) -> Response {
    if let Ok(v) = HeaderValue::from_str(cookie) {
        response.headers_mut().append(header::SET_COOKIE, v);
    }
    response
}

fn store_down(e: &sqlx::Error) -> Response {
    tracing::warn!(error = %e, "session の表を読めない");
    message(
        StatusCode::SERVICE_UNAVAILABLE,
        "表を読めない",
        "置き場（SQLite）を読めない。少し待ってから開き直す。",
        "/",
        None,
    )
}

/// 区分の画面の道（`/area?name=…`）。
fn area_path(area: &str) -> String {
    format!(
        "/area?{}",
        form_urlencoded::Serializer::new(String::new())
            .append_pair("name", area)
            .finish()
    )
}

/// query か form の本文を、名と値に読む（同じ名は初めの物）。
fn fields(raw: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (k, v) in form_urlencoded::parse(raw) {
        map.entry(k.into_owned()).or_insert_with(|| v.into_owned());
    }
    map
}

fn relation_label(relation: &str) -> &'static str {
    match relation {
        "viewer" => "閲覧",
        "editor" => "編集",
        _ => "（ほか）",
    }
}

/// 組の群（`idp:<群>` を `,` で区切った字）から、IdP の群の名。
fn idp_groups(groups: &str) -> Vec<&str> {
    groups
        .split(',')
        .filter_map(|g| g.trim().strip_prefix("idp:"))
        .filter(|g| !g.is_empty())
        .collect()
}

/// 画面の途中で返す答え（誤りの画面）。大きいので箱に入れる。
type Early<T> = Result<T, Box<Response>>;

/// 人が区分を管理しているか（段 2 の Checker を通す。同じ枠・同じ締め切り）。
async fn manages(s: &Screens, by: &str, area: &str) -> Early<bool> {
    let deadline = tokio::time::Instant::now() + s.checker.limits().deadline;
    let asked = [Question {
        subject: by.to_owned(),
        relation: "can_manage".to_owned(),
        area: area.to_owned(),
    }];
    match s.checker.decide_for_person(&asked, deadline).await {
        Ok(o) if o == [Outcome::Allowed(true)] => Ok(true),
        Ok(o) if o == [Outcome::Allowed(false)] => Ok(false),
        Err(Refusal::Overloaded) => Err(Box::new(overloaded("/"))),
        _ => Err(Box::new(openfga_down("/"))),
    }
}

fn overloaded(back: &str) -> Response {
    message(
        StatusCode::SERVICE_UNAVAILABLE,
        "混んでいる",
        "判定の係が混んでいる。少し待ってから開き直す。",
        back,
        None,
    )
}

fn openfga_down(back: &str) -> Response {
    message(
        StatusCode::SERVICE_UNAVAILABLE,
        "判定の係に届かない",
        "判定の係（OpenFGA）に届かない。少し待ってから開き直す。",
        back,
        None,
    )
}

fn forbidden(who: Option<Who>) -> Response {
    message(
        StatusCode::FORBIDDEN,
        "管理していない",
        "この区分を管理していない（組の管理者だけが付け外しできる）。",
        "/",
        who,
    )
}

// --- 道 ---

/// `GET /`: サインインの link か、自分が管理する区分の一覧。
async fn home(State(s): State<Arc<Screens>>, headers: HeaderMap) -> Response {
    if s.ui.is_none() {
        return render(
            StatusCode::OK,
            &Home {
                who: None,
                configured: false,
                areas: Vec::new(),
            },
        );
    }
    let session = match session::current(&s.db, &headers).await {
        Ok(session) => session,
        Err(e) => return store_down(&e),
    };
    let Some(session) = session else {
        return render(
            StatusCode::OK,
            &Home {
                who: None,
                configured: true,
                areas: Vec::new(),
            },
        );
    };
    let all = match s.db.areas().await {
        Ok(all) => all,
        Err(e) => return store_down(&e),
    };
    // 登録した区分ごとに can_manage を訊く（50 件ずつ。判定の API と同じ枠と締め切り）。
    let deadline = tokio::time::Instant::now() + s.checker.limits().deadline;
    let by = session.by();
    let mut areas = Vec::new();
    for chunk in all.chunks(CHUNK) {
        let asked: Vec<Question> = chunk
            .iter()
            .map(|area| Question {
                subject: by.clone(),
                relation: "can_manage".to_owned(),
                area: area.clone(),
            })
            .collect();
        let outcomes = match s.checker.decide_for_person(&asked, deadline).await {
            Ok(outcomes) => outcomes,
            Err(Refusal::Overloaded) => return overloaded("/"),
            Err(Refusal::Unavailable) => return openfga_down("/"),
        };
        for (area, outcome) in chunk.iter().zip(outcomes) {
            match outcome {
                Outcome::Allowed(true) => areas.push(AreaLink {
                    href: area_path(area),
                    name: area.clone(),
                }),
                Outcome::Allowed(false) | Outcome::ForeignArea => {}
                Outcome::Unavailable => return openfga_down("/"),
            }
        }
    }
    render(
        StatusCode::OK,
        &Home {
            who: Some(Who::from(&session)),
            configured: true,
            areas,
        },
    )
}

/// `GET /area?name=<区分>`: 区分の画面（管理者だけ）。
async fn area(
    State(s): State<Arc<Screens>>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let Some(ui) = &s.ui else {
        return not_configured();
    };
    let session = match session::current(&s.db, &headers).await {
        Ok(Some(session)) => session,
        Ok(None) => return see_other("/"),
        Err(e) => return store_down(&e),
    };
    let who = || Some(Who::from(&session));
    let name = fields(query.unwrap_or_default().as_bytes())
        .remove("name")
        .unwrap_or_default();
    if !authzdesk_core::area::valid(&name) {
        return message(
            StatusCode::BAD_REQUEST,
            "区分の名の形が違う",
            &format!("区分の名は <使い手>/<組>/<区分>: {name}"),
            "/",
            who(),
        );
    }
    match manages(&s, &session.by(), &name).await {
        Ok(true) => {}
        Ok(false) => return forbidden(who()),
        Err(r) => return *r,
    }
    let page = match area_page(&s, ui, &session, &name).await {
        Ok(page) => page,
        Err(r) => return *r,
    };
    render(StatusCode::OK, &page)
}

/// 区分の登録・組の群・群の人。
struct AreaFacts {
    tenant: String,
    groups: String,
    actors: bool,
    members: Vec<Member>,
}

async fn area_facts(s: &Screens, ui: &Ui, name: &str, who: &Session) -> Early<AreaFacts> {
    let db_down = |e: sqlx::Error| Box::new(store_down(&e));
    let Some(tenant) = s.db.area_tenant(name).await.map_err(db_down)? else {
        return Err(Box::new(message(
            StatusCode::NOT_FOUND,
            "区分が無い",
            &format!("区分が登録に無い: {name}"),
            "/",
            Some(Who::from(who)),
        )));
    };
    let app = authzdesk_core::area::app_of(name).unwrap_or("");
    let actors = s.db.app_subjects(app).await.map_err(db_down)?.as_deref() == Some("actors");
    let groups =
        s.db.tenant_groups(&tenant)
            .await
            .map_err(db_down)?
            .unwrap_or_default();
    let members = ui.idp.members(&idp_groups(&groups)).await.map_err(|e| {
        tracing::warn!(error = %e, "IdP の群の一覧を引けない");
        let text = match e {
            IdpError::TooMany => "群の人が多すぎる（群の一覧を引ききれない）。組の群を分ける。",
            IdpError::NoPool => {
                "IdP にプールが無い（AUTHZDESK_IDP_USER_POOL_ID の誤り）。設定を見直す。"
            }
            IdpError::Unavailable(_) => "IdP の群の一覧を引けない。少し待ってから開き直す。",
        };
        Box::new(message(
            StatusCode::SERVICE_UNAVAILABLE,
            "群の一覧を引けない",
            text,
            "/",
            Some(Who::from(who)),
        ))
    })?;
    Ok(AreaFacts {
        tenant,
        groups,
        actors,
        members,
    })
}

async fn area_page(s: &Screens, ui: &Ui, session: &Session, name: &str) -> Early<AreaPage> {
    let facts = area_facts(s, ui, name, session).await?;
    let object = format!("area:{name}");
    let tuples = match tokio::time::timeout(READ_TIMEOUT, ui.tuples.read_object(&object)).await {
        Ok(Ok(tuples)) => tuples,
        Ok(Err(e)) => {
            tracing::warn!(code = %e.code, error = %e.message, "区分の tuple を読めない");
            return Err(Box::new(openfga_down("/")));
        }
        Err(_) => return Err(Box::new(openfga_down("/"))),
    };
    let log =
        s.db.log_for_object(&object, RECENT)
            .await
            .map_err(|e| Box::new(store_down(&e)))?;
    let by_sub: HashMap<&str, &str> = facts
        .members
        .iter()
        .map(|m| (m.sub.as_str(), m.username.as_str()))
        .collect();
    // 主体の表示: 群に居る人は名、居ない人は sub、役割はそのまま。
    let shown = |subject: &str| -> (String, bool) {
        match subject.strip_prefix("user:idp/") {
            Some(sub) => match by_sub.get(sub) {
                Some(name) => ((*name).to_owned(), false),
                None => (sub.to_owned(), true),
            },
            None => (subject.to_owned(), false),
        }
    };
    let mut subjects: Vec<SubjectRow> = tuples
        .into_iter()
        .filter(|t| matches!(t.relation.as_str(), "viewer" | "editor"))
        .map(|t| {
            let (name, outside) = shown(&t.subject);
            SubjectRow {
                relation_label: relation_label(&t.relation),
                relation: t.relation,
                subject: t.subject,
                name,
                outside,
            }
        })
        .collect();
    subjects.sort_by(|a, b| (&a.name, &a.relation).cmp(&(&b.name, &b.relation)));
    let log = log
        .into_iter()
        .map(|row: LogRow| LogLine {
            at: row.at,
            by: shown(&row.by).0,
            op: if row.op == "grant" {
                "付ける"
            } else {
                "外す"
            },
            relation: relation_label(&row.relation).to_owned(),
            subject: shown(&row.subject).0,
            state: match row.state.as_str() {
                "done" => "済み",
                "unchanged" => "変化無し",
                "pending" => "未",
                _ => "やめた",
            },
        })
        .collect();
    Ok(AreaPage {
        who: Some(Who::from(session)),
        area: name.to_owned(),
        tenant: facts.tenant,
        groups: facts.groups,
        csrf: session.csrf.clone(),
        subjects,
        members: facts
            .members
            .into_iter()
            .map(|m| MemberOption {
                subject: format!("user:idp/{}", m.sub),
                username: m.username,
            })
            .collect(),
        actors: facts.actors,
        log,
    })
}

/// `POST /grant`。
async fn grant(State(s): State<Arc<Screens>>, headers: HeaderMap, body: Bytes) -> Response {
    change(&s, Op::Grant, &headers, &body).await
}

/// `POST /revoke`。
async fn revoke(State(s): State<Arc<Screens>>, headers: HeaderMap, body: Bytes) -> Response {
    change(&s, Op::Revoke, &headers, &body).await
}

fn refused_write(why: session::WriteRefused) -> Response {
    tracing::info!(?why, "書く道を断った");
    message(
        StatusCode::FORBIDDEN,
        "送れない",
        "この画面からの送りとして受けられない（開き直してから、もう 1 度送る）。",
        "/",
        None,
    )
}

/// 付け外し: 守り（Origin・Sec-Fetch-Site・CSRF）→ 区分の名の形 → 管理者か → 群に居るか（付ける時の人だけ）→
/// 段 3 の `grants::change`。
async fn change(s: &Screens, op: Op, headers: &HeaderMap, body: &[u8]) -> Response {
    let Some(ui) = &s.ui else {
        return not_configured();
    };
    if let Err(why) = session::check_origin(headers) {
        return refused_write(why);
    }
    let session = match session::current(&s.db, headers).await {
        Ok(Some(session)) => session,
        Ok(None) => {
            return message(
                StatusCode::FORBIDDEN,
                "サインインしていない",
                "サインインしてから送る。",
                "/",
                None,
            );
        }
        Err(e) => return store_down(&e),
    };
    let form = fields(body);
    let field = |name: &str| form.get(name).map(String::as_str).unwrap_or("");
    if let Err(why) = session::check_write(headers, &session, field("csrf")) {
        return refused_write(why);
    }
    let who = || Some(Who::from(&session));
    let area = field("area");
    if !authzdesk_core::area::valid(area) {
        return message(
            StatusCode::BAD_REQUEST,
            "区分の名の形が違う",
            &format!("区分の名は <使い手>/<組>/<区分>: {area}"),
            "/",
            who(),
        );
    }
    let back = area_path(area);
    let by = session.by();
    match manages(s, &by, area).await {
        Ok(true) => {}
        Ok(false) => return forbidden(who()),
        Err(r) => return *r,
    }
    let subject = match (field("subject"), field("role")) {
        ("", "") => {
            return message(
                StatusCode::BAD_REQUEST,
                "主体が無い",
                "付け外す人か役割を選ぶ。",
                &back,
                who(),
            );
        }
        ("", role) => format!("actor_role:{role}#member"),
        (subject, _) => subject.to_owned(),
    };
    // 付ける前に、相手が組の群に居るかを server で確かめる（外すのは、群から外れた人も外せる）。
    if op == Op::Grant
        && let Some(sub) = subject.strip_prefix("user:idp/")
    {
        let facts = match area_facts(s, ui, area, &session).await {
            Ok(facts) => facts,
            Err(r) => return *r,
        };
        if !facts.members.iter().any(|m| m.sub == sub) {
            return message(
                StatusCode::BAD_REQUEST,
                "群に居ない人は付けられない",
                &format!(
                    "群に居ない人は付けられない（組 {} の群 {}）: {subject}",
                    facts.tenant, facts.groups
                ),
                &back,
                who(),
            );
        }
    }
    let relation = field("relation");
    match ui.grants.change(op, &by, area, relation, &subject).await {
        Ok(settled) => {
            tracing::info!(
                by,
                ?op,
                area,
                relation,
                subject,
                ?settled,
                "画面から付け外した"
            );
            see_other(&back)
        }
        Err(e) => {
            let (status, title) = match &e {
                GrantError::NotManager => (StatusCode::FORBIDDEN, "管理していない"),
                GrantError::Invalid(_) => (StatusCode::BAD_REQUEST, "付け外せない"),
                GrantError::NoSuchArea => (StatusCode::NOT_FOUND, "区分が無い"),
                GrantError::Busy => (StatusCode::CONFLICT, "付け外しが途中"),
                GrantError::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, "書けない"),
            };
            message(status, title, &e.to_string(), &back, who())
        }
    }
}

/// `GET /auth/login`: サインイン前の行を置き、IdP の認可の道へ送る。
async fn login(State(s): State<Arc<Screens>>, headers: HeaderMap) -> Response {
    let Some(ui) = &s.ui else {
        return not_configured();
    };
    match session::current(&s.db, &headers).await {
        Ok(Some(_)) => return see_other("/"),
        Ok(None) => {}
        Err(e) => return store_down(&e),
    }
    let id = crate::oidc::random_token();
    let state = crate::oidc::random_token();
    let verifier = crate::oidc::random_token();
    let to = match ui
        .oidc
        .authorize_url(&state, &crate::oidc::challenge(&verifier))
        .await
    {
        Ok(to) => to,
        Err(e) => return sign_in_failed(&e),
    };
    if let Err(e) =
        s.db.put_login(
            &session::id_hash(&id),
            &state,
            &verifier,
            &session::expires_in(session::LOGIN_TTL),
        )
        .await
    {
        return store_down(&e);
    }
    with_cookie(
        see_other(&to),
        &session::set_cookie(&id, session::LOGIN_TTL),
    )
}

fn sign_in_failed(e: &SignInError) -> Response {
    let response = match e {
        SignInError::Rejected(why) => {
            tracing::info!(why, "サインインを断った");
            message(
                StatusCode::UNAUTHORIZED,
                "サインインできない",
                &format!("サインインできない: {why}"),
                "/",
                None,
            )
        }
        SignInError::Unavailable(why) => {
            // 細かい訳（IdP の URL・client の誤りの字）は記録だけに残し、頁には出さない。
            tracing::warn!(why, "IdP に届かない");
            message(
                StatusCode::SERVICE_UNAVAILABLE,
                "IdP に届かない",
                "IdP に届かない。少し待ってからサインインし直す。",
                "/",
                None,
            )
        }
    };
    with_cookie(response, &session::clear_cookie())
}

fn start_over(why: &str) -> Response {
    tracing::info!(why, "サインインの戻りを断った");
    with_cookie(
        message(
            StatusCode::BAD_REQUEST,
            "サインインをやり直す",
            &format!("サインインの戻りを受けられない（{why}）。入口からサインインし直す。"),
            "/",
            None,
        ),
        &session::clear_cookie(),
    )
}

/// `GET /auth/callback`: state を照らし、code を token に替えて確かめ、新しい id の session を置く。
async fn callback(
    State(s): State<Arc<Screens>>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let Some(ui) = &s.ui else {
        return not_configured();
    };
    let query = fields(query.unwrap_or_default().as_bytes());
    let field = |name: &str| query.get(name).map(String::as_str).unwrap_or("");
    let Some(id) = session::cookie_id(&headers) else {
        return start_over("サインイン前の cookie が無い");
    };
    // サインイン前の行は、state が合う時だけ引いて消す（1 度だけ使える。よその頁が違う state で連れてきても消さない）。
    if field("state").is_empty() {
        return start_over("state が無い");
    }
    let row = match s
        .db
        .take_login(&session::id_hash(&id), field("state"))
        .await
    {
        Ok(Some(row)) => row,
        Ok(None) => return start_over("state が違うか、サインイン前の行が無いか切れた"),
        Err(e) => return store_down(&e),
    };
    let Some(verifier) = row.verifier else {
        return start_over("サインイン前の行が読めない");
    };
    if !field("error").is_empty() {
        return start_over("IdP がサインインを断った");
    }
    if field("code").is_empty() {
        return start_over("code が無い");
    }
    let person = match ui.oidc.exchange(field("code"), &verifier).await {
        Ok(token) => ui.oidc.verify(&token).await,
        Err(e) => Err(e),
    };
    let person = match person {
        Ok(person) => person,
        Err(e) => return sign_in_failed(&e),
    };
    // session fixation を防ぐ: サインイン前の id は使わず、新しい id を出す。
    let fresh = crate::oidc::random_token();
    let csrf = crate::oidc::random_token();
    if let Err(e) =
        s.db.put_active(
            &session::id_hash(&fresh),
            &person.sub,
            &person.name,
            &person.groups.join(","),
            &csrf,
            &session::expires_in(session::SESSION_TTL),
        )
        .await
    {
        return store_down(&e);
    }
    tracing::info!(sub = %person.sub, name = %person.name, "サインインした");
    with_cookie(
        see_other("/"),
        &session::set_cookie(&fresh, session::SESSION_TTL),
    )
}

/// `POST /auth/logout`: session の行を消し、自分の入口へ 303 で戻す（IdP の logout の道へは送らない）。
async fn logout(State(s): State<Arc<Screens>>, headers: HeaderMap, body: Bytes) -> Response {
    if s.ui.is_none() {
        return not_configured();
    }
    if let Err(why) = session::check_origin(&headers) {
        return refused_write(why);
    }
    let session = match session::current(&s.db, &headers).await {
        Ok(Some(session)) => session,
        Ok(None) => return with_cookie(see_other("/"), &session::clear_cookie()),
        Err(e) => return store_down(&e),
    };
    let form = fields(&body);
    let csrf = form.get("csrf").map(String::as_str).unwrap_or("");
    if let Err(why) = session::check_write(&headers, &session, csrf) {
        return refused_write(why);
    }
    if let Err(e) = s.db.delete_session(&session.id_hash).await {
        return store_down(&e);
    }
    tracing::info!(sub = %session.sub, "サインアウトした");
    with_cookie(see_other("/"), &session::clear_cookie())
}

/// `GET /static/app.css`。
async fn css() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        APP_CSS,
    )
        .into_response()
}
