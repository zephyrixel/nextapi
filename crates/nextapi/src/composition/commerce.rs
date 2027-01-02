use crate::integrations::Integrations;
use api::http::{bind, control, federation, payment};
use axum::Router;
use runtime::{
    checkout::{self, Channel},
    refunds::Refunds,
};
use std::sync::Arc;
use storage::PgPools;

pub(super) fn bind_payments(
    db: &PgPools,
    config: Option<&Integrations>,
    origin: &str,
    refunds: Refunds,
    #[cfg(feature = "fixtures")] simulator: Option<Arc<payments::simulated::Simulated>>,
) -> (Router, Router) {
    let channel = config.map(|cfg| Channel {
        rails: cfg.rails.clone(),
        sealing: cfg.sealing.clone(),
    });
    let rails = config.map(|cfg| cfg.rails.clone());
    let notices = payment::notices(bind((db.payments(), rails), checkout::orders::notice));
    let orders = checkout::orders::Checkout {
        orders: db.orders(),
        payments: db.payments(),
        channel: channel.clone(),
    };
    let wechat = checkout::wechat::Checkout {
        orders: db.orders(),
        payments: db.payments(),
        identity: db.identity(),
        channel,
    };
    let options = config
        .map(crate::config::integration_options::public)
        .map(Arc::new);
    let console = control::orders::routes(orders, db.orders())
        .merge(payment::wechat::routes(wechat, origin.into()))
        .merge(control::products::routes(
            options.as_ref().map(|options| options.products.clone()),
            db.payments(),
        ))
        .merge(federation::options::routes(options, db.payments()))
        .merge(control::refunds::routes(
            db.refunds(),
            bind(refunds, Refunds::approve),
        ))
        .merge(control::referrals::routes(
            db.affiliates(),
            db.affiliate_rules(),
            db.payouts(),
        ))
        .merge(control::promotions::routes(db.promotions()))
        .merge(control::vouchers::routes(
            db.community(),
            db.voucher_admin(),
            db.redemptions(),
        ))
        .merge(control::wallet::routes(db.ledger()))
        .merge(control::subscriptions::routes(
            db.entitlements(),
            db.subscriptions(),
        ))
        .merge(control::adjustments::routes(db.adjustments()))
        .merge(control::receipts::routes(db.operation_results()))
        .merge(control::finance::routes(
            db.reconciliation(),
            db.rebuild(),
            db.hard_limits(),
            db.entitlements(),
        ))
        .merge(control::finance::archive_route(db.rebuild()));
    #[cfg(feature = "fixtures")]
    let (notices, console) = {
        use api::http::fixtures::payment;
        let simulated = checkout::simulated::Checkout {
            simulator,
            payments: db.payments(),
        };
        let console = console.merge(payment::order_routes(bind(
            simulated.clone(),
            checkout::simulated::Checkout::issue,
        )));
        let notices = notices.merge(payment::notice_routes(bind(
            simulated,
            checkout::simulated::Checkout::receive,
        )));
        (notices, console)
    };
    (notices, console)
}
