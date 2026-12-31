//! Production accounting behavior before the ledger migration. Run via tools/m0/postgres.py.
use gateway::chat::{Finish, Proof, ServiceTier, Start, Usage};
use ledger::Dimension;
use serde_json::{Value, json};
use sqlx::{ConnectOptions, PgPool, postgres::PgConnectOptions};
use std::net::Ipv4Addr;
use storage::{PgStorage, StorageError};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Funding {
    Wallet,
    Subscription,
    MeterOnly,
}

async fn seed(db: &PgPool, funding: Funding, material: &[u8]) -> Result<()> {
    sqlx::raw_sql(include_str!("accounting/seed.sql"))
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

async fn replay(admin: &PgPool, funding: Funding, start: i64) -> Result<[Value; 2]> {
    let name = format!("accounting_{funding:?}_{start}").to_lowercase();
    sqlx::query(&format!("CREATE DATABASE {name} TEMPLATE template0"))
        .execute(admin)
        .await?;
    let options = admin.connect_options().as_ref().clone().database(&name);
    let store = PgStorage::connect(options.to_url_lossy().as_str())
        .await?
        .store;
    store.migrate().await?;
    let db = PgPool::connect_with(options).await?;
    let material = rand::random::<[u8; 32]>();
    assert!(
        store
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
    let invocation = store
        .authenticate(&material, Ipv4Addr::LOCALHOST.into(), false)
        .await?;
    let mut catalog = store
        .catalog_for(10, "chat", None, Dimension::TotalTokens)
        .await?;
    store
        .personalize(&mut catalog, &invocation, None, None)
        .await?;
    let plan = catalog.into_plan(invocation, false, 10, None)?;
    let Start::Granted(permit) = store.admit(&plan, None, None).await? else {
        panic!("{funding:?} admission was not granted");
    };
    let lease = permit.lease();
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
    store.finish_native(finish(usage), None, None).await?;
    let settled = snapshot(&db, call).await?;
    check(&settled, funding, true);
    store.finish_native(finish(usage), None, None).await?;
    let changed = Usage {
        cached_input: Some(1),
        ..usage
    };
    assert!(matches!(
        store.finish_native(finish(changed), None, None).await,
        Err(StorageError::Conflict)
    ));
    assert_eq!(
        snapshot(&db, call).await?,
        settled,
        "{funding:?} evidence replay"
    );
    Ok([admitted, settled])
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
    }
    Ok(())
}
