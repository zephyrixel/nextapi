use super::*;
use access::registration::{Challenge, Purpose};
use application::registration::email::NewChallenge;

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn challenge_resend_fences_old_receipts_and_exhaustion_keeps_the_proof_until_expiry()
-> TestResult {
    let accounts = setup("challenge_delivery").await?.accounts();
    let db = &accounts.ordinary;
    let issue = |digest| NewChallenge {
        kind: Challenge::Registration(Purpose::Register),
        address: "fixture@synthetic.invalid",
        digest,
        sealed: b"synthetic envelope",
    };
    accounts.challenge(issue(b"synthetic first")).await?;
    let old = accounts.due_mail().await?.pop().unwrap();
    sqlx::query("UPDATE email_challenges SET issued_at=now()-interval '61 seconds'")
        .execute(db)
        .await?;
    accounts.challenge(issue(b"synthetic replacement")).await?;

    for (attempt, seconds) in [15, 30, 60, 120, 240].into_iter().enumerate() {
        let before: Time = sqlx::query_scalar("SELECT now()").fetch_one(db).await?;
        let job = accounts.due_mail().await?.pop().unwrap();
        assert_eq!(job.attempts, attempt as i32 + 1);
        if attempt == 0 {
            assert_ne!(job.id, old.id);
            accounts.delivered_mail(old.id, old.attempts).await?;
        }
        let scheduled: bool = sqlx::query_scalar(
            "SELECT sealed IS NOT NULL AND due_at-make_interval(secs=>$1::int) BETWEEN $2 AND now()
             FROM email_challenges WHERE id=$3",
        )
        .bind(seconds)
        .bind(before)
        .bind(job.id)
        .fetch_one(db)
        .await?;
        assert!(scheduled);
        sqlx::query("UPDATE email_challenges SET due_at=now()")
            .execute(db)
            .await?;
    }
    assert!(accounts.due_mail().await?.is_empty());
    assert_eq!(
        sqlx::query("UPDATE email_challenges SET issued_at=now()-interval '10 minutes'")
            .execute(db)
            .await?
            .rows_affected(),
        1
    );
    assert!(accounts.due_mail().await?.is_empty());
    assert!(
        sqlx::query("SELECT FROM email_challenges")
            .fetch_optional(db)
            .await?
            .is_none()
    );
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn inbox_only_claims_live_notifications_and_expires_the_last_attempt_when_due() -> TestResult
{
    let presence = setup("inbox_delivery").await?.presence();
    let db = &presence.ordinary;
    sqlx::raw_sql(
        "INSERT INTO notification_addresses(user_id,address,verified_at)
         SELECT id,'fresh@synthetic.invalid',now()-interval '2 days' FROM users WHERE name='member';
         INSERT INTO notification_addresses(user_id,address,verified_at)
         SELECT id,'later@synthetic.invalid',now() FROM users WHERE name='member';
         INSERT INTO inbox(owner_id,kind,resource_id,bucket,created_at)
         SELECT id,'low_balance',id,now()-age,now()-age FROM users
         CROSS JOIN (VALUES (interval '24 hours'),(interval '1 hour')) t(age)
         WHERE name='member';",
    )
    .execute(db)
    .await?;
    let mut jobs = presence.due_notifications().await?;
    assert_eq!(jobs.len(), 1);
    let first = jobs.pop().unwrap();
    assert_eq!(first.address, "fresh@synthetic.invalid");
    for attempt in 2..=5 {
        let before: Time =
            sqlx::query_scalar("UPDATE notification_deliveries SET due_at=now() RETURNING now()")
                .fetch_one(db)
                .await?;
        let job = presence.due_notifications().await?.pop().unwrap();
        assert_eq!(job.attempts, attempt);
        presence.complete_notification(&first).await?;
        let scheduled: bool = sqlx::query_scalar(
            "SELECT due_at-make_interval(mins=>$1) BETWEEN $2 AND now() FROM notification_deliveries",
        ).bind(2*attempt).bind(before).fetch_one(db).await?;
        assert!(scheduled);
    }
    assert!(presence.due_notifications().await?.is_empty());
    assert_eq!(
        sqlx::query("UPDATE notification_deliveries SET due_at=now()")
            .execute(db)
            .await?
            .rows_affected(),
        1
    );
    assert!(presence.due_notifications().await?.is_empty());
    assert!(
        sqlx::query("SELECT FROM notification_deliveries")
            .fetch_optional(db)
            .await?
            .is_none()
    );
    Ok(())
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn report_claim_checks_current_scope_before_limit_and_fences_expired_leases() -> TestResult {
    let ops = setup("operator_delivery").await?.operations();
    let db = &ops.ordinary;
    sqlx::raw_sql(
        "UPDATE users SET scopes=ARRAY['operations','moderation'],verified_email='alerts@synthetic.invalid'
         WHERE name='member';
         INSERT INTO report_preferences(owner_id,enabled,hour_utc)
         SELECT id,true,0 FROM users WHERE name='member';
         INSERT INTO groups(id,name) VALUES(10,'synthetic');
         INSERT INTO alert_rules(id,group_id,threshold) VALUES(11,10,1);
         INSERT INTO alert_events(rule_id,bucket,failures) VALUES(11,now(),1);
         SELECT notify_operators('moderation',12,'synthetic review','moderation');
         UPDATE users SET scopes=ARRAY['moderation'] WHERE name='member';",
    ).execute(db).await?;
    let review = ops.next_notice().await?.unwrap();
    assert_eq!(review.kind, "moderation");
    assert!(ops.next_notice().await?.is_none());
    sqlx::query("UPDATE ops_mail SET next_attempt=now() WHERE id=$1")
        .bind(review.id)
        .execute(db)
        .await?;
    let retry = ops.next_notice().await?.unwrap();
    ops.sent_notice(&review, true).await?;
    ops.sent_notice(&retry, false).await?;
    let state: String = sqlx::query_scalar("SELECT state FROM ops_mail WHERE id=$1")
        .bind(review.id)
        .fetch_one(db)
        .await?;
    assert_eq!(state, "waiting");
    sqlx::query("UPDATE users SET scopes=ARRAY['operations'] WHERE name='member'")
        .execute(db)
        .await?;
    let alert = ops.next_notice().await?.unwrap();
    assert_eq!(alert.kind, "failure");
    assert_eq!(alert.attempts, 1);
    Ok(())
}
