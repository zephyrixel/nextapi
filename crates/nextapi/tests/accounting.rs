//! Production accounting behavior before the ledger migration. Run via tools/m0/postgres.py.
use application::{
    usage::Resolution,
    write::{AuthenticatedWrite, WriteMeta},
};
use gateway::chat::{Finish, Lease, Proof, ServiceTier, Start, Usage};
use serde_json::{Value, json};
use sqlx::{ConnectOptions, PgPool, postgres::PgConnectOptions};
use std::net::Ipv4Addr;
use storage::{PgAdmission, PgIdentity, PgPools, PgRecovery, PgReview, PgSettlement, StorageError};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Funding {
    Wallet,
    Subscription,
    MeterOnly,
}

async fn seed(db: &PgPool, funding: Funding, material: &[u8]) -> Result<()> {
    sqlx::raw_sql(include_str!("../../storage/tests/fixtures/accounting.sql"))
        .execute(db)
        .await?;
    sqlx::query("INSERT INTO grants(id,user_id,group_id,digest,label) SELECT 14,id,10,$1,'local' FROM users")
        .bind(material).execute(db).await?;
    sqlx::query("INSERT INTO tariffs(group_id,revision,usage_only,enforce_grant_window) VALUES(10,7,$1,true)")
        .bind(funding == Funding::MeterOnly).execute(db).await?;
    if funding == Funding::Subscription {
        sqlx::raw_sql(
            "INSERT INTO subscriptions(id,user_id,group_id,timezone,anchor,valid_until)
             SELECT 16,id,10,'UTC',now()-interval '1 day',now()+interval '1 day' FROM users;
             INSERT INTO quota_windows(scope_kind,scope_id,dimension,generation,starts_at,ends_at,ceiling)
             SELECT 'subscription',id,'daily',generation,anchor,valid_until,20 FROM subscriptions;",
        ).execute(db).await?;
    }
    Ok(())
}

// Fixed amounts, independent of the implementation under test. The ten-unit bound costs 3.75.
// Four ordinary inputs, two cached inputs and two outputs at Flex cost 1.50 for the member,
// 0.60 for the account. Only a wallet-funded charge creates a wallet entry.
fn expected(funding: Funding, settled: bool) -> Value {
    let wallet = funding == Funding::Wallet;
    let subscription = funding == Funding::Subscription;
    let metered = funding == Funding::MeterOnly;
    let held = if settled { "0" } else { "3.75" };
    let used = if settled { "1.5" } else { "0" };
    let mut lines = vec![];
    let mut windows = vec![json!(["account", 13, "week", 15, "50", held, used])];
    if wallet {
        lines.push(json!([true, 1, true, "3.75", null, null, null]));
    }
    if subscription {
        lines.push(json!([true, 2, null, "3.75", "subscription", 16, "daily"]));
        windows.push(json!(["subscription", 16, "daily", 1, "20", held, used]));
    }
    lines.push(json!([
        true,
        if subscription { 3 } else { 2 },
        null,
        "3.75",
        "account",
        13,
        "week"
    ]));
    let booked = if settled && wallet { "98.5" } else { "100" };
    let billed = if metered { "0" } else { "1.5" };
    let mut rows = json!({
        "quotes": [{
            "call": true, "price": 12, "route": 11, "revision": 1, "reserved": "3.75",
            "excluded": [], "subscription": subscription.then_some(16), "factor": "1.25",
            "grant_revision": 1, "affinity": null, "usage_only": metered, "tariff": 7, "enforce_window": true
        }],
        "holds": [[true, !settled, null]],
        "lines": lines,
        "wallets": [[true, "USD", booked, if wallet { held } else { "0" }]],
        "windows": windows,
        "calls": [{
            "call": true, "owner": true, "grant": 14, "group": 10, "model": "chat", "stream": false,
            "state": if settled { "settled" } else { "running" }, "generation": 1, "dimension": "total_tokens",
            "units": settled.then_some(8), "amount": settled.then_some(billed), "delivered": false,
            "bound": settled.then_some(true)
        }],
        "slots": [],
        "attempts": [{
            "call": true, "ordinal": 1, "account": 13, "multiplier": "0.5",
            "acceptance": if settled { "accepted" } else { "intent" }, "cause": settled.then_some("complete"),
            "cost": settled.then_some("0.6"), "finished": settled, "first_output": false, "binding": null
        }],
        "observations": [], "settlements": [], "entries": [], "outbox": [],
    });
    if !settled {
        rows["slots"] = json!([
            [true, 1, "account", false, true],
            [true, 1, "user", false, true]
        ]);
        return rows;
    }
    rows["observations"] = json!([[true, "tokens", 1, 8, "provider", 6, "flex", 2, 1]]);
    rows["outbox"] = json!([[true, "settled"]]);
    if wallet {
        rows["settlements"] = json!([["call", true, "usage", "-1.5"]]);
        rows["entries"] = json!([[true, 1, true, "-1.5"]]);
    } else if subscription {
        rows["settlements"] = json!([["call", true, "subscription", "-1.5"]]);
    }
    rows
}

async fn snapshot(db: &PgPool, call: i64) -> Result<Value> {
    Ok(sqlx::query_scalar(include_str!("accounting/snapshot.sql"))
        .bind(call)
        .fetch_one(db)
        .await?)
}

fn check(actual: &Value, funding: Funding, settled: bool) {
    let expected = expected(funding, settled);
    let tables = expected.as_object().unwrap();
    for (table, rows) in tables {
        assert_eq!(
            actual[table], *rows,
            "{funding:?} settled={settled} {table}"
        );
    }
    assert_eq!(actual.as_object().unwrap().len(), tables.len());
}

async fn admit(
    admin: &PgPool,
    funding: Funding,
    start: i64,
) -> Result<(
    PgPool,
    PgAdmission,
    PgIdentity,
    PgSettlement,
    PgReview,
    PgRecovery,
    Lease,
)> {
    let name = format!("accounting_{funding:?}_{start}").to_lowercase();
    sqlx::query(&format!("CREATE DATABASE {name} TEMPLATE template0"))
        .execute(admin)
        .await?;
    let options = admin.connect_options().as_ref().clone().database(&name);
    let storage = PgPools::connect(options.to_url_lossy().as_str()).await?;
    let admission = storage.admission();
    let identity = storage.identity();
    let installation = storage.installation();
    let directory = storage.catalog();
    let settlement = storage.settlement();
    let review = storage.review();
    let recovery = storage.recovery();
    installation.migrate().await?;
    let db = PgPool::connect_with(options).await?;
    let material = rand::random::<[u8; 32]>();
    assert!(
        installation
            .initialize(
                &[("owner".into(), hex::encode(rand::random::<[u8; 32]>()))],
                &material
            )
            .await?
    );
    seed(&db, funding, &material).await?;
    // Deliberately vary generated IDs, never the fixed commercial inputs.
    sqlx::query("SELECT setval('entity_id', $1)")
        .bind(start)
        .execute(&db)
        .await?;
    let invocation = admission
        .authenticate(&material, Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    let mut catalog = directory
        .catalog_for(
            invocation.group,
            "chat",
            None,
            gateway::meter::spec(gateway::meter::CallOperation::Generate),
        )
        .await?;
    let context = directory
        .selection_context(&catalog.route.model, &invocation, None, None)
        .await?;
    catalog
        .personalize(context, false)
        .map_err(|_| StorageError::Denied)?;
    let plan = catalog
        .into_plan(invocation, false, 10, None)
        .map_err(|_| StorageError::Denied)?;
    let Start::Granted(permit) = admission.admit(plan.attempt(None), None).await? else {
        panic!("{funding:?} admission was not granted");
    };
    Ok((
        db,
        admission,
        identity,
        settlement,
        review,
        recovery,
        permit.lease(),
    ))
}

async fn replay(admin: &PgPool, funding: Funding, start: i64) -> Result<[Value; 2]> {
    let (db, _store, _identity, settlement, _review, _recovery, lease) =
        admit(admin, funding, start).await?;
    let call = lease.call.get();
    let admitted = snapshot(&db, call).await?;
    check(&admitted, funding, false);
    let usage = Usage {
        total: 8,
        input: Some(6),
        cached_input: Some(2),
        cache_written: Some(1),
        tier: Some(ServiceTier::Flex),
    };
    let finish = |usage| Finish {
        lease,
        proof: Proof::Complete(usage),
        cause: "complete",
    };
    settlement.finish_native(finish(usage), None, None).await?;
    let settled = snapshot(&db, call).await?;
    check(&settled, funding, true);
    settlement.finish_native(finish(usage), None, None).await?;
    let changed = Usage {
        cached_input: Some(1),
        ..usage
    };
    assert!(matches!(
        settlement.finish_native(finish(changed), None, None).await,
        Err(StorageError::Conflict)
    ));
    assert_eq!(
        snapshot(&db, call).await?,
        settled,
        "{funding:?} evidence replay"
    );
    Ok([admitted, settled])
}

/// Recovery can release an expired hold without resolving liability.
/// A later adjudication must use the original lines and frozen multipliers.
async fn late_review(admin: &PgPool, funding: Funding) -> Result<()> {
    let (db, _store, identity, settlement, review, recovery, lease) =
        admit(admin, funding, 300).await?;
    let call = lease.call.get();
    settlement
        .finish_native(
            Finish {
                lease,
                proof: Proof::Unknown,
                cause: "uncertain",
            },
            None,
            None,
        )
        .await?;
    sqlx::raw_sql(
        "UPDATE holds SET release_by=now();
         UPDATE memberships SET price_factor=2;
         UPDATE accounts SET cost_multiplier=1;",
    )
    .execute(&db)
    .await?;
    recovery.recover(call).await?;
    recovery.recover(call).await?;
    let pending = snapshot(&db, call).await?;
    assert_eq!(pending["wallets"], json!([[true, "USD", "100", "0"]]));
    assert_eq!(pending["calls"][0]["state"], "review");
    assert_eq!(pending["attempts"][0]["cost"], Value::Null);
    assert_eq!(pending["settlements"], json!([]));
    assert_eq!(pending["outbox"], json!([[true, "review"]]));

    let bucket: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("DELETE FROM dirty_minutes RETURNING bucket")
            .fetch_one(&db)
            .await?;
    sqlx::query("SELECT replace_minute($1)")
        .bind(bucket)
        .execute(&db)
        .await?;
    let pending_traffic: (i64, String, String) = sqlx::query_as(
        "SELECT requests,units::text,trim_scale(billed)::text FROM traffic_minutes WHERE bucket=$1",
    )
    .bind(bucket)
    .fetch_one(&db)
    .await?;
    assert_eq!(pending_traffic, (1, "0".into(), "0".into()));

    let actor = sqlx::query_scalar("SELECT user_id FROM calls WHERE id=$1")
        .bind(call)
        .fetch_one(&db)
        .await?;
    let digest = rand::random::<[u8; 32]>();
    let actor = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(actor, 1, 1),
            &rand::random::<[u8; 32]>(),
        )
        .await?;
    let command = |operation: &str| WriteMeta::console(operation.into(), digest.to_vec());
    let resolve = || async {
        let decision = Resolution::checked(
            "complete",
            Some(8),
            Some(6),
            vec!["synthetic-report".into()],
            "verified".into(),
        )
        .unwrap();
        review
            .clone()
            .resolve((
                AuthenticatedWrite::new(&actor, command("late decision")),
                call,
                decision,
            ))
            .await
    };

    // Fail after finalizing the funds. The command and all postings roll back.
    sqlx::query("ALTER TABLE outbox ADD CONSTRAINT reject_event CHECK (kind<>'settled')")
        .execute(&db)
        .await?;
    assert!(matches!(resolve().await, Err(StorageError::Invalid)));
    assert_eq!(snapshot(&db, call).await?, pending);
    sqlx::query("ALTER TABLE outbox DROP CONSTRAINT reject_event")
        .execute(&db)
        .await?;
    assert_eq!(resolve().await?, Some(lease.account.get()));
    let settled = snapshot(&db, call).await?;
    assert_eq!(settled["attempts"][0]["cost"], "0.9");
    assert_eq!(
        settled["calls"][0]["amount"],
        if funding == Funding::MeterOnly {
            "0"
        } else {
            "2.25"
        }
    );
    assert_eq!(
        settled["outbox"],
        json!([[false, "changed"], [true, "review"], [true, "settled"]])
    );
    assert_eq!(
        settled["observations"],
        json!([[true, "tokens", 1, 8, "review", 6, null, null, null]])
    );
    let dirty_again: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT bucket FROM dirty_minutes")
            .fetch_one(&db)
            .await?;
    assert_eq!(dirty_again, bucket);
    for _ in 0..2 {
        sqlx::query("SELECT replace_minute($1)")
            .bind(bucket)
            .execute(&db)
            .await?;
    }
    let traffic: (i64, i64, String) = sqlx::query_as(
        "SELECT requests,units,trim_scale(billed)::text FROM traffic_minutes WHERE bucket=$1",
    )
    .bind(bucket)
    .fetch_one(&db)
    .await?;
    assert_eq!(
        traffic,
        (1, 8, settled["calls"][0]["amount"].as_str().unwrap().into())
    );

    let wallet = funding == Funding::Wallet;
    assert_eq!(
        settled["wallets"],
        json!([[true, "USD", if wallet { "97.75" } else { "100" }, "0"]])
    );
    assert_eq!(
        settled["entries"],
        if wallet {
            json!([[true, 1, true, "-2.25"]])
        } else {
            json!([])
        }
    );
    let settlements = match funding {
        Funding::Wallet => json!([["call", true, "usage", "-2.25"]]),
        Funding::Subscription => json!([["call", true, "subscription", "-2.25"]]),
        Funding::MeterOnly => json!([]),
    };
    assert_eq!(settled["settlements"], settlements);
    for window in settled["windows"].as_array().unwrap() {
        assert_eq!(window[5], "0");
        assert_eq!(window[6], "2.25");
    }
    assert_eq!(resolve().await?, None);
    assert!(matches!(
        review
            .resolve((
                AuthenticatedWrite::new(&actor, command("new decision")),
                call,
                Resolution::checked(
                    "not_accepted",
                    None,
                    None,
                    vec!["synthetic-rejection".into()],
                    "rejected".into()
                )
                .unwrap(),
            ))
            .await,
        Err(StorageError::Conflict)
    ));
    recovery.recover(call).await?;
    assert_eq!(snapshot(&db, call).await?, settled);
    let windows: Vec<(String, String)> = sqlx::query_as(
        "SELECT w.scope_kind,trim_scale(e.charge)::text FROM window_entries e
         JOIN quota_windows w ON w.id=e.window_id WHERE e.call_id=$1 ORDER BY w.scope_kind",
    )
    .bind(call)
    .fetch_all(&db)
    .await?;
    let mut expected = vec![("account".into(), "2.25".into())];
    if funding == Funding::Subscription {
        expected.push(("subscription".into(), "2.25".into()));
    }
    assert_eq!(windows, expected);
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn exact_accounting_from_admission_to_settlement() -> Result<()> {
    let options = PgConnectOptions::new_without_pgpass()
        .host("127.0.0.1")
        .port(std::env::var("M0_PG_PORT")?.parse()?)
        .username("postgres")
        .database("postgres");
    let admin = PgPool::connect_with(options).await?;
    for funding in [Funding::Wallet, Funding::Subscription, Funding::MeterOnly] {
        let first = replay(&admin, funding, 100).await?;
        let second = replay(&admin, funding, 200).await?;
        assert_eq!(first, second, "{funding:?} clean database replay");
        late_review(&admin, funding).await?;
    }
    Ok(())
}
