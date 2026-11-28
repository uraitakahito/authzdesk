//! 付け外しの決まりと記録と照らし直し、登録（偽の OpenFGA）。本物の OpenFGA に当てる試験は tests/openfga.rs。
mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use authzdesk::db::Db;
use authzdesk::grants::{GrantError, Grants, Op, Settled};
use authzdesk::registry::{Added, Registry, RegistryError};
use common::fake::{Fake, FakeTuples};

const AREA: &str = "webcapture/acme/robots-exemptions";
const OBJECT: &str = "area:webcapture/acme/robots-exemptions";
const MANAGER: &str = "user:idp/manager";
const BOB: &str = "user:idp/bob";

struct Setup {
    db: Db,
    tuples: Arc<FakeTuples>,
    grants: Grants,
    registry: Registry,
}

/// 使い手 webcapture（人だけ）・pagetray（アクターも）、組と区分を登録し、`MANAGER` を管理者として許す偽を付けた形。
async fn setup(tuples: FakeTuples) -> Setup {
    let db = Db::open(":memory:").await.unwrap();
    let tuples = Arc::new(tuples);
    // 偽の判定の係: MANAGER の問い（can_manage）だけを許す。
    let decider = Arc::new(Fake {
        allowed: vec![MANAGER.to_owned()],
        ..Fake::default()
    });
    let grants = Grants::new(db.clone(), decider, tuples.clone());
    let registry = Registry::new(db.clone(), tuples.clone(), grants.clone());
    registry.add_app("webcapture", "people").await.unwrap();
    registry.add_app("pagetray", "actors").await.unwrap();
    registry
        .add_tenant("webcapture/acme", "idp:acme-admins")
        .await
        .unwrap();
    registry.add_area(AREA).await.unwrap();
    registry
        .add_tenant("pagetray/ai", "idp:roster")
        .await
        .unwrap();
    registry.add_area("pagetray/ai/pages").await.unwrap();
    Setup {
        db,
        tuples,
        grants,
        registry,
    }
}

#[tokio::test]
async fn 付けると_記録に済みが残り_もう一度付けると変化無し() {
    let s = setup(FakeTuples::default()).await;
    assert_eq!(
        s.grants
            .change(Op::Grant, MANAGER, AREA, "viewer", BOB)
            .await,
        Ok(Settled::Done)
    );
    assert!(s.tuples.has(BOB, "viewer", OBJECT));
    let rows = s.db.log(10).await.unwrap();
    let last = &rows[0];
    assert_eq!(
        (
            last.by.as_str(),
            last.op.as_str(),
            last.subject.as_str(),
            last.relation.as_str(),
            last.object.as_str(),
            last.state.as_str()
        ),
        (MANAGER, "grant", BOB, "viewer", OBJECT, "done")
    );
    assert!(last.settled_at.is_some());

    assert_eq!(
        s.grants
            .change(Op::Grant, MANAGER, AREA, "viewer", BOB)
            .await,
        Ok(Settled::Unchanged)
    );
    assert_eq!(s.db.log(1).await.unwrap()[0].state, "unchanged");

    assert_eq!(
        s.grants
            .change(Op::Revoke, MANAGER, AREA, "viewer", BOB)
            .await,
        Ok(Settled::Done)
    );
    assert!(!s.tuples.has(BOB, "viewer", OBJECT));
    assert_eq!(
        s.grants
            .change(Op::Revoke, MANAGER, AREA, "viewer", BOB)
            .await,
        Ok(Settled::Unchanged)
    );
}

#[tokio::test]
async fn 決まりの順に断り_断った時は記録に行を置かない() {
    let s = setup(FakeTuples::default()).await;
    let before = s.db.log(100).await.unwrap().len();
    let writes = s.tuples.writes.load(Ordering::SeqCst);
    // 管理していない人（区分が在るかも漏らさない: 無い区分でも 403）。
    assert_eq!(
        s.grants.change(Op::Grant, BOB, AREA, "viewer", BOB).await,
        Err(GrantError::NotManager)
    );
    assert_eq!(
        s.grants
            .change(Op::Grant, BOB, "webcapture/acme/no-such", "viewer", BOB)
            .await,
        Err(GrantError::NotManager)
    );
    // 書いてよい関係は viewer・editor だけ。
    for relation in ["manager", "tenant", "app", "can_view"] {
        assert!(
            matches!(
                s.grants
                    .change(Op::Grant, MANAGER, AREA, relation, BOB)
                    .await,
                Err(GrantError::Invalid(_))
            ),
            "{relation}"
        );
    }
    // 人だけの使い手の区分に、アクターの役割は付けない。
    let e = s
        .grants
        .change(Op::Grant, MANAGER, AREA, "editor", "actor_role:tpm#member")
        .await;
    assert!(
        matches!(&e, Err(GrantError::Invalid(why)) if why.contains("人")),
        "{e:?}"
    );
    // 主体の形。
    for subject in ["bob", "user:idp/", "actor:0190", "user:other/x"] {
        assert!(
            matches!(
                s.grants
                    .change(Op::Grant, MANAGER, AREA, "viewer", subject)
                    .await,
                Err(GrantError::Invalid(_))
            ),
            "{subject}"
        );
    }
    // 登録の無い区分（can_manage は通る偽なので、ここまで来る）。
    assert_eq!(
        s.grants
            .change(Op::Grant, MANAGER, "webcapture/acme/no-such", "viewer", BOB)
            .await,
        Err(GrantError::NoSuchArea)
    );
    assert_eq!(s.db.log(100).await.unwrap().len(), before);
    assert_eq!(s.tuples.writes.load(Ordering::SeqCst), writes);
    // アクターも付けられる使い手（柵）には、役割を付けられる。
    assert_eq!(
        s.grants
            .change(
                Op::Grant,
                MANAGER,
                "pagetray/ai/pages",
                "editor",
                "actor_role:tpm#member"
            )
            .await,
        Ok(Settled::Done)
    );
}

#[tokio::test]
async fn 書き込みが落ちても_記録の未が残り_照らし直しで決まる() {
    let s = setup(FakeTuples::default()).await;
    // 書けなかった: 未のまま → 照らしで「やめた」。
    s.tuples.fail_write.store(true, Ordering::SeqCst);
    let e = s
        .grants
        .change(Op::Grant, MANAGER, AREA, "viewer", BOB)
        .await;
    assert!(matches!(e, Err(GrantError::Unavailable(_))), "{e:?}");
    let row = s.db.log(1).await.unwrap().remove(0);
    assert_eq!(row.state, "pending");
    assert!(!s.tuples.has(BOB, "viewer", OBJECT));
    s.tuples.fail_write.store(false, Ordering::SeqCst);
    assert_eq!(s.grants.reconcile(Duration::ZERO).await, Ok(1));
    let row = s.db.log_row(row.id).await.unwrap().unwrap();
    assert_eq!(row.state, "abandoned");

    // 書けたのに答えが来なかった（時間切れ）: 未のまま → 照らしで「済み」。
    s.tuples.lose_reply.store(true, Ordering::SeqCst);
    let e = s
        .grants
        .change(Op::Grant, MANAGER, AREA, "editor", BOB)
        .await;
    assert!(matches!(e, Err(GrantError::Unavailable(_))), "{e:?}");
    let row = s.db.log(1).await.unwrap().remove(0);
    assert_eq!(row.state, "pending");
    assert!(s.tuples.has(BOB, "editor", OBJECT));
    s.tuples.lose_reply.store(false, Ordering::SeqCst);
    assert_eq!(s.grants.reconcile(Duration::ZERO).await, Ok(1));
    assert_eq!(s.db.log_row(row.id).await.unwrap().unwrap().state, "done");
    // 決めた後は、もう照らす行が無い。
    assert_eq!(s.grants.reconcile(Duration::ZERO).await, Ok(0));
}

#[tokio::test]
async fn 置いてから間もない未は_照らさない() {
    let s = setup(FakeTuples::default()).await;
    s.tuples.fail_write.store(true, Ordering::SeqCst);
    let _ = s
        .grants
        .change(Op::Grant, MANAGER, AREA, "viewer", BOB)
        .await;
    assert_eq!(
        s.grants
            .reconcile(authzdesk::grants::RECONCILE_MIN_AGE)
            .await,
        Ok(0)
    );
    assert_eq!(s.db.log(1).await.unwrap()[0].state, "pending");
}

#[tokio::test]
async fn 書いている最中に照らしが走っても_書き終えた後の記録が_openfga_と合う() {
    let s = setup(FakeTuples {
        write_delay: Duration::from_millis(400),
        ..FakeTuples::default()
    })
    .await;
    let writing = {
        let grants = s.grants.clone();
        tokio::spawn(async move { grants.change(Op::Grant, MANAGER, AREA, "viewer", BOB).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    // 書く前の照らし（間合いを 0 にして、わざと走らせる）は、まだ無いので「やめた」と決める。
    assert_eq!(s.grants.reconcile(Duration::ZERO).await, Ok(1));
    assert_eq!(s.db.log(1).await.unwrap()[0].state, "abandoned");
    // 書き終えた側が、読み直して直す。
    assert_eq!(writing.await.unwrap(), Ok(Settled::Done));
    assert!(s.tuples.has(BOB, "viewer", OBJECT));
    let row = s.db.log(1).await.unwrap().remove(0);
    assert_eq!(row.state, "done");
    assert!(row.note.unwrap_or_default().contains("照らし"));
}

#[tokio::test]
async fn 同じ_tuple_の付け外しの途中は_断る() {
    let s = setup(FakeTuples {
        write_delay: Duration::from_millis(400),
        ..FakeTuples::default()
    })
    .await;
    let writing = {
        let grants = s.grants.clone();
        tokio::spawn(async move { grants.change(Op::Grant, MANAGER, AREA, "viewer", BOB).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    // server の付け外し（外す）も、記録の「未」を置く道も、同じ index で断られる（別の接続は下の試験）。
    assert_eq!(
        s.grants
            .change(Op::Revoke, MANAGER, AREA, "viewer", BOB)
            .await,
        Err(GrantError::Busy)
    );
    assert!(matches!(
        s.db.insert_pending("cli:test", "revoke", BOB, "viewer", OBJECT)
            .await,
        Err(authzdesk::db::PendingError::Busy)
    ));
    assert_eq!(writing.await.unwrap(), Ok(Settled::Done));
    // 済んだ後は、外せる。
    assert_eq!(
        s.grants
            .change(Op::Revoke, MANAGER, AREA, "viewer", BOB)
            .await,
        Ok(Settled::Done)
    );
}

#[tokio::test]
async fn 登録は_openfga_を先に書き_流し直しで欠けが直る() {
    let s = setup(FakeTuples::default()).await;
    // 使い手と組と区分の結び付きが、OpenFGA に在る。
    assert!(
        s.tuples
            .has("app:webcapture", "app", "tenant:webcapture/acme")
    );
    assert!(s.tuples.has("tenant:webcapture/acme", "tenant", OBJECT));

    // OpenFGA に書けなければ、表にも足さない。
    s.tuples.fail_write.store(true, Ordering::SeqCst);
    assert!(matches!(
        s.registry.add_tenant("webcapture/beta", "idp:beta").await,
        Err(RegistryError::Unavailable(_))
    ));
    assert_eq!(s.db.tenant_groups("webcapture/beta").await.unwrap(), None);
    s.tuples.fail_write.store(false, Ordering::SeqCst);
    assert_eq!(
        s.registry.add_tenant("webcapture/beta", "idp:beta").await,
        Ok(Added::New)
    );
    assert!(
        s.tuples
            .has("app:webcapture", "app", "tenant:webcapture/beta")
    );

    // 表に在るのに OpenFGA から消えた（途中で落ちた・手で消した）: 流し直すと、両方に在る。
    s.tuples.set.lock().unwrap().clear();
    assert_eq!(
        s.registry
            .add_tenant("webcapture/acme", "idp:acme-admins")
            .await,
        Ok(Added::AlreadyThere)
    );
    assert_eq!(s.registry.add_area(AREA).await, Ok(Added::AlreadyThere));
    assert!(
        s.tuples
            .has("app:webcapture", "app", "tenant:webcapture/acme")
    );
    assert!(s.tuples.has("tenant:webcapture/acme", "tenant", OBJECT));
}

#[tokio::test]
async fn 登録の名と前の登録を確かめる() {
    let s = setup(FakeTuples::default()).await;
    assert_eq!(
        s.registry.add_app("webcapture", "people").await,
        Ok(Added::AlreadyThere)
    );
    assert!(matches!(
        s.registry.add_app("webcapture", "actors").await,
        Err(RegistryError::Invalid(_))
    ));
    for (app, subjects) in [("Web", "people"), ("-x", "people"), ("x", "robots")] {
        assert!(
            matches!(
                s.registry.add_app(app, subjects).await,
                Err(RegistryError::Invalid(_))
            ),
            "{app}"
        );
    }
    assert!(matches!(
        s.registry.add_tenant("nope/acme", "idp:x").await,
        Err(RegistryError::Missing(_))
    ));
    for (tenant, groups) in [
        ("webcapture", "idp:x"),
        ("webcapture/.x", "idp:x"),
        ("webcapture/x", "acme"),
        ("webcapture/x", ""),
    ] {
        assert!(
            matches!(
                s.registry.add_tenant(tenant, groups).await,
                Err(RegistryError::Invalid(_))
            ),
            "{tenant} {groups}"
        );
    }
    assert!(matches!(
        s.registry.add_tenant("webcapture/acme", "idp:other").await,
        Err(RegistryError::Invalid(_))
    ));
    assert!(matches!(
        s.registry.add_area("webcapture/nope/x").await,
        Err(RegistryError::Missing(_))
    ));
    assert!(matches!(
        s.registry.add_area("webcapture/acme").await,
        Err(RegistryError::Invalid(_))
    ));
}

#[tokio::test]
async fn 組の管理者は命令で付け外しし_by_を記録に残す() {
    let s = setup(FakeTuples::default()).await;
    assert_eq!(
        s.registry
            .set_manager(Op::Grant, "webcapture/acme", BOB, "pm")
            .await,
        Ok(Settled::Done)
    );
    assert!(s.tuples.has(BOB, "manager", "tenant:webcapture/acme"));
    let row = s.db.log(1).await.unwrap().remove(0);
    assert_eq!(
        (row.by.as_str(), row.relation.as_str(), row.state.as_str()),
        ("cli:pm", "manager", "done")
    );
    assert_eq!(
        s.registry
            .set_manager(Op::Grant, "webcapture/acme", BOB, "pm")
            .await,
        Ok(Settled::Unchanged)
    );
    // 人だけの使い手の組に、アクターの役割を付けない（組の区分をみな管理できてしまう）。
    assert!(matches!(
        s.registry
            .set_manager(Op::Grant, "webcapture/acme", "actor_role:tpm#member", "pm")
            .await,
        Err(RegistryError::Invalid(_))
    ));
    assert!(matches!(
        s.registry
            .set_manager(Op::Grant, "webcapture/acme", BOB, "")
            .await,
        Err(RegistryError::Invalid(_))
    ));
    assert!(matches!(
        s.registry
            .set_manager(Op::Grant, "webcapture/nope", BOB, "pm")
            .await,
        Err(RegistryError::Missing(_))
    ));
    assert_eq!(
        s.registry
            .set_manager(Op::Revoke, "webcapture/acme", BOB, "pm")
            .await,
        Ok(Settled::Done)
    );
    assert!(!s.tuples.has(BOB, "manager", "tenant:webcapture/acme"));
}

#[tokio::test]
async fn 鍵は使い手の登録の後に出し_判定の資格になる() {
    let s = setup(FakeTuples::default()).await;
    assert!(matches!(
        s.registry.issue_key("nope").await,
        Err(RegistryError::Missing(_))
    ));
    let key = s.registry.issue_key("webcapture").await.unwrap();
    assert!(authzdesk_core::credential::looks_like_key(&key));
    assert_eq!(
        s.db.app_for_key_hash(&authzdesk_core::credential::key_hash(&key))
            .await
            .unwrap()
            .as_deref(),
        Some("webcapture")
    );
    let list = s.db.credentials("webcapture").await.unwrap();
    assert_eq!(list.len(), 1);
    assert!(s.db.revoke_credential_id(list[0].0).await.unwrap());
    assert_eq!(
        s.db.app_for_key_hash(&authzdesk_core::credential::key_hash(&key))
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn tuple_の読み書きが時間切れになれば_unavailable_で返り_未が残る() {
    let s = setup(FakeTuples {
        write_delay: Duration::from_secs(5),
        ..FakeTuples::default()
    })
    .await;
    let grants = s
        .grants
        .clone()
        .with_tuple_timeout(Duration::from_millis(200));
    let started = std::time::Instant::now();
    let e = grants.change(Op::Grant, MANAGER, AREA, "viewer", BOB).await;
    assert!(matches!(e, Err(GrantError::Unavailable(_))), "{e:?}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(s.db.log(1).await.unwrap()[0].state, "pending");
}

#[tokio::test]
async fn 照らしが先に決めた後に_書き込みの答えが落ちても_読み直して直す() {
    let s = setup(FakeTuples {
        write_delay: Duration::from_millis(400),
        ..FakeTuples::default()
    })
    .await;
    // 書けたのに答えが来ない形。
    s.tuples.lose_reply.store(true, Ordering::SeqCst);
    let writing = {
        let grants = s.grants.clone();
        tokio::spawn(async move { grants.change(Op::Grant, MANAGER, AREA, "viewer", BOB).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(s.grants.reconcile(Duration::ZERO).await, Ok(1));
    assert_eq!(s.db.log(1).await.unwrap()[0].state, "abandoned");
    let e = writing.await.unwrap();
    assert!(matches!(e, Err(GrantError::Unavailable(_))), "{e:?}");
    // OpenFGA には在るので、記録も済みに直っている（照らしは、もう未でない行を見ない）。
    assert!(s.tuples.has(BOB, "viewer", OBJECT));
    assert_eq!(s.db.log(1).await.unwrap()[0].state, "done");
}

#[tokio::test]
async fn 照らしは_読めない行があっても_後ろの行を決める() {
    let s = setup(FakeTuples::default()).await;
    s.tuples.fail_write.store(true, Ordering::SeqCst);
    // 古い方の行（読めない）と、新しい方の行。
    let _ = s
        .grants
        .change(Op::Grant, MANAGER, AREA, "viewer", BOB)
        .await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    let _ = s
        .grants
        .change(Op::Grant, MANAGER, AREA, "editor", BOB)
        .await;
    s.tuples.fail_write.store(false, Ordering::SeqCst);
    *s.tuples.bad_read.lock().unwrap() = Some(authzdesk::decider::Tuple {
        subject: BOB.to_owned(),
        relation: "viewer".to_owned(),
        object: OBJECT.to_owned(),
    });
    assert_eq!(s.grants.reconcile(Duration::ZERO).await, Ok(1));
    let rows = s.db.log(2).await.unwrap();
    assert_eq!(
        (rows[0].relation.as_str(), rows[0].state.as_str()),
        ("editor", "abandoned")
    );
    assert_eq!(
        (rows[1].relation.as_str(), rows[1].state.as_str()),
        ("viewer", "pending")
    );
}

#[tokio::test]
async fn 形の違う区分の名は_openfga_に訊く前に_400() {
    let s = setup(FakeTuples::default()).await;
    for area in [
        "webcapture/acme/Bad Name",
        "webcapture/_acme/x",
        "webcapture",
        "",
    ] {
        let e = s
            .grants
            .change(Op::Grant, MANAGER, area, "viewer", BOB)
            .await;
        assert!(matches!(e, Err(GrantError::Invalid(_))), "{area}: {e:?}");
    }
}

#[tokio::test]
async fn 組の名は_定義と同じ形だけを受ける() {
    let s = setup(FakeTuples::default()).await;
    for tenant in ["webcapture/_acme", "webcapture/.acme"] {
        assert!(
            matches!(
                s.registry.add_tenant(tenant, "idp:x").await,
                Err(RegistryError::Invalid(_))
            ),
            "{tenant}"
        );
    }
    assert_eq!(
        s.registry.add_tenant("webcapture/-x_y.z", "idp:x").await,
        Ok(Added::New)
    );
}

#[tokio::test]
async fn 別の接続が置いた未も_同じ_index_で断られる() {
    let path = std::env::temp_dir().join(format!("authzdesk-grants-{}.db", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    let _ = tokio::fs::remove_file(&path).await;
    let a = Db::open(&path).await.unwrap();
    let b = Db::open(&path).await.unwrap();
    a.insert_pending("user:idp/m", "grant", BOB, "viewer", OBJECT)
        .await
        .ok()
        .unwrap();
    assert!(matches!(
        b.insert_pending("cli:test", "revoke", BOB, "viewer", OBJECT)
            .await,
        Err(authzdesk::db::PendingError::Busy)
    ));
    let _ = tokio::fs::remove_file(&path).await;
}
