use super::{
    PgAccountReports, PgAdjustments, PgAdmission, PgAffiliateRules, PgAffiliates, PgAnnouncements,
    PgAudit, PgCatalog, PgCommunity, PgDelegations, PgEntitlements, PgGovernance, PgGrok,
    PgHardLimits, PgHoldChanges, PgIdentity, PgImageStores, PgLeases, PgLedger, PgMailTemplates,
    PgManagement, PgManagementReports, PgMediaJobs, PgMemberAdmin, PgMembers, PgMetrics,
    PgMonitoring, PgOperationCommands, PgOperationResults, PgOperations, PgOrders, PgOutputBinding,
    PgOverview, PgPayments, PgPayouts, PgPersonalProfile, PgProfileFields, PgPromotions, PgProxies,
    PgRebuild, PgReconciliation, PgRecovery, PgRedemptions, PgRefunds, PgReview, PgSettlement,
    PgSignals, PgStore, PgSubscriptions, PgTelemetry, PgTrafficReports, PgUserSignals,
    PgVoucherAdmin, Result,
};
use sqlx::{
    Connection,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::time::Duration;

/// Split these capabilities at startup. Only the composition root needs the whole set.
pub struct PgStorage {
    pub store: PgStore,
    pub personal_profile: PgPersonalProfile,
    pub mail_templates: PgMailTemplates,
    pub affiliate_rules: PgAffiliateRules,
    pub payouts: PgPayouts,
    pub announcements: PgAnnouncements,
    pub voucher_admin: PgVoucherAdmin,
    pub redemptions: PgRedemptions,
    pub subscriptions: PgSubscriptions,
    pub hard_limits: PgHardLimits,
    pub delegations: PgDelegations,
    pub member_admin: PgMemberAdmin,
    pub profile_fields: PgProfileFields,
    pub promotions: PgPromotions,
    pub catalog: PgCatalog,
    pub audit: PgAudit,
    pub community: PgCommunity,
    pub affiliates: PgAffiliates,
    pub entitlements: PgEntitlements,
    pub ledger: PgLedger,
    pub grok: PgGrok,
    pub members: PgMembers,
    pub operation_commands: PgOperationCommands,
    pub monitoring: PgMonitoring,
    pub user_signals: PgUserSignals,
    pub traffic_reports: PgTrafficReports,
    pub reconciliation: PgReconciliation,
    pub account_reports: PgAccountReports,
    pub operation_results: PgOperationResults,
    pub management_reports: PgManagementReports,
    pub operations: PgOperations,
    pub metrics: PgMetrics,
    pub rebuild: PgRebuild,
    pub telemetry: PgTelemetry,
    pub signals: PgSignals,
    pub proxies: PgProxies,
    pub management: PgManagement,
    pub governance: PgGovernance,
    pub overview: PgOverview,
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
            personal_profile: PgPersonalProfile {
                ordinary: ordinary.clone(),
            },
            mail_templates: PgMailTemplates {
                ordinary: ordinary.clone(),
            },
            affiliate_rules: PgAffiliateRules {
                ordinary: ordinary.clone(),
            },
            payouts: PgPayouts {
                ordinary: ordinary.clone(),
            },
            announcements: PgAnnouncements {
                ordinary: ordinary.clone(),
            },
            voucher_admin: PgVoucherAdmin {
                ordinary: ordinary.clone(),
            },
            redemptions: PgRedemptions {
                ordinary: ordinary.clone(),
            },
            subscriptions: PgSubscriptions {
                ordinary: ordinary.clone(),
            },
            hard_limits: PgHardLimits {
                ordinary: ordinary.clone(),
            },
            delegations: PgDelegations {
                ordinary: ordinary.clone(),
            },
            member_admin: PgMemberAdmin {
                ordinary: ordinary.clone(),
            },
            profile_fields: PgProfileFields {
                ordinary: ordinary.clone(),
            },
            promotions: PgPromotions {
                ordinary: ordinary.clone(),
            },
            catalog: PgCatalog {
                ordinary: ordinary.clone(),
            },
            audit: PgAudit {
                ordinary: ordinary.clone(),
            },
            community: PgCommunity {
                ordinary: ordinary.clone(),
            },
            affiliates: PgAffiliates {
                ordinary: ordinary.clone(),
            },
            entitlements: PgEntitlements {
                ordinary: ordinary.clone(),
            },
            ledger: PgLedger {
                ordinary: ordinary.clone(),
            },
            grok: PgGrok {
                ordinary: ordinary.clone(),
            },
            members: PgMembers {
                ordinary: ordinary.clone(),
            },
            operation_commands: PgOperationCommands {
                ordinary: ordinary.clone(),
            },
            monitoring: PgMonitoring {
                ordinary: ordinary.clone(),
            },
            user_signals: PgUserSignals {
                ordinary: ordinary.clone(),
            },
            traffic_reports: PgTrafficReports {
                ordinary: ordinary.clone(),
            },
            reconciliation: PgReconciliation {
                ordinary: ordinary.clone(),
            },
            account_reports: PgAccountReports {
                ordinary: ordinary.clone(),
            },
            operation_results: PgOperationResults {
                ordinary: ordinary.clone(),
            },
            management_reports: PgManagementReports {
                ordinary: ordinary.clone(),
            },
            operations: PgOperations {
                ordinary: ordinary.clone(),
            },
            metrics: PgMetrics {
                ordinary: ordinary.clone(),
            },
            rebuild: PgRebuild {
                ordinary: ordinary.clone(),
            },
            telemetry: PgTelemetry {
                ordinary: ordinary.clone(),
            },
            signals: PgSignals {
                ordinary: ordinary.clone(),
            },
            proxies: PgProxies {
                ordinary: ordinary.clone(),
            },
            management: PgManagement {
                ordinary: ordinary.clone(),
            },
            governance: PgGovernance {
                ordinary: ordinary.clone(),
            },
            overview: PgOverview {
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
        let storage = PgStorage::from_options(PgConnectOptions::new_without_pgpass());
        let PgStorage {
            store,
            payments,
            refunds,
            media_jobs,
            settlement,
            recovery,
            leases,
            output_binding,
            ..
        } = &storage;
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
        let ordinary = [
            &storage.personal_profile.ordinary,
            &storage.mail_templates.ordinary,
            &storage.affiliate_rules.ordinary,
            &storage.payouts.ordinary,
            &storage.announcements.ordinary,
            &storage.voucher_admin.ordinary,
            &storage.redemptions.ordinary,
            &storage.subscriptions.ordinary,
            &storage.hard_limits.ordinary,
            &storage.delegations.ordinary,
            &storage.member_admin.ordinary,
            &storage.profile_fields.ordinary,
            &storage.promotions.ordinary,
            &storage.catalog.ordinary,
            &storage.audit.ordinary,
            &storage.community.ordinary,
            &storage.affiliates.ordinary,
            &storage.entitlements.ordinary,
            &storage.ledger.ordinary,
            &storage.grok.ordinary,
            &storage.members.ordinary,
            &storage.operation_commands.ordinary,
            &storage.monitoring.ordinary,
            &storage.user_signals.ordinary,
            &storage.traffic_reports.ordinary,
            &storage.reconciliation.ordinary,
            &storage.account_reports.ordinary,
            &storage.operation_results.ordinary,
            &storage.management_reports.ordinary,
            &storage.operations.ordinary,
            &storage.metrics.ordinary,
            &storage.rebuild.ordinary,
            &storage.telemetry.ordinary,
            &storage.signals.ordinary,
            &storage.proxies.ordinary,
            &storage.management.ordinary,
            &storage.governance.ordinary,
            &storage.overview.ordinary,
            &storage.identity.ordinary,
            &storage.adjustments.ordinary,
            &storage.orders.ordinary,
            &storage.payments.ordinary,
            &storage.refunds.ordinary,
            &storage.image_stores.ordinary,
            &storage.admission.ordinary,
            &storage.hold_changes.ordinary,
            &storage.review.ordinary,
            &storage.media_jobs.ordinary,
        ];
        assert!(ordinary.iter().all(|pool| pool.is_closed()));
        assert!(!settlement.settlement.is_closed());
        assert!(!recovery.recovery.is_closed());
        assert!(pools[1..].iter().all(|p| !p.is_closed()));
        assert!(!leases.renewal.is_closed());
        store.renewal.close().await;
        assert!(leases.renewal.is_closed());
        assert!(!output_binding.settlement.is_closed());
        store.settlement.close().await;
        assert!(output_binding.settlement.is_closed());
        assert!(media_jobs.settlement.is_closed());
        payments.callback.close().await;
        assert!(payments.callback.is_closed() && refunds.callback.is_closed());
        store.recovery.close().await;
        assert!(refunds.recovery.is_closed());
    }
}
