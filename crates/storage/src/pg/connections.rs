use super::{
    PgAdjustments, PgAdmission, PgCatalog, PgHoldChanges, PgIdentity, PgImageStores, PgLeases,
    PgMediaJobs, PgOrders, PgOutputBinding, PgPayments, PgRecovery, PgRefunds, PgReview,
    PgSettlement, PgStore, Result,
};
use sqlx::{
    Connection,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::time::Duration;

/// Split these capabilities at startup. Only the composition root needs the whole set.
pub struct PgStorage {
    pub store: PgStore,
    pub catalog: PgCatalog,
    pub identity: PgIdentity,
    pub adjustments: PgAdjustments,
    pub orders: PgOrders,
    pub payments: PgPayments,
    pub refunds: PgRefunds,
    pub media_jobs: PgMediaJobs,
    pub image_stores: PgImageStores,
    pub admission: PgAdmission,
    pub leases: PgLeases,
    pub output_binding: PgOutputBinding,
    pub hold_changes: PgHoldChanges,
    pub settlement: PgSettlement,
    pub review: PgReview,
    pub recovery: PgRecovery,
}

impl PgStorage {
    pub async fn connect(endpoint: &str) -> Result<Self> {
        let storage = Self::from_options(endpoint.parse()?);
        storage.store.ping().await?;
        Ok(storage)
    }

    fn from_options(options: PgConnectOptions) -> Self {
        let pool = |limit| {
            PgPoolOptions::new()
                .max_connections(limit)
                // SQLx checks the connection on return. Avoid a second
                // round trip on immediate reuse, but probe idle sockets.
                .test_before_acquire(false)
                .before_acquire(|conn, meta| {
                    Box::pin(async move {
                        if meta.idle_for >= Duration::from_secs(1) {
                            conn.ping().await?;
                        }
                        Ok(true)
                    })
                })
                .acquire_timeout(Duration::from_secs(8))
                .connect_lazy_with(options.clone())
        };
        let ordinary = pool(24);
        let renewal = pool(4);
        let settlement = pool(8);
        let callback = pool(2);
        let recovery = pool(2);
        Self {
            catalog: PgCatalog {
                ordinary: ordinary.clone(),
            },
            identity: PgIdentity {
                ordinary: ordinary.clone(),
            },
            adjustments: PgAdjustments {
                ordinary: ordinary.clone(),
            },
            orders: PgOrders {
                ordinary: ordinary.clone(),
            },
            payments: PgPayments {
                ordinary: ordinary.clone(),
                callback: callback.clone(),
            },
            refunds: PgRefunds {
                ordinary: ordinary.clone(),
                callback: callback.clone(),
                recovery: recovery.clone(),
            },
            media_jobs: PgMediaJobs {
                ordinary: ordinary.clone(),
                settlement: settlement.clone(),
            },
            image_stores: PgImageStores {
                ordinary: ordinary.clone(),
            },
            admission: PgAdmission {
                ordinary: ordinary.clone(),
            },
            leases: PgLeases {
                renewal: renewal.clone(),
            },
            output_binding: PgOutputBinding {
                settlement: settlement.clone(),
            },
            hold_changes: PgHoldChanges {
                ordinary: ordinary.clone(),
            },
            settlement: PgSettlement {
                settlement: settlement.clone(),
            },
            review: PgReview {
                ordinary: ordinary.clone(),
            },
            recovery: PgRecovery {
                recovery: recovery.clone(),
            },
            store: PgStore {
                routes: super::proxies::ProxyRoutes {
                    ordinary: ordinary.clone(),
                },
                ordinary,
                renewal,
                settlement,
                recovery,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn capabilities_share_their_assigned_pools() {
        let PgStorage {
            store,
            catalog,
            identity,
            adjustments,
            orders,
            payments,
            refunds,
            media_jobs,
            image_stores,
            admission,
            leases,
            output_binding,
            hold_changes,
            settlement,
            review,
            recovery,
        } = PgStorage::from_options(PgConnectOptions::new_without_pgpass());
        let pools = [
            &store.ordinary,
            &store.renewal,
            &store.settlement,
            &payments.callback,
            &store.recovery,
        ];
        assert_eq!(
            pools.map(|p| p.options().get_max_connections()),
            [24, 4, 8, 2, 2]
        );
        store.ordinary.close().await;
        assert!(catalog.ordinary.is_closed());
        assert!(identity.ordinary.is_closed());
        assert!(adjustments.ordinary.is_closed());
        assert!(orders.ordinary.is_closed());
        assert!(payments.ordinary.is_closed() && refunds.ordinary.is_closed());
        assert!(image_stores.ordinary.is_closed());
        assert!(admission.ordinary.is_closed());
        assert!(hold_changes.ordinary.is_closed());
        assert!(review.ordinary.is_closed());
        assert!(!settlement.settlement.is_closed());
        assert!(!recovery.recovery.is_closed());
        assert!(pools[1..].iter().all(|p| !p.is_closed()));
        assert!(!leases.renewal.is_closed());
        store.renewal.close().await;
        assert!(leases.renewal.is_closed());
        assert!(!output_binding.settlement.is_closed());
        store.settlement.close().await;
        assert!(output_binding.settlement.is_closed());
        assert!(media_jobs.ordinary.is_closed() && media_jobs.settlement.is_closed());
        payments.callback.close().await;
        assert!(payments.callback.is_closed() && refunds.callback.is_closed());
        store.recovery.close().await;
        assert!(refunds.recovery.is_closed());
    }
}
