//! 結合の試験: 本物の OpenFGA に当てる（CI の job openfga が起こし、`--ignored` で流す）。
//!
//! OpenFGA は check の cache を有効にして起こす（`OPENFGA_CHECK_QUERY_CACHE_ENABLED=true`・長い TTL）。
//! 先に OpenFGA へ直に（cache を使う一貫で）check して覚えさせ、tuple を外し、直後の authzdesk の答えが false かを見る。
//! authzdesk が `HIGHER_CONSISTENCY` を付けなければ、覚えた true が返って赤くなる。
//!
//! 環境変数: `AUTHZDESK_TEST_OPENFGA_URL`（gRPC の口）・`AUTHZDESK_TEST_OPENFGA_STORE_ID`・`AUTHZDESK_TEST_OPENFGA_MODEL_ID`
//! （store と model は fga/model.fga から作った物）。手順は docs の「開発」。
mod common;

use std::sync::Arc;

use authzdesk::check::{Checker, Limits};
use authzdesk::db::Db;
use authzdesk::decider::OpenFga;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::send;
use openfga_client::client::{
    CheckRequest, CheckRequestTupleKey, ConsistencyPreference, OpenFgaServiceClient, TupleKey,
    TupleKeyWithoutCondition, WriteRequest, WriteRequestDeletes, WriteRequestWrites,
};
use openfga_client::tonic::transport::Channel;
use serde_json::{Value, json};

struct Env {
    url: String,
    store: String,
    model: String,
}

fn env() -> Env {
    let get = |name: &str| {
        std::env::var(name).unwrap_or_else(|_| {
            panic!("{name} が無い（本物の OpenFGA が要る試験。docs の「開発」）")
        })
    };
    Env {
        url: get("AUTHZDESK_TEST_OPENFGA_URL"),
        store: get("AUTHZDESK_TEST_OPENFGA_STORE_ID"),
        model: get("AUTHZDESK_TEST_OPENFGA_MODEL_ID"),
    }
}

/// 試験ごとに名をずらす（同じ store を何度使っても、並べて流しても重ならない）。
fn unique() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "t{}-{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    )
}

struct Fixture {
    app: axum::Router,
    key: String,
    db: Db,
    grants: authzdesk::grants::Grants,
    registry: authzdesk::registry::Registry,
    client: OpenFgaServiceClient<Channel>,
    env: Env,
    openfga: Arc<OpenFga>,
}

async fn fixture() -> Fixture {
    let env = env();
    let openfga = OpenFga::new(&env.url, &env.store, &env.model, None).unwrap();
    openfga.ensure_model().await.unwrap();
    let db = Db::open(":memory:").await.unwrap();
    let key = authzdesk_core::credential::new_key();
    db.add_credential("webcapture", &authzdesk_core::credential::key_hash(&key))
        .await
        .unwrap();
    let openfga = Arc::new(openfga);
    let grants = authzdesk::grants::Grants::new(db.clone(), openfga.clone(), openfga.clone());
    let registry = authzdesk::registry::Registry::new(db.clone(), openfga.clone(), grants.clone());
    registry.add_app("webcapture", "people").await.unwrap();
    let service = authzdesk::Service {
        db: db.clone(),
        checker: Checker::new(openfga.clone(), Limits::default()),
        ui: None,
    };
    let client = OpenFgaServiceClient::connect(env.url.clone())
        .await
        .unwrap();
    Fixture {
        app: authzdesk::app(service),
        key,
        db,
        grants,
        registry,
        client,
        env,
        openfga,
    }
}

impl Fixture {
    fn tuple(user: &str, relation: &str, object: &str) -> TupleKey {
        TupleKey {
            user: user.to_owned(),
            relation: relation.to_owned(),
            object: object.to_owned(),
            condition: None,
        }
    }

    async fn write(&mut self, writes: Vec<TupleKey>, deletes: Vec<TupleKey>) {
        self.client
            .write(WriteRequest {
                store_id: self.env.store.clone(),
                authorization_model_id: self.env.model.clone(),
                writes: (!writes.is_empty()).then_some(WriteRequestWrites {
                    tuple_keys: writes,
                    ..Default::default()
                }),
                deletes: (!deletes.is_empty()).then_some(WriteRequestDeletes {
                    tuple_keys: deletes
                        .into_iter()
                        .map(|t| TupleKeyWithoutCondition {
                            user: t.user,
                            relation: t.relation,
                            object: t.object,
                        })
                        .collect(),
                    ..Default::default()
                }),
            })
            .await
            .unwrap();
    }

    /// 組と区分を作り、`user` を区分の viewer にする。区分の名を返す。
    async fn area_with_viewer(&mut self, user: &str) -> String {
        let id = unique();
        let tenant = format!("tenant:webcapture/{id}");
        let area = format!("webcapture/{id}/exemptions");
        self.write(
            vec![
                Self::tuple("app:webcapture", "app", &tenant),
                Self::tuple(&tenant, "tenant", &format!("area:{area}")),
                Self::tuple(user, "viewer", &format!("area:{area}")),
            ],
            vec![],
        )
        .await;
        area
    }

    /// OpenFGA に直に、cache を使う一貫（MINIMIZE_LATENCY）で訊く（cache に覚えさせる）。
    async fn direct_cached(&mut self, user: &str, area: &str) -> bool {
        self.client
            .check(CheckRequest {
                store_id: self.env.store.clone(),
                authorization_model_id: self.env.model.clone(),
                tuple_key: Some(CheckRequestTupleKey {
                    user: user.to_owned(),
                    relation: "can_view".to_owned(),
                    object: format!("area:{area}"),
                }),
                consistency: ConsistencyPreference::MinimizeLatency as i32,
                ..Default::default()
            })
            .await
            .unwrap()
            .into_inner()
            .allowed
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::post(path)
            .header(header::HOST, "127.0.0.1:8805")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", self.key))
            .body(Body::from(body.to_string()))
            .unwrap();
        let (status, _, text) = send(&self.app, request).await;
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

/// 外した権限が、cache を有効にした OpenFGA でも、次の要求から効くか（道は `/api/check` か `/api/check-batch`）。
async fn revoked_takes_effect(batch: bool) {
    let mut f = fixture().await;
    let user = format!("user:idp/{}", unique());
    let area = f.area_with_viewer(&user).await;
    let request = || {
        let q = json!({"subject": user, "relation": "can_view", "area": area});
        if batch {
            ("/api/check-batch", json!({"checks": [q.clone(), q]}))
        } else {
            ("/api/check", q)
        }
    };
    let allowed = |json: &Value| -> bool {
        if batch {
            // 同じ問いを 2 度入れ、2 つとも同じ答えであることも見る。
            let results = json["results"].as_array().unwrap();
            assert_eq!(results.len(), 2, "{json}");
            assert_eq!(results[0], results[1], "{json}");
            results[0]["allowed"].as_bool().unwrap()
        } else {
            json["allowed"].as_bool().unwrap()
        }
    };

    // 覚えさせる: 直に訊いて true。
    assert!(f.direct_cached(&user, &area).await);
    let (path, body) = request();
    let (status, json) = f.post(path, body).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert!(allowed(&json), "{json}");

    // 外す。
    f.write(
        vec![],
        vec![Fixture::tuple(&user, "viewer", &format!("area:{area}"))],
    )
    .await;
    // 試験が意味を持つことを見る: cache を使う一貫では、まだ覚えた true が返る。
    assert!(
        f.direct_cached(&user, &area).await,
        "OpenFGA の check の cache が効いていない（OPENFGA_CHECK_QUERY_CACHE_ENABLED=true で起こす）"
    );
    // authzdesk は HIGHER_CONSISTENCY で訊くので、直後でも false。
    let (path, body) = request();
    let (status, json) = f.post(path, body).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert!(!allowed(&json), "外した権限が、まだ効いている: {json}");
}

#[tokio::test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
async fn 外した権限は_cache_を有効にした_openfga_でも_次の_check_から効く() {
    revoked_takes_effect(false).await;
}

#[tokio::test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
async fn 外した権限は_cache_を有効にした_openfga_でも_次の_check_batch_から効く() {
    revoked_takes_effect(true).await;
}

#[tokio::test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
async fn 一括は_許す_許さない_よその区分_同じ問いを混ぜても_問いの順に答える() {
    let mut f = fixture().await;
    let alice = format!("user:idp/{}", unique());
    let bob = format!("user:idp/{}-bob", unique());
    let area = f.area_with_viewer(&alice).await;
    let q = |user: &str, relation: &str, area: &str| json!({"subject": user, "relation": relation, "area": area});
    let (status, json) = f
        .post(
            "/api/check-batch",
            json!({"checks": [
                q(&alice, "can_view", &area),
                q(&bob, "can_view", &area),
                q(&alice, "can_view", "pagetray/ai/pages"),
                q(&alice, "can_edit", &area),
                q(&alice, "can_view", &area),
            ]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json["results"][0], json!({"allowed": true}), "{json}");
    assert_eq!(json["results"][1], json!({"allowed": false}), "{json}");
    assert_eq!(
        json["results"][2]["error"]["code"], "errors.foreignArea",
        "{json}"
    );
    assert_eq!(json["results"][3], json!({"allowed": false}), "{json}");
    assert_eq!(json["results"][4], json!({"allowed": true}), "{json}");
    // 1 件だけの問いも、本物で通る。
    let (status, json) = f.post("/api/check", q(&alice, "can_view", &area)).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    assert_eq!(json, json!({"allowed": true}));
}

/// 組と区分を登録し、管理者を 1 人付ける。（区分の名・管理者）を返す。
async fn registered(f: &Fixture) -> (String, String) {
    let id = unique();
    let tenant = format!("webcapture/{id}");
    let area = format!("{tenant}/exemptions");
    let manager = format!("user:idp/{id}-manager");
    f.registry.add_tenant(&tenant, "idp:it").await.unwrap();
    f.registry.add_area(&area).await.unwrap();
    f.registry
        .set_manager(authzdesk::grants::Op::Grant, &tenant, &manager, "it")
        .await
        .unwrap();
    (area, manager)
}

#[tokio::test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
async fn 付けた人は判定で許され_外すと次の要求から許されない() {
    use authzdesk::grants::{Op, Settled};
    let f = fixture().await;
    let (area, manager) = registered(&f).await;
    let bob = format!("user:idp/{}-bob", unique());
    let ask = || json!({"subject": bob, "relation": "can_view", "area": area});
    assert_eq!(
        f.post("/api/check", ask()).await.1,
        json!({"allowed": false})
    );
    assert_eq!(
        f.grants
            .change(Op::Grant, &manager, &area, "viewer", &bob)
            .await,
        Ok(Settled::Done)
    );
    assert_eq!(
        f.post("/api/check", ask()).await.1,
        json!({"allowed": true})
    );
    // 組の管理者は、区分を見る・編集する・管理できる（判定の API の can_manage）。
    let m = json!({"subject": manager, "relation": "can_manage", "area": area});
    assert_eq!(f.post("/api/check", m).await.1, json!({"allowed": true}));
    assert_eq!(
        f.grants
            .change(Op::Revoke, &manager, &area, "viewer", &bob)
            .await,
        Ok(Settled::Done)
    );
    assert_eq!(
        f.post("/api/check", ask()).await.1,
        json!({"allowed": false})
    );
    let rows = f.db.log(3).await.unwrap();
    assert_eq!(rows[0].op, "revoke");
    assert_eq!(rows[0].by, manager);
    assert_eq!(rows[0].state, "done");
}

#[tokio::test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
async fn 組_x_の管理者は組_y_に書けない() {
    use authzdesk::grants::{GrantError, Op};
    let f = fixture().await;
    let (area_x, manager_x) = registered(&f).await;
    let (area_y, _) = registered(&f).await;
    let bob = format!("user:idp/{}-bob", unique());
    assert_eq!(
        f.grants
            .change(Op::Grant, &manager_x, &area_y, "viewer", &bob)
            .await,
        Err(GrantError::NotManager)
    );
    assert!(
        f.grants
            .change(Op::Grant, &manager_x, &area_x, "viewer", &bob)
            .await
            .is_ok()
    );
}

#[tokio::test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
async fn 照らし直しは本物の_tuple_を読んで決める() {
    let mut f = fixture().await;
    let (area, _) = registered(&f).await;
    let object = format!("area:{area}");
    let there = format!("user:idp/{}-there", unique());
    let absent = format!("user:idp/{}-absent", unique());
    // 1 つは OpenFGA に書けていた（答えだけが来なかった）、1 つは書けていなかった「未」。
    f.write(vec![Fixture::tuple(&there, "viewer", &object)], vec![])
        .await;
    let a =
        f.db.insert_pending("it", "grant", &there, "viewer", &object)
            .await
            .ok()
            .unwrap();
    let b =
        f.db.insert_pending("it", "grant", &absent, "viewer", &object)
            .await
            .ok()
            .unwrap();
    assert!(f.grants.reconcile(std::time::Duration::ZERO).await.unwrap() >= 2);
    assert_eq!(f.db.log_row(a).await.unwrap().unwrap().state, "done");
    assert_eq!(f.db.log_row(b).await.unwrap().unwrap().state, "abandoned");
}

#[tokio::test]
#[ignore = "本物の OpenFGA が要る（CI の job openfga が --ignored で流す）"]
async fn 区分に付いている_tuple_をみな読む() {
    use authzdesk::decider::{Tuple, Tuples};
    let mut f = fixture().await;
    let (area, _) = registered(&f).await;
    let object = format!("area:{area}");
    let id = unique();
    // 1 頁（既定 50 件）を越える数を付け、頁を続けて読むかも見る。
    let viewers: Vec<String> = (0..60).map(|i| format!("user:idp/{id}-v{i:02}")).collect();
    for chunk in viewers.chunks(20) {
        let writes = chunk
            .iter()
            .map(|v| Fixture::tuple(v, "viewer", &object))
            .collect();
        f.write(writes, vec![]).await;
    }
    let editor = format!("user:idp/{id}-e");
    f.write(vec![Fixture::tuple(&editor, "editor", &object)], vec![])
        .await;
    let found = f.openfga.read_object(&object).await.unwrap();
    assert_eq!(found.len(), 62, "{found:?}");
    assert!(found.contains(&Tuple {
        subject: editor.clone(),
        relation: "editor".to_owned(),
        object: object.clone(),
    }));
    assert!(found.iter().any(|t| t.relation == "tenant"));
    assert_eq!(found.iter().filter(|t| t.relation == "viewer").count(), 60);
}
