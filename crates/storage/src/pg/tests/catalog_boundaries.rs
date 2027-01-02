use super::*;
use application::catalog::{Batches as _, Read as _};

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn stored_proxy_names_never_fall_through_to_configured_transports() -> TestResult {
    use pool::resources::proxies::Target;

    let routes = setup("proxy_targets").await?.proxy_routes();
    assert!(matches!(
        routes.target("example").await?,
        Target::Transport("example")
    ));
    assert!(matches!(
        routes.target("@example").await,
        Err(Error::Missing)
    ));
    sqlx::query(
        "INSERT INTO proxy_routes(id,name,transport,fallback) VALUES (1,'@example','primary','backup')",
    )
    .execute(&routes.ordinary)
    .await?;
    let Target::Route(route) = routes.target("@example").await? else {
        panic!("expected a stored route");
    };
    assert_eq!(route.transport, "primary");
    assert_eq!(route.fallback.as_deref(), Some("backup"));
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn route_publication_is_versioned_and_preserves_selection() -> TestResult {
    let s = media_storage("publication", "gemini").await?;
    let admin = s.identity().login("admin").await?;
    let group = 10.try_into()?;
    use application::dispatch::Read as _;
    let version = s
        .routing()
        .dispatch_policy(group)
        .await
        .map_err(Error::from)?
        .revision;
    let actor = s
        .identity()
        .issue_request(
            &access::session::SessionRequest::authenticated(
                admin.id,
                admin.revision,
                admin.password_generation,
            ),
            b"publication",
        )
        .await?;
    let routing_admin = s.routing_admin();
    let publish = |key: &str, order| {
        let policy = pool::routes::Publication {
            mixed: false,
            sort_order: order,
            rules: vec![],
            display_upstream: Some(vec!["media".into()]),
        }
        .check(|_| true, |_| true, |_, _| true)
        .ok()
        .expect("empty rule list is valid");
        routing_admin.clone().publish_routes((
            AuthenticatedWrite::new(
                &actor,
                application::write::WriteMeta::console(key.into(), b"policy".to_vec()),
            ),
            10,
            version,
            policy,
        ))
    };
    let published = publish("publish", 3).await?;
    assert_eq!(publish("publish", 3).await?, published);
    assert!(matches!(publish("conflict", 4).await, Err(Error::Stale)));
    let policy = s.routing().group_policy(group).await?;
    assert_eq!(policy["sort_order"], 3);
    assert_eq!(policy["revision"], (version + 1).to_string());
    let catalog = s
        .catalog()
        .catalog_for(group, "media", None, MeterSpec::IMAGES)
        .await?;
    let member = s.identity().login("member").await?;
    let discovery = s
        .catalog()
        .models(member.id, &[10], MeterSpec::IMAGES)
        .await?;
    assert_eq!(discovery.len(), 1);
    assert_eq!(discovery[0].model, "media");
    assert_eq!(discovery[0].sources.len(), 2);
    assert!(catalog.display_upstream);
    assert_eq!(catalog.candidates(), [16.try_into()?, 13.try_into()?]);
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn account_batch_rechecks_scope_before_applying() -> TestResult {
    let s = media_storage("batch_scope", "gemini").await?;
    let db = &s.accounts().ordinary;
    sqlx::raw_sql(
        "INSERT INTO groups(id,name) VALUES(20,'other');
        INSERT INTO channels VALUES(20,'gemini');
        UPDATE users SET scopes='{batch}' WHERE name='member';
        INSERT INTO authority_changes(subject,revision,actor,previous,granted)
            SELECT id,revision,id,'{}',scopes FROM users WHERE name='member';
        INSERT INTO batch_groups SELECT subject,revision,10 FROM authority_changes;",
    )
    .execute(db)
    .await?;
    let member = s.identity().login("member").await?;
    let actor = s
        .identity()
        .issue_request(
            &access::session::SessionRequest::authenticated(
                member.id,
                member.revision,
                member.password_generation,
            ),
            b"batch",
        )
        .await?;
    let edit = || pool::resources::Scheduling {
        enabled: Some(false),
        ceiling: None,
    };
    let accounts = [(13.try_into()?, 1), (16.try_into()?, 1)];
    let preview = s
        .account_batches()
        .preview_schedule(&actor, &accounts, edit())
        .await
        .map_err(Error::from)?;
    sqlx::query("INSERT INTO account_groups VALUES (16,20)")
        .execute(db)
        .await?;
    let cmd = AuthenticatedWrite::new(&actor, operation("batch", 2));
    let visible = s
        .candidates()
        .scoped((actor, 10.try_into()?, "media".into()))
        .await?;
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].account_id, 13);
    assert!(matches!(
        s.account_batches().schedule(cmd, preview.id, edit()).await,
        Err(application::write::Failure::Stale)
    ));
    assert!(
        s.catalog()
            .accounts(application::catalog::Filter {
                limit: 100,
                ..Default::default()
            })
            .await
            .map_err(Error::from)?
            .iter()
            .all(|a| a.enabled && a.revision == 1)
    );
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn disconnected_account_rejects_in_flight_probe() -> TestResult {
    let s = media_storage("probe_scope", "gemini").await?;
    let admin = s.identity().login("admin").await?;
    let account = 13.try_into()?;
    assert_eq!(s.account_egress().egress(account).await?.groups, [10]);
    let lease = s
        .account_checks()
        .claim_authorization(account, false)
        .await?;
    assert!(matches!(
        s.account_checks().claim_authorization(account, false).await,
        Err(Error::Conflict)
    ));
    s.account_bindings()
        .revoke_authorization(admin.id.try_into()?, admin.revision, account)
        .await?;
    let sample = application::resources::checks::Observation {
        origin: "manual",
        status: "healthy",
        duration_ms: 1,
        proxy: None,
        directory: "disabled",
        models: None,
        native: None,
        quota_source: None,
        quota: None,
    };
    assert!(matches!(
        s.account_checks()
            .complete_check(&lease, pool::resources::checks::Health::Healthy, sample)
            .await,
        Err(Error::Stale)
    ));
    assert!(matches!(
        s.account_reports().authorization_status(account).await,
        Err(Error::Missing)
    ));
    assert!(s.account_reports().monitor(account).await?.1.is_empty());
    Ok(())
}
