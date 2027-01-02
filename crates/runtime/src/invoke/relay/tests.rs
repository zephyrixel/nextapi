//! Exercise the real runtime with an in-process supplier and no HTTP listener.
use super::*;
use sqlx::PgPool;
use std::net::Ipv4Addr;
use storage::{PgPools, RedisWaitRoom};
use wire::chat::Format;

#[tokio::test]
#[ignore = "isolated PostgreSQL and Redis"]
async fn invoke_without_http() -> Result<(), Box<dyn std::error::Error>> {
    let port = std::env::var("M0_PG_PORT")?;
    let redis = std::env::var("M0_REDIS_PORT")?;
    let admin =
        PgPool::connect(&format!("postgresql://postgres@127.0.0.1:{port}/postgres")).await?;
    sqlx::query("CREATE DATABASE runtime_invoke TEMPLATE template0")
        .execute(&admin)
        .await?;
    admin.close().await;
    let endpoint = format!("postgresql://postgres@127.0.0.1:{port}/runtime_invoke");
    let db = PgPool::connect(&endpoint).await?;
    let storage = PgPools::connect(&endpoint).await?;
    let waiting = RedisWaitRoom::connect(&format!("redis://127.0.0.1:{redis}")).await?;
    let material = rand::random::<[u8; 32]>();
    storage.installation().migrate().await?;
    storage
        .installation()
        .initialize(
            &[("owner".into(), hex::encode(rand::random::<[u8; 32]>()))],
            &material,
        )
        .await?;
    sqlx::raw_sql(include_str!(
        "../../../../storage/tests/fixtures/accounting.sql"
    ))
    .execute(&db)
    .await?;
    sqlx::raw_sql(
        "INSERT INTO accounts(id,name,enabled,cost_multiplier) VALUES(17,'secondary',true,0.5);
        INSERT INTO account_groups VALUES(17,10);
        INSERT INTO capacity VALUES('account',17,1,100);
        SELECT setval('entity_id',100);",
    )
    .execute(&db)
    .await?;
    sqlx::query("INSERT INTO grants(id,user_id,group_id,digest,label) SELECT 14,id,10,$1,'local' FROM users")
        .bind(material.as_slice()).execute(&db).await?;
    let admission = storage.admission().clone();
    let inference = Driver::new(
        Planning {
            catalog: storage.catalog(),
            model_routes: crate::routing::ModelRoutes::Fixtures,
        },
        Admission {
            store: admission.clone(),
            waiting: std::sync::Arc::new(waiting),
            lanes: AdmissionLanes::default(),
            inspection: crate::moderation::Inspection {
                detectors: crate::moderation::Detectors {
                    integrations: None,
                    moderation_store: storage.moderation(),
                    moderation: crate::moderation::queue(),
                },
                tasks: tokio_util::task::TaskTracker::new(),
            },
            leases: storage.leases(),
            shutdown: tokio_util::sync::CancellationToken::new(),
        },
        Relay {
            deployment: Backend::Fixture(providers::simulated::SimulatedConnector::local(
                (Ipv4Addr::LOCALHOST, 0).into(),
            )?),
            inference_access: storage.inference_access(),
            proxy_routes: storage.proxy_routes(),
            account_checks: storage.account_checks(),
            provider_objects: storage.provider_objects(),
            search: storage.search(),
        },
        CallRecords {
            dispatch: storage.dispatch(),
            output_binding: storage.output_binding(),
            settlement: storage.settlement(),
            hold_changes: storage.hold_changes(),
        },
        tokio_util::task::TaskTracker::new(),
        std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
    );
    for interrupt in [false, true] {
        let invocation = admission
            .authenticate(&material, Ipv4Addr::LOCALHOST.into(), false)
            .await?;
        let mut command = Invoke {
            invocation,
            previous: None,
            affinity: None,
            turn: None,
        };
        let mut chat: inference::chat::Chat = serde_json::from_str(
            r#"{"model":"chat","messages":[{"role":"user","content":"test"}]}"#,
        )?;
        chat.stream = interrupt;
        let request = inference.request(Input::Conversation(chat, Format::Chat), Intent::default());
        assert!(
            command
                .fallback::<_, Error>(&request, async { panic!("declared model") })
                .await
                .is_ok()
        );
        let (output, mut rx) = mpsc::channel(2);
        let result = command
            .run(
                request,
                |request, plan, targets| {
                    assert!(matches!(
                        targets,
                        Targets::Single(Target::Fixture(Format::Chat))
                    ));
                    assert_eq!(plan.bound(), 30);
                    request.runtime(plan, targets, output, Instant::now(), None, None)
                },
                async |call: &Call, permit: Permit| {
                    let lease = permit.lease();
                    assert_eq!(permit.consume(), lease.account);
                    if lease.generation == 1 && !interrupt {
                        return Outcome::Interrupted {
                            proof: Proof::Rejected,
                            cause: "open",
                            bound: false,
                            error: Error::Upstream.into(),
                        };
                    }
                    let part = if interrupt {
                        Part::Data(b"first".to_vec())
                    } else {
                        Part::Final {
                            units: chat::Usage {
                                total: 8,
                                input: Some(6),
                                cached_input: Some(2),
                                cache_written: Some(1),
                                tier: Some(chat::ServiceTier::Flex),
                            },
                            body: b"done".to_vec(),
                        }
                    };
                    let mut bound = false;
                    let output = call
                        .read(Source::Ready(Some(part)), lease, Instant::now(), &mut bound)
                        .await;
                    assert_eq!(bound, interrupt);
                    assert_eq!(call.output.capacity(), if interrupt { 1 } else { 2 });
                    Call::outcome(output, true, bound)
                },
            )
            .await;
        if interrupt {
            assert!(matches!(
                result,
                Err(invoke::Failure::Relay("incomplete", _))
            ));
            assert!(matches!(rx.recv().await, Some(Ok(b)) if b == b"first"));
        } else {
            assert!(result.is_ok());
            assert!(matches!(rx.recv().await, Some(Ok(b)) if b == b"done"));
        }
        assert!(rx.recv().await.is_none());
    }
    let rows: Vec<(String, i64, Option<String>, bool, bool)> = sqlx::query_as(
        "SELECT c.state, c.generation, trim_scale(c.amount)::text, c.ended, a.first_output_at IS NOT NULL
         FROM calls c JOIN attempts a ON a.id=c.output_attempt ORDER BY c.id",
    )
    .fetch_all(&db)
    .await?;
    assert_eq!(
        rows,
        [
            ("settled".into(), 2, Some("1.5".into()), true, false),
            ("review".into(), 1, None, false, true)
        ]
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM settlements")
            .fetch_one(&db)
            .await?,
        1
    );
    Ok(())
}
