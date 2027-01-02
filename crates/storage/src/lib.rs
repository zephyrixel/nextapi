//! Persistence adapters and scoped read models. Database row mappings stay private.
pub mod migration;
pub mod pg;
mod redis;

pub use pg::{
    AdmissionTiming, PgAccountBatches, PgAccountBindings, PgAccountChecks, PgAccountEgress,
    PgAccountReports, PgAccounts, PgAdjustments, PgAdmission, PgAffiliateRules, PgAffiliates,
    PgAnnouncements, PgAudit, PgCandidates, PgCatalog, PgCatalogAdmin, PgCommunity, PgControl,
    PgDelegations, PgDispatch, PgEntitlements, PgFactors, PgGovernance, PgGrok, PgHardLimits,
    PgHealth, PgHoldChanges, PgIdentity, PgImageStores, PgImport, PgInferenceAccess,
    PgInstallation, PgKeys, PgLeases, PgLedger, PgMailTemplates, PgManagement, PgMcp, PgMediaJobs,
    PgMemberAdmin, PgMembers, PgMetrics, PgModeration, PgMonitoring, PgOAuth, PgOperationCommands,
    PgOperationResults, PgOperations, PgOrders, PgOutputBinding, PgOverview, PgPasskeys,
    PgPayments, PgPayouts, PgPersonalProfile, PgPools, PgPresence, PgPricing, PgProfileFields,
    PgPromotions, PgProviderObjects, PgProxies, PgRebuild, PgReconciliation, PgRecovery,
    PgRedemptions, PgRefunds, PgResets, PgResourceInventory, PgReview, PgRouting, PgRoutingAdmin,
    PgSearch, PgSettlement, PgSignals, PgSubscriptions, PgTariffs, PgTelemetry, PgTrafficReports,
    PgUsage, PgUserSignals, PgVoices, PgVoucherAdmin, ProxyRoutes, StorageError,
};
pub use redis::RedisWaitRoom;

pub fn schema_version() -> Option<i64> {
    pg::MIGRATIONS
        .iter()
        .next_back()
        .map(|migration| migration.version)
}
