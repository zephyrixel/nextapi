//! Disposable databases for command and transaction boundaries.
use super::*;
use ::ledger::{Adjustment, MeterSpec, charge::usd};
use application::finance::Reconciliation as _;
use application::operations::{ReportCommands as _, SettingsCommands as _};
use application::subscriptions::Write as _;
use commerce::{Offers, Place, Placed, Quote};
use gateway::AcceptedJob;
use gateway::media::{PollClaim, ResultData, VideoQueue};

mod catalog_boundaries;
mod checkout;
mod notifications;

fn quote() -> Quote {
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
    }
}

type TestResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

async fn setup(name: &str) -> TestResult<PgPools> {
    let port = std::env::var("M0_PG_PORT")?;
    let endpoint = format!("postgresql://postgres@127.0.0.1:{port}");
    let admin = PgPool::connect(&format!("{endpoint}/postgres")).await?;
    sqlx::query(&format!("CREATE DATABASE {name} TEMPLATE template0"))
        .execute(&admin)
        .await?;
    let storage = PgPools::connect(&format!("{endpoint}/{name}")).await?;
    storage.installation().migrate().await?;
    storage
        .installation()
        .initialize(&[("admin".into(), "a".into()), ("member".into(), "b".into())])
        .await?;
    Ok(storage)
}

fn operation(key: &str, value: u8) -> WriteMeta {
    WriteMeta::console(key.into(), vec![value; 32])
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn factor_consumption_rechecks_time_and_invalidates_previous_sessions() -> TestResult {
    let db = setup("synthetic_factor").await?;
    let identity = db.identity();
    let member = identity.login("member").await?;
    let session = access::session::SessionRequest::authenticated(
        member.id,
        member.revision,
        member.password_generation,
    );
    let previous = [7; 32];
    identity.issue_request(&session, &previous).await?;
    let factors = db.factors();
    factors
        .enroll(
            member.id,
            member.password_generation,
            b"synthetic-enrollment".to_vec(),
        )
        .await?;
    let pending = || factors.factor(Some(member.id), None, true);
    let mut stale = pending().await?.unwrap();
    stale.step -= 1;
    assert!(matches!(
        factors.consume_factor(stale, None, false).await,
        Err(Error::Authentication)
    ));
    assert!(!factors.enabled(member.id).await?);
    identity.load(&previous).await?;

    // A period can end between the two database reads. Retry only at that boundary.
    let current = pending().await?.unwrap();
    let step = current.step;
    match factors.consume_factor(current, None, false).await {
        Err(Error::Authentication) => {
            let next = pending().await?.unwrap();
            assert!(next.step > step);
            factors.consume_factor(next, None, false).await?;
        }
        result => {
            result?;
        }
    }
    assert!(factors.enabled(member.id).await?);
    assert!(matches!(
        identity.load(&previous).await,
        Err(Error::Authentication)
    ));
    assert!(matches!(
        identity.issue_request(&session, &[8; 32]).await,
        Err(Error::Authentication)
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn refresh_consumes_one_session_and_checks_generation_under_lock() -> TestResult {
    use access::session::SessionRequest;
    let db = setup("session_refresh").await?;
    let identity = db.identity();
    let member = identity.login("member").await?;
    let initial =
        SessionRequest::authenticated(member.id, member.revision, member.password_generation);
    let actor = identity.issue_request(&initial, &[1; 32]).await?;
    let refresh = SessionRequest::refresh(&actor, vec![1; 32]);
    let lifetime_and_time = || {
        sqlx::query_as::<_, (bool, bool)>(
            "SELECT CASE WHEN authenticated_at IS NOT NULL
                     THEN expires_at = authenticated_at + interval '8 hours'
                     ELSE expires_at BETWEEN now() + interval '7 hours 59 minutes'
                                         AND now() + interval '8 hours'
                END, authenticated_at IS NOT NULL
         FROM sessions WHERE user_id=$1",
        )
        .bind(actor.id)
        .fetch_one(&identity.ordinary)
    };
    assert_eq!(lifetime_and_time().await?, (true, true));
    let (first, second) = tokio::join!(
        identity.issue_request(&refresh, &[2; 32]),
        identity.issue_request(&refresh, &[3; 32])
    );
    let current = match (first, second) {
        (Ok(_), Err(Error::Authentication)) => vec![2; 32],
        (Err(Error::Authentication), Ok(_)) => vec![3; 32],
        _ => panic!("exactly one refresh can consume the previous session"),
    };
    assert!(matches!(
        identity.load(&[1; 32]).await,
        Err(Error::Authentication)
    ));
    assert_eq!(lifetime_and_time().await?, (true, false));
    sqlx::query("UPDATE users SET password_generation=password_generation+1 WHERE id=$1")
        .bind(actor.id)
        .execute(&identity.ordinary)
        .await?;
    let stale = SessionRequest::refresh(&actor, current.clone());
    assert!(matches!(
        identity.issue_request(&stale, &[4; 32]).await,
        Err(Error::Authentication)
    ));
    assert!(matches!(
        identity.issue_request(&initial, &[5; 32]).await,
        Err(Error::Authentication)
    ));
    assert_eq!(identity.load(&current).await?.id, actor.id);
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn disabled_mail_allows_replay_but_never_enqueues_another_report() -> TestResult {
    use application::{operations::test_report, write::Failure};
    let db = setup("report_replay").await?;
    let identity = db.identity();
    let admin = identity.login("admin").await?;
    let actor = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                admin.id,
                admin.revision,
                admin.password_generation,
            ),
            &[7; 32],
        )
        .await?;
    sqlx::query("INSERT INTO report_preferences(owner_id,enabled,hour_utc) VALUES($1,true,0)")
        .bind(actor.id)
        .execute(&identity.ordinary)
        .await?;
    let commands = db.operation_commands();
    let meta = || operation("synthetic-report", 1);
    assert_eq!(
        test_report(&commands, &actor, meta(), false).await,
        Err(Failure::Denied)
    );
    let saved = test_report(&commands, &actor, meta(), true)
        .await
        .map_err(Error::from)?;
    assert_eq!(
        test_report(&commands, &actor, meta(), false).await,
        Ok(saved)
    );
    assert_eq!(
        test_report(&commands, &actor, operation("synthetic-report", 2), false).await,
        Err(Failure::Conflict)
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ops_mail WHERE owner_id=$1 AND kind='test'")
            .bind(actor.id)
            .fetch_one(&identity.ordinary)
            .await?;
    assert_eq!(count, 1);
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn write_operations_bind_their_own_permission_and_replay_namespace() -> TestResult {
    let storage = setup("operation_scope").await?;
    let identity = storage.identity();
    let member = identity.login("member").await?;
    sqlx::query("UPDATE users SET scopes=ARRAY['moderation'] WHERE id=$1")
        .bind(member.id)
        .execute(&storage.admission().ordinary)
        .await?;
    let actor = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                member.id,
                member.revision,
                member.password_generation,
            ),
            b"operation-scope",
        )
        .await?;
    let commands = storage.operation_commands();
    let results = storage.operation_results();
    let metadata = || operation("same-key", 1);
    let preference = || application::operations::Preference {
        enabled: false,
        hour_utc: 0,
    };

    let saved = commands
        .change_report(&actor, metadata(), Some(preference()))
        .await
        .map_err(Error::from)?;
    assert_eq!(
        commands
            .change_report(&actor, metadata(), Some(preference()))
            .await
            .map_err(Error::from)?,
        saved
    );
    assert_eq!(
        results
            .operation((
                member.id.try_into()?,
                "moderation".into(),
                "same-key".into()
            ))
            .await
            .map_err(Error::from)?,
        saved
    );
    assert!(matches!(
        commands
            .request_backup(AuthenticatedWrite::new(&actor, metadata()))
            .await,
        Err(application::write::Failure::Stale)
    ));
    assert!(matches!(
        commands.replay_test_report(&actor, metadata()).await,
        Err(application::write::Failure::Stale)
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn session_and_adjustment_authority() -> TestResult {
    let storage = setup("authority").await?;
    let admission = storage.admission();
    let identity = storage.identity();
    let reconciliation = storage.reconciliation();
    let operation_results = storage.operation_results();
    let payouts = storage.payouts();
    let adjustments = storage.adjustments();
    let admin = identity.login("admin").await?;
    let member = identity.login("member").await?;
    identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                admin.id,
                admin.revision,
                admin.password_generation,
            ),
            b"session",
        )
        .await?;
    let actor = identity.load(b"session").await?;
    let change = |who: &access::session::Login, owner: i64, amount: &str| Adjustment {
        actor: who.id.try_into().unwrap(),
        authority_revision: who.revision,
        owner: owner.try_into().unwrap(),
        reason: "correction".into(),
        original: None,
        change: usd(amount).unwrap(),
    };
    let adjust = |input| async {
        adjustments
            .clone()
            .adjust((operation("credit", 1), input))
            .await
            .map_err(Error::from)
    };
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
        .fetch_one(&admission.ordinary)
        .await?;
    let mut wrong_owner = change(&admin, admin.id, "-1");
    wrong_owner.original = Some(settlement.try_into()?);
    assert!(matches!(
        adjustments
            .clone()
            .adjust((operation("undo", 2), wrong_owner))
            .await
            .map_err(Error::from),
        Err(Error::Missing)
    ));
    let different = change(&admin, member.id, "2");
    assert!(matches!(
        adjustments
            .clone()
            .adjust((operation("credit", 2), different))
            .await
            .map_err(Error::from),
        Err(Error::Conflict)
    ));
    let replay = || Command::by(operation("credit", 1), &actor, "adjust", None);
    assert_eq!(operation_results.replay(replay()).await?, Some(id.get()));
    assert!(matches!(
        storage
            .operation_results()
            .operation((member.id.try_into()?, "adjust".into(), "credit".into()))
            .await
            .map_err(Error::from),
        Err(Error::Missing)
    ));
    let wallets = reconciliation
        .reconcile(&actor)
        .await
        .map_err(Error::from)?;
    assert_eq!(wallets.len(), 2);
    assert!(wallets.iter().all(|w| w.matched));
    sqlx::query("UPDATE users SET revision=revision+1 WHERE id=$1")
        .bind(admin.id)
        .execute(&admission.ordinary)
        .await?;
    assert!(matches!(
        identity.load(b"session").await,
        Err(Error::Authentication)
    ));
    assert!(matches!(credit().await, Err(Error::Stale)));
    assert!(matches!(
        operation_results.replay(replay()).await,
        Err(Error::Stale)
    ));
    use application::keys::{Keys, NewGrant};
    let grant = NewGrant {
        group: 10,
        label: "old".into(),
        expiry: None,
        quota: None,
        address_policy: vec![],
    };
    let cmd = || AuthenticatedWrite::new(&actor, operation("stale", 3));
    assert!(matches!(
        storage.keys().create_key(cmd(), grant, b"old").await,
        Err(application::write::Failure::Stale)
    ));
    assert!(matches!(
        payouts
            .cash_out((cmd(), usd("1")?, commerce::rebate::Destination::Wallet))
            .await,
        Err(application::write::Failure::Stale)
    ));
    assert!(matches!(
        adjustments
            .clone()
            .adjust((operation("stale", 3), change(&admin, member.id, "2")))
            .await
            .map_err(Error::from),
        Err(Error::Stale)
    ));
    sqlx::query("UPDATE users SET admin=false WHERE id=$1")
        .bind(admin.id)
        .execute(&admission.ordinary)
        .await?;
    let current = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                admin.id,
                admin.revision + 1,
                admin.password_generation,
            ),
            b"new",
        )
        .await?;
    assert!(!current.admin && current.require("adjust").is_err());
    sqlx::query("UPDATE sessions SET expires_at=now()")
        .execute(&admission.ordinary)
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
    .fetch_one(&admission.ordinary)
    .await?;
    assert_eq!(counts, (1, 1, 1, 1));
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn subscription_replay_keeps_the_original_plan() -> TestResult {
    let storage = setup("renewal").await?;
    let admission = storage.admission();
    let identity = storage.identity();
    let subscriptions = storage.subscriptions();
    let admin = identity.login("admin").await?;
    let member = identity.login("member").await?;
    let user = member.id.try_into()?;
    let group = 10.try_into()?;
    sqlx::query(
        "WITH g AS (INSERT INTO groups(id,name) VALUES(10,'local') RETURNING id)
                 INSERT INTO memberships(user_id,group_id) SELECT $1,id FROM g",
    )
    .bind(member.id)
    .execute(&admission.ordinary)
    .await?;
    let daily = usd("2")?;
    let grant = async |actor: &access::session::Login, key: &str, days: u8| {
        let command = AuthenticatedWrite {
            actor: actor.id,
            revision: actor.revision,
            meta: operation(key, days),
        };
        let plan = commerce::subscription::Grant {
            user,
            group,
            days: days.into(),
            timezone: "UTC".into(),
            daily: daily.clone(),
            weekly: None,
            monthly: None,
        };
        subscriptions
            .subscribe(command, plan)
            .await
            .map_err(Error::from)
    };
    assert!(matches!(grant(&member, "self", 1).await, Err(Error::Stale)));
    assert!(matches!(
        grant(&admin, "invalid", 0).await,
        Err(Error::Invalid)
    ));
    let (id, revision) = grant(&admin, "initial", 1).await?;
    let renew = || grant(&admin, "renew", 1);
    let (first, replay) = tokio::try_join!(renew(), renew())?;
    assert_eq!(first, (id, revision + 1));
    assert_eq!(first, replay);
    assert!(matches!(
        grant(&admin, "renew", 2).await,
        Err(Error::Conflict)
    ));
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM operations),
                (SELECT count(*) FROM subscription_periods WHERE subscription_id=$1),
                (SELECT count(*) FROM audit a JOIN outbox o ON o.source=a.id
                 WHERE a.action='subscribe' AND a.subject=$1)",
    )
    .bind(id.get())
    .fetch_one(&admission.ordinary)
    .await?;
    assert_eq!(counts, (2, 2, 2));

    use application::subscriptions::Read as _;
    let read = storage.entitlements();
    let plans = read
        .subscriptions(Some(user), Some(group), None)
        .await
        .map_err(Error::from)?;
    assert_eq!(plans.len(), 1);
    assert_eq!((plans[0].id, plans[0].revision), first);
    let detail = read.subscription_detail(id).await.map_err(Error::from)?;
    assert_eq!(detail.windows.len(), 1);
    assert_eq!(plans[0].windows[0].ends_at, detail.windows[0].ends_at);
    assert!(detail.valid_until > detail.windows[0].ends_at);
    assert!(
        read.subscriptions(None, None, Some(id))
            .await
            .map_err(Error::from)?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn placement_serializes_quota_and_replays_before_repricing() -> TestResult {
    let storage = setup("placement").await?;
    let admission = storage.admission();
    let identity = storage.identity();
    let orders = storage.orders();
    let member = identity.login("member").await?;
    let db = &admission.ordinary;
    sqlx::query(
        "INSERT INTO product_publications(method,product,base_revision,revision,title,bonus_minor,enabled)
         VALUES ('stripe','credit','1',11,'Published',50,true)",
    )
    .execute(db)
    .await?;
    let place = Place {
        buyer: member.id.try_into()?,
        authority_revision: member.revision,
        product_id: "credit".into(),
        product_revision: "11:1".into(),
        method: "stripe".into(),
    };
    let offers = |limit| Offers::Published(vec![(quote(), limit)]);
    let base = Place {
        product_revision: "1".into(),
        ..place.clone()
    };
    assert!(matches!(
        orders
            .place(operation("base", 1), &base, offers(None))
            .await,
        Err(Error::Denied)
    ));
    assert!(matches!(
        orders
            .place(operation("empty", 1), &place, Offers::Published(vec![]))
            .await,
        Err(Error::Denied)
    ));
    let buy = |key| orders.place(operation(key, 1), &place, offers(Some(200)));
    let (a, b) = tokio::join!(buy("a"), buy("b"));
    let (key, won, lost) = if a.is_ok() { ("a", a, b) } else { ("b", b, a) };
    assert!(matches!(lost, Err(Error::Denied)));
    let Placed::New {
        order,
        offer: Some(0),
        ..
    } = won?
    else {
        panic!("expected a new checkout")
    };
    sqlx::query("UPDATE product_publications SET enabled=false")
        .execute(db)
        .await?;
    assert!(matches!(
        orders
            .place(operation("closed", 1), &place, offers(None))
            .await,
        Err(Error::Denied)
    ));
    assert_eq!(
        orders
            .place(operation(key, 1), &place, Offers::Published(vec![]))
            .await?,
        Placed::Existing(order)
    );
    let other = Place {
        product_id: "other".into(),
        ..place.clone()
    };
    let stale = Place {
        authority_revision: 0,
        ..place.clone()
    };
    assert!(matches!(
        orders.place(operation(key, 2), &other, offers(None)).await,
        Err(Error::Conflict)
    ));
    assert!(matches!(
        orders
            .place(operation("old", 1), &stale, offers(None))
            .await,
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

async fn media_storage(database: &str, platform: &str) -> TestResult<PgPools> {
    let storage = setup(database).await?;
    sqlx::raw_sql(&format!("SELECT setval('entity_id',1000);
        UPDATE wallets SET booked=100;
        INSERT INTO groups(id,name) VALUES(10,'local');
        INSERT INTO channels VALUES(10,'{platform}');
        INSERT INTO routes(id,group_id,model) VALUES(11,10,'media');
        INSERT INTO memberships(user_id,group_id,price_factor) SELECT id,10,1.25 FROM users WHERE name='member';
        INSERT INTO grants(id,user_id,group_id,digest,label) SELECT 14,user_id,10,'key','invoke' FROM memberships;
        INSERT INTO prices(id,group_id,model,unit_price,starts_at,ends_at,dimension)
            VALUES (12,10,'media',2,now()-interval '1 hour',now()+interval '1 day','images'),
                   (15,10,'media',1,now()-interval '1 hour',now()+interval '1 day','video');
        INSERT INTO accounts(id,name,enabled,cost_multiplier,platform)
            VALUES(13,'primary',true,0.5,'{platform}'),(16,'cheaper',true,0.4,'{platform}');
        INSERT INTO account_groups VALUES(13,10),(16,10);
        INSERT INTO capacity VALUES('account',13,1,100),('account',16,1,100);
        INSERT INTO account_authorizations(account_id,provider,sealed,health,expires_at,next_check)
            SELECT id,'provider','material','healthy',now()+interval '1 day',now()+interval '1 hour' FROM accounts;"))
        .execute(&storage.admission().ordinary).await?;
    Ok(storage)
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn reports_scope_before_pagination() -> TestResult {
    let storage = media_storage("reports", "gemini").await?;
    let db = &storage.admission().ordinary;
    let member: i64 = sqlx::query_scalar(
        "INSERT INTO inbox(owner_id,kind,resource_id,bucket)
         SELECT id,'low_balance',id,now() FROM users WHERE name='member' RETURNING owner_id",
    )
    .fetch_one(db)
    .await?;
    let user = member.try_into()?;
    let group = 10.try_into()?;
    sqlx::raw_sql(
        "INSERT INTO groups(id,name) VALUES(20,'empty');
         INSERT INTO capacity_samples VALUES(now(),0,0,9,0,2),(now(),10,0,3,0,1);
         INSERT INTO inbox(owner_id,kind,resource_id,bucket)
           SELECT id,'low_balance',n,now() FROM users CROSS JOIN generate_series(1,101) n
           WHERE name='admin';",
    )
    .execute(db)
    .await?;

    use application::monitoring::Reports;
    let metrics = &storage.monitoring();
    assert_eq!(
        metrics.load(None, &[]).await.map_err(Error::from)?.accounts,
        2
    );
    assert_eq!(
        metrics
            .load(Some(20.try_into()?), &[])
            .await
            .map_err(Error::from)?
            .accounts,
        0
    );
    assert!(matches!(
        metrics.load(Some(30.try_into()?), &[]).await,
        Err(application::write::Failure::Missing)
    ));
    assert_eq!(
        metrics.samples(Some(group)).await.map_err(Error::from)?[0].capacity,
        3
    );
    assert_eq!(
        metrics.samples(None).await.map_err(Error::from)?[0].capacity,
        9
    );
    use application::signals::UserSignals;
    let inbox = storage
        .user_signals()
        .signals(user)
        .await
        .map_err(Error::from)?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].resource_id, member);
    let channels = storage.members().member_channels(user).await?;
    assert_eq!(channels[0].group_id.get(), 10);
    assert_eq!(storage.account_reports().cost_report(group).await?.len(), 2);
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn single_connection_batch_is_atomic() -> TestResult {
    let storage = media_storage("batch", "gemini").await?;
    let admission = storage.admission();
    let media_jobs = storage.media_jobs();
    let db = &admission.ordinary;
    sqlx::query("ALTER TABLE image_jobs ADD CONSTRAINT first_only CHECK(call_id=batch_id)")
        .execute(db)
        .await?;
    let inv = admission
        .authenticate(b"key", std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    // Occupy all but one ordinary connection. Only the second item fails.
    let busy = futures_util::future::try_join_all(
        (1..db.options().get_max_connections()).map(|_| db.acquire()),
    )
    .await?;
    let enqueue = || {
        media_jobs.enqueue(
            operation("batch", 1),
            inv.clone(),
            gateway::media::ImageBatch {
                alias: "media",
                count: 2,
                source: gateway::media::ImageSource::Provider {
                    provider: "provider",
                    protocol: "gemini_batch",
                    upstream: "media",
                    sealed: vec![1],
                },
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
    let first = enqueue().await?;
    assert_eq!(first, enqueue().await?);
    drop(busy);
    let batch: (i64, bool) = sqlx::query_as(
        "SELECT count(*),bool_and(model='media' AND price_factor=1.25 AND account_id=16)
        FROM image_jobs j JOIN calls c ON c.id=j.call_id JOIN quotes q ON q.id=c.id",
    )
    .fetch_one(db)
    .await?;
    assert_eq!(batch, (2, true));

    use gateway::media::{BatchQueue, BatchTask, ImageClaim, ImageQueue, ImageSubmission};
    let call = first.try_into()?;
    assert!(
        gateway::MediaJobs::produce(&media_jobs, async |job| {
            assert_eq!(job.call, call);
            media_jobs.index_batch_input(first, "input").await.unwrap();
            Ok(ImageSubmission::Batch("remote".into()))
        })
        .await?
    );
    assert!(matches!(
        media_jobs.submitted_batch(call, "replacement").await,
        Err(Error::Stale)
    ));
    let poll = async || -> Result<ImageClaim> {
        let job = media_jobs.remote_batch().await?.unwrap();
        let BatchTask::Poll { remote, until } = job.task else {
            panic!("expected poll")
        };
        assert_eq!(remote, "remote");
        Ok(ImageClaim::Poll { call, until })
    };
    let stale = poll().await?;
    sqlx::query("UPDATE batch_files SET next_poll=now()")
        .execute(db)
        .await?;
    let claim = poll().await?;
    let publish = |claim| media_jobs.publish_image(claim, Ok(vec![1, 2, 3]));
    for invalid in [ImageClaim::Sending(call), stale] {
        assert!(matches!(publish(invalid).await, Err(Error::Stale)));
    }

    // Fail settlement after the output update. Neither mutation may escape.
    sqlx::query("ALTER TABLE calls ADD CONSTRAINT unsettled CHECK(state<>'settled')")
        .execute(db)
        .await?;
    assert!(matches!(publish(claim).await, Err(Error::Invalid)));
    let states: (String,String,bool) = sqlx::query_as(
        "SELECT j.state,c.state,j.output IS NULL FROM image_jobs j JOIN calls c ON c.id=j.call_id WHERE c.id=$1"
    ).bind(first).fetch_one(db).await?;
    assert_eq!(states, ("sending".into(), "running".into(), true));
    sqlx::query("ALTER TABLE calls DROP CONSTRAINT unsettled")
        .execute(db)
        .await?;
    publish(claim).await?;
    assert!(matches!(publish(claim).await, Err(Error::Stale)));
    let jobs = media_jobs
        .batch(&inv, first, gateway::media::ImageAction::Cancel)
        .await?;
    assert_eq!(
        [jobs[0].task.state.name(), jobs[1].task.state.name()],
        ["completed", "cancelled"]
    );
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn media_handoff_and_uncertain_submission() -> TestResult {
    let storage = media_storage("video", "openai").await?;
    let admission = storage.admission();
    let catalog = storage.catalog();
    let media_jobs = storage.media_jobs();
    let db = &admission.ordinary;
    for key in ["accepted", "uncertain"] {
        let inv = admission
            .authenticate(b"key", std::net::Ipv4Addr::LOCALHOST.into(), false)
            .await?;
        let call = inv.id;
        let plan = catalog
            .catalog_for(inv.group, "media", None, MeterSpec::VIDEO)
            .await?
            .into_plan(inv, false, 2, None)
            .map_err(|_| Error::Denied)?;
        let start = || {
            media_jobs.start_media(
                operation(key, 2),
                &plan,
                "provider",
                "media",
                gateway::media::admission::MediaOperation::Video,
                None,
            )
        };
        let (id, fresh) = start().await?;
        assert!(fresh);
        let handoff = |remote| media_jobs.handoff(AcceptedJob { call, remote });
        let remote = if key == "accepted" {
            let winner = match tokio::join!(handoff("first"), handoff("other")) {
                (Ok(()), Err(Error::Missing)) => "first",
                (Err(Error::Missing), Ok(())) => "other",
                result => panic!("expected one binding, got {result:?}"),
            };
            assert!(matches!(
                media_jobs
                    .finish_media(
                        PollClaim {
                            call,
                            generation: 0
                        },
                        ResultData::Rejected
                    )
                    .await,
                Err(Error::Stale)
            ));
            // SQLx queues the stale transaction's rollback on drop. Wait for its
            // row lock before testing the worker's nonblocking SKIP LOCKED claim.
            let due: bool = sqlx::query_scalar(
                "SELECT next_poll <= clock_timestamp() FROM media_jobs WHERE call_id=$1 FOR UPDATE",
            )
            .bind(id)
            .fetch_one(db)
            .await?;
            assert!(due);
            let (reserved, old) = media_jobs.reserve_poll().await?.unwrap();
            assert_eq!(reserved, id);
            sqlx::query("UPDATE media_jobs SET next_poll=now() WHERE call_id=$1")
                .bind(id)
                .execute(db)
                .await?;
            assert!(
                gateway::MediaJobs::poll_video(&media_jobs, async |job| {
                    assert_eq!(job.remote_id.as_deref(), Some(winner));
                    assert!(matches!(
                        media_jobs
                            .finish_media(
                                PollClaim {
                                    call,
                                    generation: old
                                },
                                ResultData::Rejected
                            )
                            .await,
                        Err(Error::Stale)
                    ));
                    Some(ResultData::Unknown)
                })
                .await?
            );
            Some(winner)
        } else {
            assert!(
                !gateway::MediaJobs::submit_video(&media_jobs, call, async {
                    Err(gateway::media::Failure::Unknown)
                })
                .await?
            );
            None
        };
        let replay =
            gateway::MediaJobs::launch::<_, (), Error>(&media_jobs, call, start(), async |_| {
                panic!("replay dispatched")
            })
            .await?;
        assert_eq!(replay.id, id);
        assert!(replay.dispatch.is_none());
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

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn delegated_replay_keeps_its_scope_across_tasks() -> TestResult {
    use application::mcp::{self, Grants, Sessions};
    const TOOL: &str = "admin_update_user_balance";
    let storage = setup("delegations").await?;
    let admission = storage.admission();
    let identity = storage.identity();
    let mcp = storage.mcp();
    let adjustments = storage.adjustments();
    let user = identity.login("admin").await?;
    let admin = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                user.id,
                user.revision,
                user.password_generation,
            ),
            b"admin",
        )
        .await?;
    let owner = identity.login("member").await?.id.try_into()?;
    let redirect = "https://example.invalid/callback";
    mcp.register_mcp("test", "test", &[redirect.into()])
        .await
        .map_err(Error::from)?;
    let grant = async |n: u8| -> Result<i64> {
        mcp.approve_mcp(
            &admin,
            mcp::Approval {
                client: "test",
                redirect,
                challenge: "test",
                code: &[n],
                scopes: &[TOOL.into()],
            },
        )
        .await?;
        let exchange = mcp::Exchange::Code {
            redirect,
            challenge: "test",
        };
        mcp.exchange_mcp("test", exchange, &[n], &[n], &[n + 2])
            .await?;
        let id = mcp.mcp_access(&[n]).await?.delegation;
        mcp.open_mcp(id, &[n], &[n], "test").await?;
        mcp.resume_mcp(id, &[n], &[n], None, true, false).await?;
        Ok(id)
    };
    let (a, b) = tokio::try_join!(grant(1), grant(2))?;
    let post = |delegation, n| {
        let op = operation("same", 1).delegated(access::delegation::Binding {
            delegation,
            tool: TOOL,
            session: vec![n],
            access: vec![n],
        });
        let input = Adjustment {
            actor: admin.id.try_into().unwrap(),
            authority_revision: admin.revision,
            owner,
            change: usd("1").unwrap(),
            reason: "correction".into(),
            original: None,
        };
        let writer = adjustments.clone();
        tokio::spawn(async move { writer.adjust((op, input)).await.map_err(Error::from) })
    };
    let (one, two) = tokio::try_join!(post(a, 1), post(b, 2))?;
    let (one, two) = (one?, two?);
    assert_ne!(one, two);
    let previous: i64 =
        sqlx::query_scalar("SELECT result_id FROM operations WHERE operation_id=$1")
            .bind(format!("mcp/{a}/{TOOL}/same"))
            .fetch_one(&admission.ordinary)
            .await?;
    assert_eq!(one.get(), previous);
    mcp.revoke_mcp(Some((admin.id, a)), None, None)
        .await
        .map_err(Error::from)?;
    assert!(matches!(post(a, 1).await?, Err(Error::Forbidden)));
    assert_eq!(post(b, 2).await??, two);
    Ok(())
}

#[tokio::test]
async fn moderation_distinguishes_scope_evidence_and_mode() {
    use gateway::invoke::Rejection;
    use gateway::moderation::{
        Input, Mode, ModerationDecision::*, Policy, Screening, Subject, Unavailable,
    };
    let invocation = gateway::chat::Invocation {
        id: 1.try_into().unwrap(),
        user: 2.try_into().unwrap(),
        group: 3.try_into().unwrap(),
        channel: None,
        grant: 4.try_into().unwrap(),
        dedicated: false,
        revision: 1,
    };
    let subject = || Subject {
        invocation: &invocation,
        account: None,
        blocked: false,
        exempt: false,
    };
    let mut policy = Policy {
        group: 5.try_into().unwrap(),
        mode: Mode::Block,
        threshold: 5000,
        sample_bps: 10000,
        excluded: vec![],
        scan_images: false,
    };
    assert_eq!(policy.screen(subject(), 0), Screening::Deny);
    policy.group = invocation.group;
    assert_eq!(policy.screen(subject(), 0), Screening::Inline);
    let input = || Input {
        text: "example",
        image: None,
        words: &[],
    };
    let assess = async |p: &Policy, fact| {
        p.inspect(input(), true, |_| std::future::ready(fact))
            .await
            .decision
    };
    let pass = assess(&policy, Ok(4999)).await;
    assert!(pass.admit().is_ok() && !pass.notifiable());
    let hit = assess(&policy, Ok(5000)).await;
    assert_eq!(hit.admit(), Err(Rejection::Forbidden));
    assert!(hit.notifiable());
    let unknown = assess(&policy, Err(Unavailable::Detector)).await;
    assert_eq!(unknown.admit(), Err(Rejection::Upstream));
    assert!(!unknown.notifiable());
    assert_eq!(policy.overload().decision.admit(), Err(Rejection::Capacity));
    let image = Input {
        image: Some("image"),
        ..input()
    };
    assert_eq!(
        policy
            .inspect(image, true, |_| async { panic!() })
            .await
            .decision,
        Review
    );
    policy.mode = Mode::Observe;
    assert_eq!(policy.screen(subject(), 0), Screening::Background);
    assert_eq!(assess(&policy, Ok(5000)).await, Observe);
    let overload = policy.overload();
    assert!(overload.decision.admit().is_ok());
    assert_eq!(overload.events[0].decision, Unknown(Unavailable::Overload));
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn last_promotion_use_is_awarded_once() -> TestResult {
    let store = setup("promotion_final_use").await?;
    let admin = store.identity().login("admin").await?;
    let member = store.identity().login("member").await?;
    let db = &store.admission().ordinary;
    sqlx::query(
        "INSERT INTO promotions(id,label,digest,domain,reward,starts_at,ends_at,use_limit)
        VALUES(nextval('entity_id'),'single use',$1,'example.org',1,now()-interval '1 minute',
               now()+interval '1 minute',1)",
    )
    .bind(b"single-use".as_slice())
    .execute(db)
    .await?;
    let award = async |user| {
        let mut tx = db.begin().await?;
        match promotions::PgPromotions::award_promotion(&mut tx, user, "example.org", b"single-use")
            .await
        {
            Ok(()) => {
                tx.commit().await?;
                Ok(true)
            }
            Err(Error::Denied) => Ok(false),
            Err(err) => Err(err),
        }
    };
    let (left, right) = tokio::try_join!(award(admin.id), award(member.id))?;
    assert_ne!(left, right);
    let recorded: (i32, i64) =
        sqlx::query_as("SELECT used,(SELECT count(*) FROM promotion_uses) FROM promotions")
            .fetch_one(db)
            .await?;
    assert_eq!(recorded, (1, 1));
    assert!(matches!(
        store
            .promotions()
            .promotion_reward("example.org", b"single-use")
            .await,
        Err(Error::Denied)
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn operator_reports_keep_one_daily_mail_and_stop_after_the_fifth_attempt() -> TestResult {
    let storage = setup("daily_operator_notice").await?;
    let db = &storage.admission().ordinary;
    let admin = storage.identity().login("admin").await?;
    sqlx::query("UPDATE users SET verified_email='operator@synthetic.invalid' WHERE id=$1")
        .bind(admin.id)
        .execute(db)
        .await?;
    sqlx::query("INSERT INTO report_preferences(owner_id,enabled,hour_utc) VALUES($1,true,0)")
        .bind(admin.id)
        .execute(db)
        .await?;
    storage.operations().schedule_reports().await?;
    storage.operations().schedule_reports().await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM ops_mail WHERE kind='daily'")
        .fetch_one(db)
        .await?;
    assert_eq!(count, 1);
    sqlx::query("UPDATE ops_mail SET attempts=4 WHERE kind='daily'")
        .execute(db)
        .await?;
    let notice = storage
        .operations()
        .next_notice()
        .await?
        .expect("daily report");
    assert_eq!(notice.attempts, 5);
    assert_eq!(notice.detail, "Previous UTC day, 0 requests, 0 errors");
    storage.operations().sent_notice(&notice, false).await?;
    let state: String = sqlx::query_scalar("SELECT state FROM ops_mail WHERE id=$1")
        .bind(notice.id)
        .fetch_one(db)
        .await?;
    assert_eq!(state, "failed");
    assert!(storage.operations().next_notice().await?.is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn tariff_projection_preserves_the_distinct_discovery_and_grant_amounts() -> TestResult {
    let storage = setup("tariff_projection").await?;
    let db = &storage.admission().ordinary;
    let member = storage.identity().login("member").await?;
    sqlx::raw_sql(include_str!("../../tests/fixtures/accounting.sql"))
        .execute(db)
        .await?;
    let material = b"tariff-grant";
    sqlx::query("INSERT INTO grants(id,user_id,group_id,digest,label) VALUES (14,$1,10,$2,'test')")
        .bind(member.id)
        .bind(material.as_slice())
        .execute(db)
        .await?;
    sqlx::raw_sql(
        "INSERT INTO tariffs VALUES (10,7,false,true,now()-interval '1 minute');
         INSERT INTO tariff_periods VALUES
             (10,7,'group','UTC',false,0,1440,1.00000001),
             (10,7,'channel','UTC',false,0,1440,1.00000001);",
    )
    .execute(db)
    .await?;
    let group = 10.try_into()?;
    let tariffs = storage.tariffs();
    let tariff = tariffs.tariff(group).await?;
    assert_eq!(tariff.revision, Some(7));
    assert_eq!(tariff.periods[0].layer, "channel");
    assert_eq!(tariffs.time_price(group, None).await?.0, usd("1.00000002")?);
    let (usage, tariff, exact) = storage
        .usage()
        .grant_usage(material, std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    assert_eq!(usage.price_factor, "1.25000000");
    assert_eq!(tariff.revision, Some(7));
    assert_eq!(exact, "1.0000000200000001");
    let ip = std::net::Ipv4Addr::LOCALHOST.into();
    assert!(matches!(
        storage.admission().authenticate(material, ip, true).await,
        Err(Error::Denied)
    ));
    assert!(matches!(
        storage.usage().grant_usage(material, ip, true).await,
        Err(Error::Denied)
    ));
    sqlx::query("INSERT INTO routes(id,group_id,model,adapter) VALUES (41,10,'synthetic-route','antigravity')")
        .execute(db).await?;
    assert!(
        storage
            .admission()
            .authenticate(material, ip, true)
            .await?
            .dedicated
    );
    assert_eq!(
        storage
            .usage()
            .grant_usage(material, ip, true)
            .await?
            .0
            .grant_id,
        14
    );
    sqlx::query("DELETE FROM routes WHERE id=41")
        .execute(db)
        .await?;
    sqlx::query("UPDATE grants SET address_policy=ARRAY['192.0.2.0/24'::cidr] WHERE id=14")
        .execute(db)
        .await?;
    assert!(matches!(
        storage.admission().authenticate(material, ip, true).await,
        Err(Error::Authentication)
    ));
    assert!(matches!(
        storage.usage().grant_usage(material, ip, false).await,
        Err(Error::Authentication)
    ));
    assert!(matches!(
        application::images::Jobs::owner(&storage.media_jobs(), member.id, 14, ip).await,
        Err(application::write::Failure::Missing)
    ));
    let models = storage
        .catalog()
        .models(member.id, &[10], MeterSpec::TOKENS)
        .await?;
    assert_eq!(models.len(), 1);
    assert!(models[0].factor.is_none());
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn member_changes_preserve_distinct_grant_and_subscription_effects() -> TestResult {
    let storage = setup("member_effects").await?;
    let identity = storage.identity();
    let admin = identity.login("admin").await?;
    let actor = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                admin.id,
                admin.revision,
                admin.password_generation,
            ),
            b"admin",
        )
        .await?;
    let member = identity.login("member").await?;
    let db = &storage.admission().ordinary;
    sqlx::raw_sql(
        "INSERT INTO groups(id,name) VALUES (10,'kept'),(11,'removed');
         INSERT INTO memberships(user_id,group_id,rpm_override)
         SELECT id,g,17 FROM users CROSS JOIN (VALUES (10),(11)) selected(g) WHERE name='member';
         INSERT INTO grants(id,user_id,group_id,digest,label,active)
         SELECT 100+group_id,user_id,group_id,group_id::text::bytea,'test',group_id=10 FROM memberships;
         INSERT INTO subscriptions(id,user_id,group_id,timezone,anchor,valid_until)
         SELECT 200+group_id,user_id,group_id,'UTC',now()-interval '2 days',
             CASE WHEN group_id=11 THEN now()-interval '1 day' ELSE now()+interval '1 day' END
         FROM memberships;",
    ).execute(db).await?;
    use application::members::Manage;
    let member_admin = storage.member_admin();
    let write = |key| AuthenticatedWrite::new(&actor, operation(key, 1));
    let change = |revision, groups, capacity| {
        application::members::Change::checked(
            vec![(member.id.try_into().unwrap(), revision)],
            groups,
            capacity,
            None,
        )
        .ok()
        .unwrap()
    };
    let grant_state = |id| {
        sqlx::query_as::<_, (bool, bool, i64)>(
            "SELECT active,revoked,revision FROM grants WHERE id=$1",
        )
        .bind(id)
        .fetch_one(db)
    };
    let revoked = |id| {
        sqlx::query_scalar::<_, bool>(
            "SELECT revoked_at IS NOT NULL FROM subscriptions WHERE id=$1",
        )
        .bind(id)
        .fetch_one(db)
    };

    let revision = member.revision;
    member_admin
        .change_members(write("capacity"), change(revision, None, Some(1)))
        .await
        .map_err(Error::from)?;
    assert_eq!(grant_state(111_i64).await?, (false, false, 1));
    assert!(!revoked(211_i64).await?);
    let replace = || change(revision + 1, Some(vec![10.try_into().unwrap()]), None);
    member_admin
        .change_members(write("replace"), replace())
        .await
        .map_err(Error::from)?;
    member_admin
        .change_members(write("replace"), replace())
        .await
        .map_err(Error::from)?;
    let retained: Vec<(i64, Option<i32>)> =
        sqlx::query_as("SELECT group_id,rpm_override FROM memberships WHERE user_id=$1")
            .bind(member.id)
            .fetch_all(db)
            .await?;
    assert_eq!(retained, [(10, Some(17))]);
    assert_eq!(grant_state(111).await?, (false, true, 2));
    assert!(revoked(211).await?);

    identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                member.id,
                revision + 2,
                member.password_generation,
            ),
            b"member",
        )
        .await?;
    member_admin
        .set_enabled(write("disable"), member.id, revision + 2, false)
        .await
        .map_err(Error::from)?;
    assert!(matches!(
        identity.load(b"member").await,
        Err(Error::Authentication | Error::Missing)
    ));
    assert_eq!(grant_state(110).await?, (false, false, 2));
    assert!(!revoked(210).await?);
    member_admin
        .set_enabled(write("enable"), member.id, revision + 3, true)
        .await
        .map_err(Error::from)?;
    assert_eq!(grant_state(110).await?, (false, false, 2));
    member_admin
        .maintain_member(write("delete"), member.id, revision + 4, None)
        .await
        .map_err(Error::from)?;
    assert_eq!(grant_state(110).await?, (false, true, 3));
    assert!(!revoked(210).await?);
    Ok(())
}
