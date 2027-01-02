use super::{
    PgAccountBatches, PgAccountBindings, PgAccountChecks, PgAccountEgress, PgAccountReports,
    PgAccounts, PgAdjustments, PgAdmission, PgAffiliateRules, PgAffiliates, PgAnnouncements,
    PgAudit, PgCandidates, PgCatalog, PgCatalogAdmin, PgCommunity, PgControl, PgDelegations,
    PgDispatch, PgEntitlements, PgFactors, PgGovernance, PgGrok, PgHardLimits, PgHoldChanges,
    PgIdentity, PgImageStoreAdmin, PgImageStores, PgImport, PgInferenceAccess, PgInstallation,
    PgKeys, PgLeases, PgLedger, PgMailTemplates, PgManagement, PgMcp, PgMediaJobs, PgMemberAdmin,
    PgMembers, PgMetrics, PgModeration, PgMonitoring, PgOAuth, PgOperationCommands,
    PgOperationResults, PgOperations, PgOrders, PgOutputBinding, PgOverview, PgPasskeys,
    PgPayments, PgPayouts, PgPersonalProfile, PgPresence, PgPricing, PgProfileFields, PgPromotions,
    PgProviderObjects, PgProxies, PgRebuild, PgReconciliation, PgRecovery, PgRedemptions,
    PgRefunds, PgResets, PgResourceInventory, PgReview, PgRouting, PgRoutingAdmin, PgSearch,
    PgSettlement, PgSignals, PgSubscriptions, PgTariffs, PgTelemetry, PgTrafficReports, PgUsage,
    PgUserSignals, PgVoices, PgVoucherAdmin, ProxyRoutes, Result,
};
use sqlx::{
    Connection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::time::Duration;

/// Keep counts and rows from different statements on one snapshot.
pub(super) async fn read_snapshot(pool: &PgPool) -> Result<super::Tx<'static>> {
    Ok(pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .await?)
}

#[derive(Clone)]
pub struct PgHealth {
    pub(super) ordinary: PgPool,
}

impl PgHealth {
    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.ordinary).await?;
        Ok(())
    }
}

/// Shared connection pools. Each adapter is constructed where it is wired into
/// a route, command, or worker, and retains only the pools it needs.
pub struct PgPools {
    pools: Pools,
}

macro_rules! ordinary_adapters {
    ($($name:ident: $adapter:ident,)*) => {
        $(
            pub fn $name(&self) -> $adapter {
                $adapter { ordinary: self.pools.ordinary.clone() }
            }
        )*
    };
}

impl PgPools {
    pub async fn connect(endpoint: &str) -> Result<Self> {
        let db = Self::from_options(endpoint.parse()?);
        db.health().ping().await?;
        Ok(db)
    }

    fn from_options(options: PgConnectOptions) -> Self {
        Self {
            pools: Pools::new(options),
        }
    }

    pub fn accounts(&self) -> PgAccounts {
        PgAccounts {
            ordinary: self.pools.ordinary.clone(),
            recovery: self.pools.recovery.clone(),
        }
    }

    pub fn dispatch(&self) -> PgDispatch {
        PgDispatch {
            ordinary: self.pools.ordinary.clone(),
            settlement: self.pools.settlement.clone(),
        }
    }

    pub fn account_checks(&self) -> PgAccountChecks {
        PgAccountChecks {
            renewal: self.pools.renewal.clone(),
        }
    }

    pub fn payments(&self) -> PgPayments {
        PgPayments {
            ordinary: self.pools.ordinary.clone(),
            callback: self.pools.callback.clone(),
        }
    }

    pub fn refunds(&self) -> PgRefunds {
        PgRefunds {
            ordinary: self.pools.ordinary.clone(),
            callback: self.pools.callback.clone(),
            recovery: self.pools.recovery.clone(),
        }
    }

    pub fn media_jobs(&self) -> PgMediaJobs {
        PgMediaJobs {
            ordinary: self.pools.ordinary.clone(),
            settlement: self.pools.settlement.clone(),
        }
    }

    pub fn leases(&self) -> PgLeases {
        PgLeases {
            renewal: self.pools.renewal.clone(),
        }
    }

    pub fn output_binding(&self) -> PgOutputBinding {
        PgOutputBinding {
            settlement: self.pools.settlement.clone(),
        }
    }

    pub fn settlement(&self) -> PgSettlement {
        PgSettlement {
            settlement: self.pools.settlement.clone(),
        }
    }

    pub fn recovery(&self) -> PgRecovery {
        PgRecovery {
            recovery: self.pools.recovery.clone(),
        }
    }

    pub fn voices(&self) -> PgVoices {
        PgVoices {
            ordinary: self.pools.ordinary.clone(),
            settlement: self.pools.settlement.clone(),
        }
    }

    ordinary_adapters! {
        health: PgHealth,
        control: PgControl,
        factors: PgFactors,
        personal_profile: PgPersonalProfile,
        mail_templates: PgMailTemplates,
        affiliate_rules: PgAffiliateRules,
        payouts: PgPayouts,
        announcements: PgAnnouncements,
        voucher_admin: PgVoucherAdmin,
        redemptions: PgRedemptions,
        subscriptions: PgSubscriptions,
        hard_limits: PgHardLimits,
        delegations: PgDelegations,
        member_admin: PgMemberAdmin,
        profile_fields: PgProfileFields,
        promotions: PgPromotions,
        account_bindings: PgAccountBindings,
        account_egress: PgAccountEgress,
        account_batches: PgAccountBatches,
        candidates: PgCandidates,
        catalog_admin: PgCatalogAdmin,
        inference_access: PgInferenceAccess,
        pricing: PgPricing,
        proxy_routes: ProxyRoutes,
        resource_inventory: PgResourceInventory,
        routing: PgRouting,
        routing_admin: PgRoutingAdmin,
        tariffs: PgTariffs,
        catalog: PgCatalog,
        audit: PgAudit,
        community: PgCommunity,
        affiliates: PgAffiliates,
        entitlements: PgEntitlements,
        ledger: PgLedger,
        grok: PgGrok,
        members: PgMembers,
        operation_commands: PgOperationCommands,
        monitoring: PgMonitoring,
        user_signals: PgUserSignals,
        traffic_reports: PgTrafficReports,
        reconciliation: PgReconciliation,
        account_reports: PgAccountReports,
        operation_results: PgOperationResults,
        operations: PgOperations,
        metrics: PgMetrics,
        rebuild: PgRebuild,
        telemetry: PgTelemetry,
        signals: PgSignals,
        proxies: PgProxies,
        management: PgManagement,
        governance: PgGovernance,
        moderation: PgModeration,
        overview: PgOverview,
        installation: PgInstallation,
        identity: PgIdentity,
        keys: PgKeys,
        adjustments: PgAdjustments,
        orders: PgOrders,
        image_stores: PgImageStores,
        image_store_admin: PgImageStoreAdmin,
        admission: PgAdmission,
        hold_changes: PgHoldChanges,
        review: PgReview,
        oauth: PgOAuth,
        import: PgImport,
        mcp: PgMcp,
        usage: PgUsage,
        provider_objects: PgProviderObjects,
        presence: PgPresence,
        passkeys: PgPasskeys,
        resets: PgResets,
        search: PgSearch,
    }
}

struct Pools {
    ordinary: PgPool,
    renewal: PgPool,
    settlement: PgPool,
    callback: PgPool,
    recovery: PgPool,
}

impl Pools {
    fn new(options: PgConnectOptions) -> Self {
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
        Self {
            ordinary: pool(24),
            renewal: pool(4),
            settlement: pool(8),
            callback: pool(2),
            recovery: pool(2),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn capabilities_share_their_assigned_pools() {
        let storage = PgPools::from_options(PgConnectOptions::new_without_pgpass());
        let payments = storage.payments();
        let refunds = storage.refunds();
        let media_jobs = storage.media_jobs();
        let settlement = storage.settlement();
        let recovery = storage.recovery();
        let leases = storage.leases();
        let output_binding = storage.output_binding();

        let pools = [
            &storage.health().ordinary,
            &storage.account_checks().renewal,
            &storage.settlement().settlement,
            &payments.callback,
            &storage.recovery().recovery,
        ];
        assert_eq!(
            pools.map(|p| p.options().get_max_connections()),
            [24, 4, 8, 2, 2]
        );
        storage.health().ordinary.close().await;
        let ordinary = [
            &storage.accounts().ordinary,
            &storage.installation().ordinary,
            &storage.control().ordinary,
            &storage.dispatch().ordinary,
            &storage.factors().ordinary,
            &storage.personal_profile().ordinary,
            &storage.mail_templates().ordinary,
            &storage.affiliate_rules().ordinary,
            &storage.payouts().ordinary,
            &storage.announcements().ordinary,
            &storage.voucher_admin().ordinary,
            &storage.redemptions().ordinary,
            &storage.subscriptions().ordinary,
            &storage.hard_limits().ordinary,
            &storage.delegations().ordinary,
            &storage.member_admin().ordinary,
            &storage.profile_fields().ordinary,
            &storage.promotions().ordinary,
            &storage.catalog().ordinary,
            &storage.account_bindings().ordinary,
            &storage.account_egress().ordinary,
            &storage.account_batches().ordinary,
            &storage.candidates().ordinary,
            &storage.catalog_admin().ordinary,
            &storage.inference_access().ordinary,
            &storage.pricing().ordinary,
            &storage.proxy_routes().ordinary,
            &storage.resource_inventory().ordinary,
            &storage.routing().ordinary,
            &storage.routing_admin().ordinary,
            &storage.tariffs().ordinary,
            &storage.audit().ordinary,
            &storage.community().ordinary,
            &storage.affiliates().ordinary,
            &storage.entitlements().ordinary,
            &storage.ledger().ordinary,
            &storage.grok().ordinary,
            &storage.members().ordinary,
            &storage.operation_commands().ordinary,
            &storage.monitoring().ordinary,
            &storage.user_signals().ordinary,
            &storage.traffic_reports().ordinary,
            &storage.reconciliation().ordinary,
            &storage.account_reports().ordinary,
            &storage.operation_results().ordinary,
            &storage.operations().ordinary,
            &storage.metrics().ordinary,
            &storage.rebuild().ordinary,
            &storage.telemetry().ordinary,
            &storage.signals().ordinary,
            &storage.proxies().ordinary,
            &storage.management().ordinary,
            &storage.governance().ordinary,
            &storage.overview().ordinary,
            &storage.identity().ordinary,
            &storage.adjustments().ordinary,
            &storage.orders().ordinary,
            &storage.payments().ordinary,
            &storage.refunds().ordinary,
            &storage.image_stores().ordinary,
            &storage.admission().ordinary,
            &storage.hold_changes().ordinary,
            &storage.review().ordinary,
            &storage.media_jobs().ordinary,
            &storage.moderation().ordinary,
            &storage.oauth().ordinary,
            &storage.import().ordinary,
            &storage.mcp().ordinary,
            &storage.usage().ordinary,
            &storage.provider_objects().ordinary,
            &storage.voices().ordinary,
            &storage.presence().ordinary,
            &storage.resets().ordinary,
            &storage.search().ordinary,
        ];
        assert!(ordinary.iter().all(|pool| pool.is_closed()));
        assert!(!settlement.settlement.is_closed());
        assert!(!recovery.recovery.is_closed());
        assert!(pools[1..].iter().all(|p| !p.is_closed()));
        assert!(!leases.renewal.is_closed());
        assert!(!storage.account_checks().renewal.is_closed());
        storage.account_checks().renewal.close().await;
        assert!(leases.renewal.is_closed());
        assert!(storage.account_checks().renewal.is_closed());
        assert!(!output_binding.settlement.is_closed());
        storage.settlement().settlement.close().await;
        assert!(output_binding.settlement.is_closed());
        assert!(media_jobs.settlement.is_closed());
        assert!(storage.voices().settlement.is_closed());
        assert!(storage.dispatch().settlement.is_closed());
        payments.callback.close().await;
        assert!(payments.callback.is_closed() && refunds.callback.is_closed());
        storage.recovery().recovery.close().await;
        assert!(refunds.recovery.is_closed());
        assert!(storage.accounts().recovery.is_closed());
    }
}
