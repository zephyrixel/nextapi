//! Disposable databases for command and transaction boundaries.
use super::*;
use ::ledger::{Adjustment, MeterSpec, charge::usd};
use commerce::{Offers, Place, Placed, Quote};
use gateway::AcceptedJob;
use production::ResultData;

type TestResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

async fn setup(name: &str) -> TestResult<PgStorage> {
    let port = std::env::var("M0_PG_PORT")?;
    let endpoint = format!("postgresql://postgres@127.0.0.1:{port}");
    let admin = PgPool::connect(&format!("{endpoint}/postgres")).await?;
    sqlx::query(&format!("CREATE DATABASE {name} TEMPLATE template0"))
        .execute(&admin)
        .await?;
    let storage = PgStorage::connect(&format!("{endpoint}/{name}")).await?;
    storage.store.migrate().await?;
    storage
        .store
        .initialize(
            &[("admin".into(), "a".into()), ("member".into(), "b".into())],
            &[1; 32],
        )
        .await?;
    Ok(storage)
}

fn operation(key: &str, value: u8) -> Operation {
    Operation {
        key: key.into(),
        digest: vec![value; 32],
    }
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn session_and_adjustment_authority() -> TestResult {
    let PgStorage {
        store,
        identity,
        adjustments,
        ..
    } = setup("authority").await?;
    let admin = store.login("admin").await?;
    let member = store.login("member").await?;
    store
        .issue(admin.id, admin.revision, b"session", None, None)
        .await?;
    let actor = identity.load(b"session").await?;
    let change = |who: &accounts::Login, owner: i64, amount: &str| Adjustment {
        actor: who.id.try_into().unwrap(),
        authority_revision: who.revision,
        owner: owner.try_into().unwrap(),
        reason: "correction".into(),
        original: None,
        change: usd(amount).unwrap(),
    };
    let adjust = |input| adjustments.adjust(operation("credit", 1), input);
    assert!(matches!(
        adjust(change(&member, member.id, "1")).await,
        Err(Error::Stale)
    ));
    assert!(matches!(
        adjust(change(&admin, member.id, "0")).await,
        Err(Error::Invalid)
    ));
    let credit = || adjust(change(&admin, member.id, "1"));
    let (id, replay) = tokio::try_join!(credit(), credit())?;
    assert_eq!(id, replay);
    let settlement: i64 = sqlx::query_scalar("SELECT settlement_id FROM adjustments WHERE id=$1")
        .bind(id.get())
        .fetch_one(&store.ordinary)
        .await?;
    let mut wrong_owner = change(&admin, admin.id, "-1");
    wrong_owner.original = Some(settlement.try_into()?);
    assert!(matches!(
        adjustments.adjust(operation("undo", 2), wrong_owner).await,
        Err(Error::Missing)
    ));
    let different = change(&admin, member.id, "2");
    assert!(matches!(
        adjustments.adjust(operation("credit", 2), different).await,
        Err(Error::Conflict)
    ));
    let wallets = store.reconcile(&actor).await?;
    assert_eq!(wallets.len(), 2);
    assert!(wallets.iter().all(|w| w.matched));
    sqlx::query("UPDATE users SET revision=revision+1 WHERE id=$1")
        .bind(admin.id)
        .execute(&store.ordinary)
        .await?;
    assert!(matches!(
        identity.load(b"session").await,
        Err(Error::Authentication)
    ));
    assert!(matches!(credit().await, Err(Error::Stale)));
    assert!(matches!(
        adjustments
            .adjust(operation("stale", 3), change(&admin, member.id, "2"))
            .await,
        Err(Error::Stale)
    ));
    sqlx::query("UPDATE users SET admin=false WHERE id=$1")
        .bind(admin.id)
        .execute(&store.ordinary)
        .await?;
    let current = store
        .issue(admin.id, admin.revision + 1, b"new", None, None)
        .await?;
    assert!(!current.admin && current.require("adjust").is_err());
    sqlx::query("UPDATE sessions SET expires_at=now()")
        .execute(&store.ordinary)
        .await?;
    assert!(matches!(
        identity.load(b"new").await,
        Err(Error::Authentication)
    ));
    let counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM entries),
        (SELECT count(*) FROM operations), (SELECT count(*) FROM audit WHERE action='adjust'),
        (SELECT sum(booked)::bigint FROM wallets)",
    )
    .fetch_one(&store.ordinary)
    .await?;
    assert_eq!(counts, (1, 1, 1, 1));
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn placement_serializes_quota_and_replays_before_repricing() -> TestResult {
    let PgStorage { store, orders, .. } = setup("placement").await?;
    let member = store.login("member").await?;
    let db = &store.ordinary;
    sqlx::query(
        "INSERT INTO product_publications(method,product,base_revision,revision,title,bonus_minor,enabled)
         VALUES ('stripe','credit','1',11,'Published',50,true)",
    )
    .execute(db)
    .await?;
    let place = Place {
        buyer: member.id.try_into()?,
        authority_revision: member.revision,
        product_id: "credit",
        product_revision: "11:1",
        method: "stripe",
    };
    let offers = |limit| {
        Offers::Published(vec![(
            Quote {
                product_id: "credit".into(),
                product_revision: "1".into(),
                title: "Credit".into(),
                principal_minor: 200,
                bonus_minor: 0,
                rate_ppm: 0,
                fee_bps: 0,
                timeout_minutes: 30,
                instance_id: 6,
                merchant: "merchant".into(),
                revision: 7,
                currency: "USD".into(),
                minor: 200,
            },
            limit,
        )])
    };
    let base = Place {
        product_revision: "1",
        ..place
    };
    assert!(matches!(
        orders.place(operation("base", 1), base, offers(None)).await,
        Err(Error::Denied)
    ));
    assert!(matches!(
        orders
            .place(operation("empty", 1), place, Offers::Published(vec![]))
            .await,
        Err(Error::Denied)
    ));
    let buy = |key| orders.place(operation(key, 1), place, offers(Some(200)));
    let (a, b) = tokio::join!(buy("a"), buy("b"));
    let (key, won, lost) = if a.is_ok() { ("a", a, b) } else { ("b", b, a) };
    assert!(matches!(lost, Err(Error::Denied)));
    let Placed::New {
        order,
        offer: Some(0),
    } = won?
    else {
        panic!("expected a new checkout")
    };
    sqlx::query("UPDATE product_publications SET enabled=false")
        .execute(db)
        .await?;
    assert!(matches!(
        orders
            .place(operation("closed", 1), place, offers(None))
            .await,
        Err(Error::Denied)
    ));
    assert_eq!(
        orders
            .place(operation(key, 1), place, Offers::Published(vec![]))
            .await?,
        Placed::Existing(order)
    );
    let other = Place {
        product_id: "other",
        ..place
    };
    let stale = Place {
        authority_revision: 0,
        ..place
    };
    assert!(matches!(
        orders.place(operation(key, 2), other, offers(None)).await,
        Err(Error::Conflict)
    ));
    assert!(matches!(
        orders.place(operation("old", 1), stale, offers(None)).await,
        Err(Error::Stale)
    ));
    let frozen: Vec<(i64, i64, String, String)> = sqlx::query_as(
        "SELECT o.minor_units,e.minor,e.product_revision,e.title
         FROM orders o JOIN external_checkouts e ON o.id=e.order_id",
    )
    .fetch_all(db)
    .await?;
    assert_eq!(frozen, [(250, 200, "11:1".into(), "Published".into())]);
    Ok(())
}

async fn media_storage(database: &str) -> TestResult<PgStorage> {
    let storage = setup(database).await?;
    sqlx::raw_sql("SELECT setval('entity_id',1000);
        UPDATE wallets SET booked=100;
        INSERT INTO groups(id,name) VALUES(10,'local');
        INSERT INTO channels VALUES(10,'openai');
        INSERT INTO routes(id,group_id,model) VALUES(11,10,'media');
        INSERT INTO memberships(user_id,group_id,price_factor) SELECT id,10,1.25 FROM users WHERE name='member';
        INSERT INTO grants(id,user_id,group_id,digest,label) SELECT 14,user_id,10,'key','invoke' FROM memberships;
        INSERT INTO prices(id,group_id,model,unit_price,starts_at,ends_at,dimension)
            VALUES (12,10,'media',2,now()-interval '1 hour',now()+interval '1 day','images'),
                   (15,10,'media',1,now()-interval '1 hour',now()+interval '1 day','video');
        INSERT INTO accounts(id,name,enabled,cost_multiplier,platform)
            VALUES(13,'primary',true,0.5,'openai'),(16,'cheaper',true,0.4,'openai');
        INSERT INTO account_groups VALUES(13,10),(16,10);
        INSERT INTO capacity VALUES('account',13,1,100),('account',16,1,100);
        INSERT INTO account_authorizations(account_id,provider,sealed,health,expires_at,next_check)
            SELECT id,'provider','material','healthy',now()+interval '1 day',now()+interval '1 hour' FROM accounts;")
        .execute(&storage.store.ordinary).await?;
    Ok(storage)
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn single_connection_batch_is_atomic() -> TestResult {
    let store = media_storage("batch").await?.store;
    let db = &store.ordinary;
    sqlx::query("ALTER TABLE image_jobs ADD CONSTRAINT first_only CHECK(call_id=batch_id)")
        .execute(db)
        .await?;
    let inv = store
        .authenticate(b"key", std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    // Occupy all but one ordinary connection. Only the second item fails.
    let busy = futures_util::future::try_join_all(
        (1..db.options().get_max_connections()).map(|_| db.acquire()),
    )
    .await?;
    let enqueue = || {
        store.enqueue_batch(
            operation("batch", 1).command(inv.user, "generate_image"),
            inv.clone(),
            media::Batch {
                alias: "media",
                provider: "provider",
                protocol: "images",
                upstream: "media",
                count: 2,
                sealed: vec![1],
            },
        )
    };
    assert!(matches!(enqueue().await, Err(Error::Invalid)));
    let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM image_jobs),
        (SELECT count(*) FROM calls),(SELECT count(*) FROM operations),(SELECT count(*) FROM holds),
        (SELECT sum(held)::bigint FROM wallets)",
    )
    .fetch_one(db)
    .await?;
    assert_eq!(counts, (0, 0, 0, 0, 0));
    sqlx::query("ALTER TABLE image_jobs DROP CONSTRAINT first_only")
        .execute(db)
        .await?;
    enqueue().await?;
    drop(busy);
    let batch: (i64, bool) = sqlx::query_as(
        "SELECT count(*),bool_and(model='media' AND price_factor=1.25 AND account_id=16)
        FROM image_jobs j JOIN calls c ON c.id=j.call_id JOIN quotes q ON q.id=c.id",
    )
    .fetch_one(db)
    .await?;
    assert_eq!(batch, (2, true));
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn media_handoff_and_uncertain_submission() -> TestResult {
    let PgStorage {
        store,
        catalog,
        media_jobs,
        ..
    } = media_storage("video").await?;
    let db = &store.ordinary;
    for key in ["accepted", "uncertain"] {
        let inv = store
            .authenticate(b"key", std::net::Ipv4Addr::LOCALHOST.into(), false)
            .await?;
        let call = inv.id;
        let user = inv.user;
        let cmd = || {
            let mut cmd = operation(key, 2).command(user, "video");
            cmd.target = Some(call.get());
            cmd
        };
        let plan = catalog
            .catalog_for(inv.group, "media", None, MeterSpec::VIDEO)
            .await?
            .into_plan(inv, false, 2, None)?;
        let start = || store.start_media(cmd(), &plan, "provider", "media", "generations", None);
        let (id, fresh) = start().await?;
        assert!(fresh);
        let handoff = |remote| media_jobs.handoff(AcceptedJob { call, remote });
        let (remote, claim) = if key == "accepted" {
            let winner = match tokio::join!(handoff("first"), handoff("other")) {
                (Ok(()), Err(Error::Missing)) => "first",
                (Err(Error::Missing), Ok(())) => "other",
                result => panic!("expected one binding, got {result:?}"),
            };
            let (_, old) = store.poll_media(Some(id)).await?.unwrap();
            sqlx::query("UPDATE media_jobs SET next_poll=now() WHERE call_id=$1")
                .bind(id)
                .execute(db)
                .await?;
            let (_, current) = store.poll_media(Some(id)).await?.unwrap();
            assert!(matches!(
                store.finish_media(id, old, ResultData::Rejected).await,
                Err(Error::Stale)
            ));
            (Some(winner), current)
        } else {
            (None, 0)
        };
        store.finish_media(id, claim, ResultData::Unknown).await?;
        assert_eq!(start().await?, (id, false));
        assert!(matches!(handoff("late").await, Err(Error::Missing)));
        let state: (Option<String>, String, bool) = sqlx::query_as(
            "SELECT remote_id,c.state,next_poll IS NULL
             FROM media_jobs j JOIN calls c ON c.id=j.call_id WHERE c.id=$1",
        )
        .bind(id)
        .fetch_one(db)
        .await?;
        assert_eq!(state, (remote.map(String::from), "review".into(), true));
    }
    Ok(())
}
