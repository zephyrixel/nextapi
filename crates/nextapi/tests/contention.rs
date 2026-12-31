//! Last-slot and settlement races against the same disposable database as D0.
use gateway::chat::{Finish, Proof, ServiceTier, Start, Usage};
use sqlx::PgPool;
use std::sync::Arc;
use storage::PgStorage;
use tokio::task::JoinSet;

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn one_permit_one_debit_and_no_resurrection() -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = format!(
        "postgresql://127.0.0.1:{}/postgres?user=postgres",
        std::env::var("M0_PG_PORT")?
    );
    let db = PgPool::connect(&endpoint).await?;
    let store = Arc::new(PgStorage::connect(&endpoint).await?.store);
    store.migrate().await?;
    let material = rand::random::<[u8; 32]>();
    store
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
    let identity = store
        .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    let stale = store.plan(identity, "chat".into(), false, 30).await?;
    // Invalidate eligibility after planning, even without a group revision change.
    sqlx::query("UPDATE groups SET privacy_providers='{}' WHERE id=10")
        .execute(&db)
        .await?;
    assert!(matches!(
        store.admit(&stale, None, None).await,
        Err(storage::StorageError::Stale)
    ));
    sqlx::query("UPDATE groups SET privacy_providers=NULL WHERE id=10")
        .execute(&db)
        .await?;
    let mut writer = db.begin().await?;
    sqlx::query("UPDATE accounts SET cost_multiplier=1 WHERE id=13")
        .execute(&mut *writer)
        .await?;
    let (admission, commit) = tokio::join!(store.admit(&stale, None, None), writer.commit());
    commit?;
    assert!(!matches!(admission, Ok(Start::Granted(_))));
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
        starts.spawn(async move {
            let identity = store
                .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
                .await?;
            let plan = store.plan(identity, "chat".into(), false, 30).await?;
            store.admit(&plan, None, None).await
        });
    }
    let mut leases = vec![];
    for result in starts.join_all().await {
        if let Start::Granted(p) = result? {
            leases.push(p.lease())
        }
    }
    assert_eq!(leases.len(), 1);
    // Waiting for capacity must not consume any bucket.
    let buckets = sqlx::query_scalar::<_, i64>("SELECT sum(used) FROM rpm_buckets")
        .fetch_one(&db)
        .await?;
    assert_eq!(buckets, 3);
    let lease = leases[0];
    // One atom short cannot fund the increase. At the exact boundary,
    // two concurrent requests must debit only the six-unit difference.
    sqlx::query("UPDATE wallets SET booked=35.99999999")
        .execute(&db)
        .await?;
    assert!(matches!(
        store.extend_hold(lease, 36, None).await,
        Err(storage::StorageError::Denied)
    ));
    let held = || sqlx::query_scalar::<_, bool>("SELECT held=30 FROM wallets").fetch_one(&db);
    assert!(held().await?);
    sqlx::query("UPDATE wallets SET booked=36")
        .execute(&db)
        .await?;
    let (first, replay) = tokio::join!(
        store.extend_hold(lease, 36, None),
        store.extend_hold(lease, 36, None)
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
        store.extend_hold(lease, 49, None).await,
        Err(storage::StorageError::Denied)
    ));
    sqlx::query("UPDATE grants SET active=false WHERE id=14")
        .execute(&db)
        .await?;
    assert!(matches!(
        store.extend_hold(lease, 40, None).await,
        Err(storage::StorageError::Denied)
    ));
    sqlx::query("UPDATE grants SET active=true WHERE id=14")
        .execute(&db)
        .await?;
    let windows = "SELECT count(*),sum(held)::int,sum(used)::int FROM quota_windows";
    let limits = || sqlx::query_as::<_, (i64, i32, i32)>(windows).fetch_one(&db);
    assert_eq!(limits().await?, (3, 108, 0));
    // An older/lower target cannot shrink the locked high-water mark.
    store.extend_hold(lease, 30, None).await?;
    assert_eq!(limits().await?, (3, 108, 0));
    // No extra money is needed for this repeated bound. A new policy
    // still forbids continuing on a hold that never reserved that window.
    sqlx::query("INSERT INTO hard_limits(id,scope_kind,scope_id,dimension,ceiling) VALUES(20,'account',13,'day',10)")
        .execute(&db).await?;
    assert!(matches!(
        store.extend_hold(lease, 36, None).await,
        Err(storage::StorageError::Stale)
    ));
    sqlx::query("DELETE FROM hard_limits WHERE id=20")
        .execute(&db)
        .await?;
    store.bind_output(lease).await?;
    // Even with no additional money, a bound source has one cumulative meter.
    let prefix = Usage {
        cache_written: None,
        cached_input: Some(4),
        tier: None,
        total: 14,
        input: Some(10),
    };
    store.extend_hold(lease, 36, Some(prefix)).await?;
    store.extend_hold(lease, 36, Some(prefix)).await?;
    let checkpoints: (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*),max(o.evidence_no),max(o.units) FROM observations o
         JOIN attempts a ON a.id=o.attempt_id WHERE a.call_id=$1 AND o.source='checkpoint'",
    )
    .bind(lease.call.get())
    .fetch_one(&db)
    .await?;
    assert_eq!(checkpoints, (1, 36, 14));
    for (bound, total, input) in [(36, 15, 10), (40, 14, 10), (40, 37, 10), (40, 23, 9)] {
        assert!(matches!(
            store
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
            Err(storage::StorageError::Conflict)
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
            store.extend_hold(lease, 36, Some(altered)).await,
            Err(storage::StorageError::Conflict)
        ));
    }
    let cmd = Finish {
        lease: leases[0],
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
            store.finish(Finish { proof, ..cmd }).await,
            Err(storage::StorageError::Conflict)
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
            store.finish(invalid).await,
            Err(storage::StorageError::Conflict)
        ));
    }
    sqlx::raw_sql("ALTER TABLE entries ADD CONSTRAINT force_rollback CHECK(false)")
        .execute(&db)
        .await?;
    assert!(store.finish(cmd).await.is_err());
    let check = "SELECT booked::int,held::int,(SELECT count(*) FROM entries),(SELECT count(*) FROM slot) FROM wallets";
    let facts = || sqlx::query_as::<_, (i32, i32, i64, i64)>(check).fetch_one(&db);
    assert_eq!(facts().await?, (100, 36, 0, 2));
    sqlx::query("ALTER TABLE entries DROP CONSTRAINT force_rollback")
        .execute(&db)
        .await?;
    let mut finishes = JoinSet::new();
    for _ in 0..16 {
        let store = store.clone();
        finishes.spawn(async move { store.finish(cmd).await });
    }
    for result in finishes.join_all().await {
        result?
    }
    assert_eq!(facts().await?, (82, 0, 1, 0));
    assert_eq!(limits().await?, (3, 0, 54));
    assert!(store.extend_hold(lease, 42, None).await.is_err());
    for (input, tier, cached_input) in [
        (11, None, Some(4)),
        (10, Some(ServiceTier::Flex), Some(4)),
        (10, None, Some(3)),
    ] {
        assert!(matches!(
            store
                .finish(Finish {
                    proof: Proof::Complete(Usage {
                        cache_written: None,
                        cached_input,
                        tier,
                        total: 18,
                        input: Some(input)
                    }),
                    ..cmd
                })
                .await,
            Err(storage::StorageError::Conflict)
        ));
    }

    let identity = store
        .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    let plan = store.plan(identity, "chat".into(), false, 30).await?;
    let Start::Granted(permit) = store.admit(&plan, None, None).await? else {
        panic!("slot was not freed")
    };
    let lease = permit.lease();
    store.renew(lease).await?;
    sqlx::raw_sql(
        "UPDATE calls SET expires_at=now() WHERE state='running'; UPDATE slot SET expires_at=now()",
    )
    .execute(&db)
    .await?;
    assert!(store.renew(lease).await.is_err());
    store.recover(lease.call.get()).await?;
    let unknown = Finish {
        lease,
        proof: Proof::Unknown,
        cause: "lease_expired",
    };
    store.finish(unknown).await?;
    assert!(matches!(
        store
            .finish(Finish {
                proof: Proof::Rejected,
                ..unknown
            })
            .await,
        Err(storage::StorageError::Conflict)
    ));
    assert_eq!(facts().await?, (82, 30, 1, 0));
    sqlx::query("UPDATE holds SET release_by=now() WHERE active")
        .execute(&db)
        .await?;
    store.recover(lease.call.get()).await?;
    assert_eq!(facts().await?, (82, 0, 1, 0));
    assert_eq!(limits().await?, (3, 0, 54));
    assert!(store.extend_hold(lease, 42, None).await.is_err());

    // Expiring a hold does not erase an unanswered liability.
    let pending = store
        .plan(
            store
                .authenticate(&material, std::net::Ipv4Addr::LOCALHOST.into(), false)
                .await?,
            "chat".into(),
            false,
            24,
        )
        .await?;
    assert!(matches!(
        store.admit(&pending, None, None).await,
        Err(storage::StorageError::Denied)
    ));
    store
        .resolve(
            storage::pg::Command {
                actor: plan.invocation().user.get(),
                action: "resolve",
                operation: "clear pending".into(),
                digest: rand::random::<[u8; 32]>().to_vec(),
                target: Some(lease.call.get()),
            },
            1,
            Proof::Rejected,
            "confirmed no execution".into(),
        )
        .await?;

    store
        .finish(Finish {
            proof: Proof::Rejected,
            ..unknown
        })
        .await?;
    assert!(matches!(
        store.finish(unknown).await,
        Err(storage::StorageError::Conflict)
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
    let plan = store
        .plan(invocation.clone(), "chat".into(), false, 24)
        .await?;
    let oversized = store
        .plan(invocation.clone(), "chat".into(), false, 31)
        .await?;
    let retry = store.plan(invocation, "chat".into(), false, 30).await?;
    let Start::Granted(first) = store.admit(&plan, None, None).await? else {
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
        store.admit(&oversized, Some(first.lease()), None).await,
        Err(storage::StorageError::Denied)
    ));
    assert_eq!(limits().await?, (3, 72, 54));
    assert_eq!(account_lines().await?, original);
    let Start::Granted(second) = store.admit(&retry, Some(first.lease()), None).await? else {
        panic!("switch")
    };
    assert_ne!(first.lease().account, second.lease().account);
    assert!(matches!(
        store
            .finish(Finish {
                lease: first.lease(),
                ..cmd
            })
            .await,
        Err(storage::StorageError::Stale)
    ));
    assert_eq!(limits().await?, (4, 90, 54));
    assert_eq!(
        account_lines().await?,
        vec![(second.lease().account.get(), 30, 30)]
    );
    assert!(matches!(
        store.extend_hold(first.lease(), 36, None).await,
        Err(storage::StorageError::Stale)
    ));
    store
        .finish(Finish {
            lease: second.lease(),
            proof: Proof::Complete(Usage {
                cache_written: None,
                cached_input: None,
                tier: None,
                total: 12,
                input: None,
            }),
            cause: "metered",
        })
        .await?;
    let owner = store.login("owner").await?;
    let actor = store
        .issue(
            owner.id,
            owner.revision,
            &rand::random::<[u8; 32]>(),
            None,
            Some(owner.password_generation),
        )
        .await?;
    let report = store.diagnostic(&actor, first.lease().call.get()).await?;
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
        "SELECT previous_amount::int,new_amount::int FROM hold_extensions ORDER BY hold_id",
    )
    .fetch_all(&db)
    .await?;
    assert_eq!(increases, [(30, 36), (24, 30)]);
    Ok(())
}
