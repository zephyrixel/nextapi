use commerce::*;
use core_types::{Amount, Currency, InstantUtc, Period};
use ledger::{Benefit, Ratio};

#[test]
fn fees_capacity_and_late_receipts_use_the_original_terms() {
    let start = InstantUtc::from_micros(0).unwrap();
    let end = InstantUtc::from_micros(1_000).unwrap();
    let currency = Currency::parse("USD").unwrap();
    let money = |minor_units| Tender {
        currency: currency.clone(),
        minor_units,
        scale: 2,
    };
    let benefit = Benefit::Principal(Amount::from_atoms(currency.clone(), 100_000_000).unwrap());
    let product = Product {
        id: 1,
        version: 1,
        kind: ProductKind::TopUp,
        validity: Period::new(start, end).unwrap(),
        price: money(100),
        fee: money(1),
        exchange_rate: Ratio {
            numerator: 1,
            denominator: 1.try_into().unwrap(),
        },
        benefits: vec![benefit.clone()],
        late_payment: LatePayment::Review,
    };
    let limits = SaleLimits {
        minimum: money(1),
        maximum: money(101),
        daily_remaining: money(101),
        pending: 0,
        max_pending: 1,
        cancellations: 0,
        max_cancellations: 1,
    };
    let instance = |id, capacity| Instance {
        id: InstanceId(id),
        kind: RailKind::Stripe,
        merchant: "store".into(),
        revision: 1,
        accepts_new: true,
        remaining: Some(money(capacity)),
    };
    let terms = offer(
        product,
        1.try_into().unwrap(),
        &limits,
        &[instance(1, 100), instance(2, 101)],
        start,
    )
    .ok()
    .unwrap();
    assert_eq!(terms.instance.id, InstanceId(2));
    let id = 1.try_into().unwrap();
    let mut order = Order {
        id,
        terms,
        cancelled_at: None,
        transaction: None,
    };
    let receipt = |minor, transaction: &str, at| Receipt {
        charge: ChargeRef {
            order: id,
            instance: InstanceId(2),
            merchant: "store".into(),
            remote: None,
        },
        transaction: transaction.into(),
        amount: money(minor),
        source: ConfirmationSource::Query,
        confirmed_at: at,
    };
    assert!(matches!(
        decide(&order, VerifiedFact::Paid(receipt(100, "first", start))),
        Err(Conflict::AmountMismatch)
    ));
    assert!(matches!(
        decide(&order, VerifiedFact::Paid(receipt(101, "first", end))),
        Ok(Effect::Late(_, LatePayment::Review))
    ));
    order.transaction = Some("first".into());
    assert!(matches!(
        decide(&order, VerifiedFact::Paid(receipt(101, "first", end))),
        Ok(Effect::Duplicate)
    ));
    assert!(matches!(
        decide(&order, VerifiedFact::Paid(receipt(101, "second", end))),
        Err(Conflict::ConflictingTransaction)
    ));
    let mut item = Fulfillment {
        order: id,
        item: 1.try_into().unwrap(),
        benefit,
        state: FulfillmentState::PausedForRefund,
    };
    assert!(matches!(plan(&item), Err(FulfillError::RefundPending)));
    item.state = FulfillmentState::Pending;
    assert!(plan(&item).is_ok());
}

#[test]
fn order_status_uses_the_observation_time_and_payment_facts() {
    use OrderState::*;
    for (paid, cancel, observed, expected) in [
        (None, None, 9, Pending),
        (None, None, 10, Expired),
        (None, Some(5), 11, Cancelled),
        (Some(6), Some(5), 7, Late),
        (Some(10), None, 11, Late),
        (Some(9), None, 11, Paid),
    ] {
        assert_eq!(OrderState::at(paid, cancel, 10, observed), expected);
    }
}
