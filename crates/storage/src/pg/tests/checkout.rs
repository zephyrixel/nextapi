use super::{Error, TestResult, operation, quote, setup};
use application::write::{AuthenticatedWrite, WriteMeta};
use commerce::*;
use core_types::{Currency, InstantUtc, OrderId};
use std::sync::OnceLock;

struct Rail {
    instance: Instance,
    price: Tender,
    created: OnceLock<OrderId>,
}

impl PaymentRail for Rail {
    fn instance(&self) -> &Instance {
        &self.instance
    }
    fn method(&self) -> &str {
        "stripe"
    }
    fn price(&self) -> &Tender {
        &self.price
    }
    fn daily_limit(&self) -> Option<i64> {
        None
    }
    fn quote(&self) -> Quote {
        quote()
    }

    async fn create(&self, request: ChargeRequest) -> Result<Checkout, RailError> {
        self.created.set(request.order).expect("duplicate charge");
        Ok(Checkout {
            remote: Some("remote".into()),
            action: CheckoutAction::Pending,
        })
    }

    async fn query(&self, charge: ChargeRef) -> Result<VerifiedFact, RailError> {
        assert_eq!(self.created.get(), Some(&charge.order));
        Ok(VerifiedFact::Paid(Receipt {
            charge,
            transaction: "receipt".into(),
            amount: self.price.clone(),
            source: ConfirmationSource::Query,
            confirmed_at: InstantUtc::from_micros(1).unwrap(),
        }))
    }

    async fn verify(&self, _: BoundedNotice) -> Result<NoticeEvidence, VerifyError> {
        Ok(NoticeEvidence::RequiresQuery(ChargeRef {
            order: *self.created.get().unwrap(),
            remote: Some("remote".into()),
            instance: self.instance.id,
            merchant: self.instance.merchant.clone(),
        }))
    }

    fn acknowledge(&self, outcome: NoticeOutcome) -> RailReply {
        assert!(matches!(outcome, NoticeOutcome::Persisted));
        RailReply {
            status: 200,
            content_type: String::new(),
            body: Box::default(),
        }
    }

    async fn prepare_refund(&self, _: RefundRequest) -> Result<PreparedRefund<'_>, RailError> {
        Ok(Box::pin(async { Err(RailError::UnknownOutcome) }))
    }

    async fn query_refund(&self, action: RefundRef) -> Result<RefundFact, RailError> {
        Ok(RefundFact::Completed(action, self.price.clone()))
    }
}

#[tokio::test]
#[ignore = "isolated PostgreSQL via tools/m0/postgres.py"]
async fn payment_and_refund_replay() -> TestResult {
    let storage = setup("checkout").await?;
    let identity = storage.identity();
    let orders = storage.orders();
    let payments = storage.payments();
    let refunds = storage.refunds();
    let db = &orders.ordinary;
    let user = identity.login("member").await?;
    let buyer = identity
        .issue_request(
            &access::session::SessionRequest::authenticated(
                user.id,
                user.revision,
                user.password_generation,
            ),
            b"buyer",
        )
        .await?;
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
    let terms = quote();
    let rails = [Rail {
        instance: Instance {
            id: InstanceId(terms.instance_id as u64),
            merchant: terms.merchant,
            kind: RailKind::Stripe,
            revision: terms.revision as u64,
            accepts_new: true,
            remaining: None,
        },
        price: Tender {
            currency: Currency::parse("USD")?,
            minor_units: terms.minor.into(),
            scale: 2,
        },
        created: OnceLock::new(),
    }];
    let place = Place {
        buyer: buyer.id.try_into()?,
        authority_revision: buyer.revision,
        method: "stripe".into(),
        product_id: "credit".into(),
        product_revision: "1".into(),
    };
    let buy = || {
        PlaceOrder::execute(
            &orders,
            &place,
            async |offers| orders.place(operation("order", 1), &place, offers).await,
            Some(&rails),
            |_, _| Some(vec![1]),
        )
    };
    let order = buy().await?;
    assert_eq!(buy().await?, order);
    orders.cancel_order(buyer.id, order.get()).await?;
    let notify = || {
        ConfirmPayment::notify(
            &payments,
            &rails,
            "stripe",
            Some(7),
            BoundedNotice {
                method: NoticeMethod::Post,
                raw_query: Box::default(),
                headers: vec![],
                body: Box::default(),
            },
        )
    };
    tokio::try_join!(
        ConfirmPayment::query(&payments, Some(&rails), place.buyer, order),
        notify()
    )?;
    notify().await?;
    let row = orders.order(buyer.id, order.get()).await?;
    let at = chrono::Utc::now();
    let list = application::checkout::ManageOrders::orders(
        &orders,
        &admin,
        commerce::order::Query {
            before: None,
            at,
            from: None,
            to: None,
            paid: Some(true),
            limit: 10,
        },
    )
    .await
    .map_err(Error::from)?;
    for item in [row, list.into_iter().next().unwrap()] {
        assert_eq!(
            OrderState::at(item.paid_at, item.cancelled_at, item.expires_at, at),
            OrderState::Late
        );
    }
    let apply = |name: &str| {
        let key = name.to_owned();
        let buyer = &buyer;
        let refunds = &refunds;
        async move {
            application::checkout::RefundRequests::request(
                refunds,
                AuthenticatedWrite::new(buyer, WriteMeta::console(key, vec![2])),
                RefundApplication {
                    order,
                    minor: 200,
                    reason: "return".into(),
                },
            )
            .await
            .map_err(Error::from)
        }
    };
    let request = match tokio::join!(apply("a"), apply("b")) {
        (Ok(id), Err(Error::Conflict)) | (Err(Error::Conflict), Ok(id)) => id,
        result => panic!("expected one refund, got {result:?}"),
    };
    let approve = || {
        (
            AuthenticatedWrite::new(
                &admin,
                WriteMeta::console("synthetic-approval".into(), vec![3]),
            ),
            Approval {
                order,
                request,
                reason: "return".into(),
            },
        )
    };
    let (cmd, input) = approve();
    let (action, fresh) = refunds.approve(cmd, input).await?;
    assert!(fresh);
    let (cmd, input) = approve();
    assert_eq!(refunds.approve(cmd, input).await?, (action, false));

    assert!(matches!(
        ProcessRefund::execute::<_, Rail>(&refunds, &[], action).await,
        Err(RefundError::Charge(PaymentIssue::NoRail))
    ));
    // A missing rail did not spend the one send. Losing the reply does.
    assert!(matches!(
        ProcessRefund::execute(&refunds, &rails, action).await,
        Err(RefundError::Unconfirmed(RailError::UnknownOutcome))
    ));
    assert!(!refunds.mark_dispatched(action).await?);
    sqlx::query("UPDATE work SET available_at=now() WHERE action_kind='refund'")
        .execute(db)
        .await?;
    refunds.recover(action).await?;
    let held: bool = sqlx::query_scalar("SELECT booked=2 AND held=2 AND EXISTS (
        SELECT FROM work WHERE action_kind='refund' AND status='review') FROM wallets WHERE owner_id=$1")
        .bind(buyer.id).fetch_one(db).await?;
    assert!(held);
    let recover = || ProcessRefund::execute(&refunds, &rails, action);
    tokio::try_join!(recover(), recover())?;
    let settled: bool = sqlx::query_scalar("SELECT booked=0 AND held=0 AND (SELECT count(*) FROM entries)=2
        AND (SELECT count(*) FROM receipts)=1 AND NOT EXISTS (SELECT FROM work WHERE action_kind='refund')
        FROM wallets WHERE owner_id=$1").bind(buyer.id).fetch_one(db).await?;
    assert!(settled);
    Ok(())
}
