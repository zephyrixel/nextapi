//! Last-slot and settlement races against the same disposable database as D0.
use application::{usage::Resolution, write::AuthenticatedWrite};
use gateway::chat::{Finish, Invocation, Lease, Plan, Proof, ServiceTier, Start, Usage};
use sqlx::PgPool;
use std::{sync::Arc, time::Duration};
use storage::{PgCatalog, PgIdentity, PgLeases, PgOutputBinding, PgPools, StorageError};
use tokio::task::JoinSet;

async fn chat_plan(
    catalog: &PgCatalog,
    invocation: Invocation,
    bound: u32,
) -> Result<Plan, StorageError> {
    catalog
        .catalog_for(invocation.group, "chat", None, ledger::MeterSpec::TOKENS)
        .await?
        .into_plan(invocation, false, bound, None)
        .map_err(|_| StorageError::Denied)
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn one_permit_one_debit_and_no_resurrection() -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = format!(
        "postgresql://127.0.0.1:{}/postgres?user=postgres",
        std::env::var("M0_PG_PORT")?
    );
    let db = PgPool::connect(&endpoint).await?;
    let storage = PgPools::connect(&endpoint).await?;
    let admission = storage.admission();
    let identity = storage.identity();
    let installation = storage.installation();
    let catalog = storage.catalog();
    let leases = storage.leases();
    let output_binding = storage.output_binding();
    let hold_changes = storage.hold_changes();
    let settlement = storage.settlement();
    let review = storage.review();
    let recovery = storage.recovery();
    let usage = storage.usage();
    let store = Arc::new(admission.clone());
    installation.migrate().await?;
    let material = rand::random::<[u8; 32]>();
    installation
        .initialize(
            &[("owner".into(), hex::encode(rand::random::<[u8; 32]>()))],
            &material,
        )
        .await?;
    sqlx::raw_sql(
        "UPDATE wallets SET booked=100;
        INSERT INTO groups(id,name) VALUES(10,'local');
        INSERT INTO channels VALUES(10,'simulated');
        INSERT INTO routes(id,group_id,model) VALUES(11,10,'chat');
        INSERT INTO memberships SELECT id,10 FROM users;
        INSERT INTO prices VALUES(12,10,'chat',1,now()-interval '1 hour',now()+interval '1 day');
        INSERT INTO accounts VALUES(13,'primary',true,0.5);
        INSERT INTO account_groups VALUES(13,10);
        INSERT INTO capacity VALUES('account',13,1,100);
        INSERT INTO hard_limits(id,scope_kind,scope_id,dimension,ceiling)
          VALUES(15,'invocation',14,'5h',48),(16,'platform',1,'day',48),(17,'account',13,'week',48);
        SELECT setval('entity_id',100);",
    )
    .execute(&db)
    .await?;
    sqlx::query("INSERT INTO grants(id,user_id,group_id,digest,label) SELECT 14,id,10,$1,'invoke' FROM users")
        .bind(material.as_slice()).execute(&db).await?;

    // Two independent admissions may create the same platform window.
    // Both must see its id, and a hit must not allocate another one.
    let platform =
        || sqlx::query_scalar::<_, Vec<i64>>("SELECT hard_windows(NULL,10,NULL)").fetch_one(&db);
    let (first, second) = tokio::try_join!(platform(), platform())?;
    assert_eq!(first.len(), 1);
    assert_eq!(first, second);
    let sequence =
        || sqlx::query_scalar::<_, i64>("SELECT last_value FROM entity_id").fetch_one(&db);
    let before = sequence().await?;
    assert_eq!(platform().await?, first);
    assert_eq!(sequence().await?, before);

    // Freeze a candidate, then change its economics on a separate connection.
    // Rechecking the row under lock must leave no call, slot or hold behind.
    sqlx::query("UPDATE groups SET min_margin_bps=1000 WHERE id=10")
        .execute(&db)
        .await?;
    let invocation = store
        .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    let mut mismatched = catalog
        .catalog_for(invocation.group, "chat", None, ledger::MeterSpec::TOKENS)
        .await?;
    mismatched.route.meter = ledger::MeterSpec::VIDEO_TOKENS;
    let wrong = mismatched
        .into_plan(invocation.clone(), false, 30, None)
        .map_err(|_| StorageError::Denied)?;
    assert!(matches!(
        admission.admit(wrong.attempt(None), None).await,
        Err(StorageError::Stale)
    ));
    let stale = chat_plan(&catalog, invocation, 30).await?;
    // Invalidate eligibility after planning, even without a group revision change.
    sqlx::query("UPDATE groups SET privacy_providers='{}' WHERE id=10")
        .execute(&db)
        .await?;
    assert!(matches!(
        admission.admit(stale.attempt(None), None).await,
        Err(StorageError::Stale)
    ));
    sqlx::query("UPDATE groups SET privacy_providers=NULL WHERE id=10")
        .execute(&db)
        .await?;
    let mut writer = db.begin().await?;
    sqlx::query("UPDATE accounts SET cost_multiplier=1 WHERE id=13")
        .execute(&mut *writer)
        .await?;
    let (result, commit) =
        tokio::join!(admission.admit(stale.attempt(None), None), writer.commit());
    commit?;
    assert!(!matches!(result, Ok(Start::Granted(_))));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM slot")
            .fetch_one(&db)
            .await?,
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM calls")
            .fetch_one(&db)
            .await?,
        0
    );
    sqlx::raw_sql("UPDATE accounts SET cost_multiplier=0.5 WHERE id=13;UPDATE groups SET min_margin_bps=0 WHERE id=10").execute(&db).await?;
    let mut starts = JoinSet::new();
    for _ in 0..16 {
        let store = store.clone();
        let admission = admission.clone();
        let catalog = catalog.clone();
        starts.spawn(async move {
            let identity = store
                .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
                .await?;
            let plan = chat_plan(&catalog, identity, 30).await?;
            admission.admit(plan.attempt(None), None).await
        });
    }
    let mut granted = vec![];
    for result in starts.join_all().await {
        if let Start::Granted(p) = result? {
            granted.push(p.lease())
        }
    }
    assert_eq!(granted.len(), 1);
    // A socket turn is claimed before the capacity check. Even that write
    // must roll back when the account is full.
    let queued = catalog
        .catalog_for(
            stale.invocation().group,
            "chat",
            None,
            ledger::MeterSpec::TOKENS,
        )
        .await?
        .into_plan(stale.invocation().clone(), true, 30, Some(vec![1; 32]))
        .map_err(|_| StorageError::Denied)?;
    assert!(matches!(
        admission.admit(queued.attempt(None), None).await?,
        Start::Full { .. }
    ));
    let buckets =
        || sqlx::query_scalar::<_, i64>("SELECT sum(used) FROM rpm_buckets").fetch_one(&db);
    assert_eq!(buckets().await?, 3);
    let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM socket_turns), (SELECT count(*) FROM calls),
                (SELECT count(*) FROM attempts), (SELECT count(*) FROM holds), (SELECT count(*) FROM slot)",
    ).fetch_one(&db).await?;
    assert_eq!(counts, (0, 1, 1, 1, 2));
    let lease = granted[0];
    // One atom short cannot fund the increase. At the exact boundary,
    // two concurrent requests must debit only the six-unit difference.
    sqlx::query("UPDATE wallets SET booked=35.99999999")
        .execute(&db)
        .await?;
    assert!(matches!(
        hold_changes.extend_hold(lease, 36, None).await,
        Err(StorageError::Denied)
    ));
    let held = || sqlx::query_scalar::<_, bool>("SELECT held=30 FROM wallets").fetch_one(&db);
    assert!(held().await?);
    sqlx::query("UPDATE wallets SET booked=36")
        .execute(&db)
        .await?;
    let (first, replay) = tokio::join!(
        hold_changes.extend_hold(lease, 36, None),
        hold_changes.extend_hold(lease, 36, None)
    );
    first?;
    replay?;
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT held=booked FROM wallets")
            .fetch_one(&db)
            .await?
    );
    sqlx::query("UPDATE wallets SET booked=100")
        .execute(&db)
        .await?;
    assert!(matches!(
        hold_changes.extend_hold(lease, 49, None).await,
        Err(StorageError::Denied)
    ));
    sqlx::query("UPDATE grants SET active=false WHERE id=14")
        .execute(&db)
        .await?;
    assert!(matches!(
        hold_changes.extend_hold(lease, 40, None).await,
        Err(StorageError::Denied)
    ));
    sqlx::query("UPDATE grants SET active=true WHERE id=14")
        .execute(&db)
        .await?;
    let windows = "SELECT count(*),sum(held)::int,sum(used)::int FROM quota_windows";
    let limits = || sqlx::query_as::<_, (i64, i32, i32)>(windows).fetch_one(&db);
    assert_eq!(limits().await?, (3, 108, 0));
    // An older/lower target cannot shrink the locked high-water mark.
    hold_changes.extend_hold(lease, 30, None).await?;
    assert_eq!(limits().await?, (3, 108, 0));
    // No extra money is needed for this repeated bound. A new policy
    // still forbids continuing on a hold that never reserved that window.
    sqlx::query("INSERT INTO hard_limits(id,scope_kind,scope_id,dimension,ceiling) VALUES(20,'account',13,'day',10)")
        .execute(&db).await?;
    assert!(matches!(
        hold_changes.extend_hold(lease, 36, None).await,
        Err(StorageError::Stale)
    ));
    sqlx::query("DELETE FROM hard_limits WHERE id=20")
        .execute(&db)
        .await?;
    output_binding.bind(lease).await?;
    // Even with no additional money, a bound source has one cumulative meter.
    let prefix = Usage {
        cache_written: None,
        cached_input: Some(4),
        tier: None,
        total: 14,
        input: Some(10),
    };
    hold_changes.extend_hold(lease, 36, Some(prefix)).await?;
    hold_changes.extend_hold(lease, 36, Some(prefix)).await?;
    let checkpoints = || {
        sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT count(*),max(o.evidence_no),max(o.units) FROM observations o
             JOIN attempts a ON a.id=o.attempt_id WHERE a.call_id=$1 AND o.source='checkpoint'",
        )
        .bind(lease.call.get())
        .fetch_one(&db)
    };
    assert_eq!(checkpoints().await?, (1, 36, 14));
    for (bound, total, input) in [(36, 15, 10), (40, 14, 10), (40, 37, 10), (40, 23, 9)] {
        assert!(matches!(
            hold_changes
                .extend_hold(
                    lease,
                    bound,
                    Some(Usage {
                        cache_written: None,
                        cached_input: Some(4),
                        tier: None,
                        total,
                        input: Some(input)
                    })
                )
                .await,
            Err(StorageError::Conflict)
        ));
    }
    for altered in [
        Usage {
            tier: Some(ServiceTier::Flex),
            ..prefix
        },
        Usage {
            cache_written: None,
            cached_input: Some(3),
            ..prefix
        },
        Usage {
            cache_written: None,
            cached_input: None,
            ..prefix
        },
    ] {
        assert!(matches!(
            hold_changes.extend_hold(lease, 36, Some(altered)).await,
            Err(StorageError::Conflict)
        ));
    }
    let cmd = Finish {
        lease,
        proof: Proof::Complete(Usage {
            cache_written: None,
            cached_input: Some(4),
            tier: None,
            total: 18,
            input: Some(10),
        }),
        cause: "metered",
    };
    for proof in [Proof::NotSent, Proof::Rejected] {
        assert!(matches!(
            settlement
                .finish_native(Finish { proof, ..cmd }, None, None)
                .await,
            Err(StorageError::Conflict)
        ));
    }
    // A provider's final meter has the same floor as a late review.
    for (total, input, tier, cached_input) in [
        (13, Some(10), None, Some(4)),
        (18, Some(9), None, Some(4)),
        (18, None, None, None),
        (18, Some(10), None, Some(5)),
        (18, Some(10), Some(ServiceTier::Flex), Some(4)),
    ] {
        let invalid = Finish {
            proof: Proof::Complete(Usage {
                total,
                input,
                tier,
                cache_written: None,
                cached_input,
            }),
            ..cmd
        };
        assert!(matches!(
            settlement.finish_native(invalid, None, None).await,
            Err(StorageError::Conflict)
        ));
    }
    sqlx::raw_sql("ALTER TABLE entries ADD CONSTRAINT force_rollback CHECK(false)")
        .execute(&db)
        .await?;
    assert!(settlement.finish_native(cmd, None, None).await.is_err());
    let check = "SELECT booked::int,held::int,(SELECT count(*) FROM entries),(SELECT count(*) FROM slot) FROM wallets";
    let facts = || sqlx::query_as::<_, (i32, i32, i64, i64)>(check).fetch_one(&db);
    assert_eq!(facts().await?, (100, 36, 0, 2));
    sqlx::query("ALTER TABLE entries DROP CONSTRAINT force_rollback")
        .execute(&db)
        .await?;
    let mut finishes = JoinSet::new();
    for _ in 0..16 {
        let settlement = settlement.clone();
        finishes.spawn(async move { settlement.finish_native(cmd, None, None).await });
    }
    // Either the last checkpoint and its extension commit together, or
    // settlement fences both. In either order the final debit is exactly 18.
    let next = Usage {
        total: 16,
        ..prefix
    };
    let (extension, results) = tokio::join!(
        hold_changes.extend_hold(lease, 40, Some(next)),
        finishes.join_all()
    );
    for result in results {
        result?
    }
    let expected = match extension {
        Ok(()) => (2, 40, 16),
        Err(StorageError::Stale) => (1, 36, 14),
        Err(e) => return Err(e.into()),
    };
    assert_eq!(checkpoints().await?, expected);
    let (_, bound, _) = expected;
    let settled: bool = sqlx::query_scalar(
        "SELECT NOT h.active AND h.extended_to=$2 AND c.units=18 AND c.amount=18
         FROM calls c JOIN holds h USING(id) WHERE c.id=$1",
    )
    .bind(lease.call.get())
    .bind(bound)
    .fetch_one(&db)
    .await?;
    assert!(settled);
    assert_eq!(facts().await?, (82, 0, 1, 0));
    assert_eq!(limits().await?, (3, 0, 54));
    assert!(hold_changes.extend_hold(lease, 42, None).await.is_err());
    for (input, tier, cached_input) in [
        (11, None, Some(4)),
        (10, Some(ServiceTier::Flex), Some(4)),
        (10, None, Some(3)),
    ] {
        assert!(matches!(
            settlement
                .finish_native(
                    Finish {
                        proof: Proof::Complete(Usage {
                            cache_written: None,
                            cached_input,
                            tier,
                            total: 18,
                            input: Some(input)
                        }),
                        ..cmd
                    },
                    None,
                    None
                )
                .await,
            Err(StorageError::Conflict)
        ));
    }

    let invocation = store
        .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    let plan = chat_plan(&catalog, invocation, 30).await?;
    let Start::Granted(permit) = admission.admit(plan.attempt(None), None).await? else {
        panic!("slot was not freed")
    };
    let lease = permit.lease();
    renew_under_load(&db, &identity, &leases, lease).await?;
    // Expiry of either a single member or the call fences the whole lease.
    sqlx::query("UPDATE slot SET expires_at=now() WHERE kind='account'")
        .execute(&db)
        .await?;
    assert!(matches!(
        leases.renew(lease).await,
        Err(StorageError::Stale)
    ));
    sqlx::raw_sql(
        "UPDATE slot SET expires_at=now()+interval '30 seconds';
         UPDATE calls SET expires_at=now() WHERE state='running'",
    )
    .execute(&db)
    .await?;
    assert!(matches!(
        leases.renew(lease).await,
        Err(StorageError::Stale)
    ));
    recovery.recover(lease.call.get()).await?;
    let unknown = Finish {
        lease,
        proof: Proof::Unknown,
        cause: "lease_expired",
    };
    settlement.finish_native(unknown, None, None).await?;
    assert!(matches!(
        settlement
            .finish_native(
                Finish {
                    proof: Proof::Rejected,
                    ..unknown
                },
                None,
                None
            )
            .await,
        Err(StorageError::Conflict)
    ));
    assert_eq!(facts().await?, (82, 30, 1, 0));
    sqlx::query("UPDATE holds SET release_by=now() WHERE active")
        .execute(&db)
        .await?;
    recovery.recover(lease.call.get()).await?;
    assert_eq!(facts().await?, (82, 0, 1, 0));
    assert_eq!(limits().await?, (3, 0, 54));
    assert!(hold_changes.extend_hold(lease, 42, None).await.is_err());

    // Expiring a hold does not erase an unanswered liability.
    let pending = chat_plan(
        &catalog,
        store
            .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
            .await?,
        24,
    )
    .await?;
    assert!(matches!(
        admission.admit(pending.attempt(None), None).await,
        Err(StorageError::Denied)
    ));
    let reviewer = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(plan.invocation().user.get(), 1, 1),
            &rand::random::<[u8; 32]>(),
        )
        .await?;
    review
        .resolve((
            AuthenticatedWrite::new(
                &reviewer,
                application::write::WriteMeta::console("clear pending".into(), vec![b'R'; 32]),
            ),
            lease.call.get(),
            Resolution::checked(
                "not_accepted",
                None,
                None,
                vec!["synthetic-report".into()],
                "confirmed no execution".into(),
            )
            .unwrap(),
        ))
        .await?;

    settlement
        .finish_native(
            Finish {
                proof: Proof::Rejected,
                ..unknown
            },
            None,
            None,
        )
        .await?;
    assert!(matches!(
        settlement.finish_native(unknown, None, None).await,
        Err(StorageError::Conflict)
    ));
    assert_eq!(facts().await?, (82, 0, 1, 0));

    // A larger bound on B must move the account line and raise the other
    // lines only by the difference. A denied switch rolls back the old claim.
    sqlx::raw_sql(
        "INSERT INTO accounts VALUES(18,'second',true,0.5);
        INSERT INTO account_groups VALUES(18,10);
        INSERT INTO capacity VALUES('account',18,1,100);
        INSERT INTO hard_limits(id,scope_kind,scope_id,dimension,ceiling)
            VALUES(19,'account',18,'week',48);",
    )
    .execute(&db)
    .await?;
    let invocation = store
        .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    let plan = chat_plan(&catalog, invocation.clone(), 24).await?;
    let oversized = chat_plan(&catalog, invocation.clone(), 31).await?;
    let retry = chat_plan(&catalog, invocation, 30).await?;
    let Start::Granted(first) = admission.admit(plan.attempt(None), None).await? else {
        panic!("initial claim")
    };
    let account_lines = || {
        sqlx::query_as::<_, (i64, i32, i32)>(
            "SELECT w.scope_id,w.held::int,l.amount::int FROM hold_lines l
         JOIN quota_windows w ON w.id=l.window_id WHERE l.hold_id=$1 AND w.scope_kind='account'",
        )
        .bind(first.lease().call.get())
        .fetch_all(&db)
    };
    let original = vec![(first.lease().account.get(), 24, 24)];
    assert_eq!(account_lines().await?, original);
    assert!(matches!(
        admission
            .admit(oversized.attempt(Some(first.lease())), None)
            .await,
        Err(StorageError::Denied)
    ));
    assert_eq!(limits().await?, (3, 72, 54));
    assert_eq!(account_lines().await?, original);
    // Another call takes B. Retrying must commit the end of A, preserve
    // the user's lease and reservation, and charge no new RPM until B starts.
    let other = store
        .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    let other = chat_plan(&catalog, other, 1).await?;
    let Start::Granted(busy) = admission.admit(other.attempt(None), None).await? else {
        panic!("second account was free")
    };
    let before = buckets().await?;
    for _ in 0..2 {
        let queued = admission
            .admit(retry.attempt(Some(first.lease())), None)
            .await?;
        assert!(
            matches!(queued, Start::Full { resource, .. } if resource.get() == busy.lease().account.get())
        );
    }
    assert_eq!(buckets().await?, before);
    assert_eq!(account_lines().await?, original);
    let waiting: bool = sqlx::query_scalar(
        "SELECT c.state='waiting' AND a.acceptance='rejected' AND a.cost=0
         AND (SELECT array_agg(kind) FROM slot WHERE holder=c.id)=ARRAY['user']
         FROM calls c JOIN attempts a ON a.call_id=c.id WHERE c.id=$1",
    )
    .bind(first.lease().call.get())
    .fetch_one(&db)
    .await?;
    assert!(waiting);
    leases.renew(first.lease()).await?;
    settlement
        .finish_native(
            Finish {
                lease: busy.lease(),
                proof: Proof::NotSent,
                cause: "cancel",
            },
            None,
            None,
        )
        .await?;
    let Start::Granted(second) = admission
        .admit(retry.attempt(Some(first.lease())), None)
        .await?
    else {
        panic!("switch")
    };
    assert_eq!(buckets().await?, before + 1);
    assert_ne!(first.lease().account, second.lease().account);
    assert!(matches!(
        leases.renew(first.lease()).await,
        Err(StorageError::Missing)
    ));
    assert!(matches!(
        settlement
            .finish_native(
                Finish {
                    lease: first.lease(),
                    ..cmd
                },
                None,
                None
            )
            .await,
        Err(StorageError::Stale)
    ));
    assert_eq!(limits().await?, (4, 90, 54));
    assert_eq!(
        account_lines().await?,
        vec![(second.lease().account.get(), 30, 30)]
    );
    assert!(matches!(
        hold_changes.extend_hold(first.lease(), 36, None).await,
        Err(StorageError::Stale)
    ));
    bind_once(&db, &output_binding, first.lease(), second.lease()).await?;
    settlement
        .finish_native(
            Finish {
                lease: second.lease(),
                proof: Proof::Complete(Usage {
                    cache_written: None,
                    cached_input: None,
                    tier: None,
                    total: 12,
                    input: None,
                }),
                cause: "metered",
            },
            None,
            None,
        )
        .await?;
    let owner = identity.login("owner").await?;
    let actor = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                owner.id,
                owner.revision,
                owner.password_generation,
            ),
            &rand::random::<[u8; 32]>(),
        )
        .await?;
    let report = application::usage::Read::diagnostic(&usage, &actor, first.lease().call.get())
        .await
        .map_err(storage::StorageError::from)?;
    assert_eq!(report.attempts.len(), 2);
    for (attempt, lease) in report.attempts.iter().zip([first.lease(), second.lease()]) {
        assert_eq!(attempt.account_id, lease.account.get());
        assert_eq!(attempt.ordinal, lease.generation);
        assert!(attempt.duration_ms.is_some());
    }
    assert_eq!(report.attempts[1].cause.as_deref(), Some("metered"));
    assert_eq!(limits().await?, (4, 0, 90));
    assert_eq!(facts().await?, (70, 0, 2, 0));
    let increases: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT previous_amount::int,new_amount::int FROM hold_extensions ORDER BY hold_id,new_amount",
    )
    .fetch_all(&db)
    .await?;
    if bound == 40 {
        assert_eq!(increases, [(30, 36), (36, 40), (24, 30)]);
    } else {
        assert_eq!(increases, [(30, 36), (24, 30)]);
    }
    Ok(())
}

async fn renew_under_load(
    db: &PgPool,
    identity: &PgIdentity,
    leases: &PgLeases,
    lease: Lease,
) -> Result<(), Box<dyn std::error::Error>> {
    // Observe all ordinary connections waiting in PostgreSQL before renewing.
    let mut blocker = db.begin().await?;
    sqlx::query("LOCK users IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await?;
    let readers = futures_util::future::try_join_all((0..24).map(|_| identity.login("owner")));
    let renew = async {
        let saturated = || {
            sqlx::query_scalar::<_, bool>(
                "SELECT count(*)=24 FROM pg_locks WHERE relation='users'::regclass AND NOT granted",
            )
            .fetch_one(db)
        };
        while !saturated().await? {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        leases.renew(lease).await?;
        blocker.rollback().await.map_err(StorageError::from)
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::try_join!(readers, renew)
    })
    .await??;
    Ok(())
}

async fn bind_once(
    db: &PgPool,
    binding: &PgOutputBinding,
    previous: Lease,
    current: Lease,
) -> Result<(), sqlx::Error> {
    // Even duplicate first frames must not bind twice.
    let (old, a, b) = tokio::join!(
        binding.bind(previous),
        binding.bind(current),
        binding.bind(current),
    );
    assert!(matches!(old, Err(StorageError::Missing)));
    assert!(matches!(
        (a, b),
        (Ok(()), Err(StorageError::Missing)) | (Err(StorageError::Missing), Ok(()))
    ));
    let sources: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT a.ordinal,a.id=c.output_attempt FROM calls c JOIN attempts a ON a.call_id=c.id
         WHERE c.id=$1 AND a.first_output_at IS NOT NULL",
    )
    .bind(current.call.get())
    .fetch_all(db)
    .await?;
    assert_eq!(sources, [(2, true)]);
    Ok(())
}
