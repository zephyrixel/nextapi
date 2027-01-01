use commerce::OrderState;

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
