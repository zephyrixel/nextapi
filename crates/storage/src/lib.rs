//! Persistence adapters and scoped read models. Database row mappings stay private.
pub mod migration;
pub mod objects;
pub mod pg;
pub mod read;
mod redis;

pub use pg::{
    PgAccountReports, PgAdjustments, PgAdmission, PgAffiliateRules, PgAffiliates, PgAnnouncements,
    PgAudit, PgCatalog, PgCommunity, PgDelegations, PgEntitlements, PgGovernance, PgGrok,
    PgHardLimits, PgHoldChanges, PgIdentity, PgImageStores, PgLeases, PgLedger, PgMailTemplates,
    PgManagement, PgManagementReports, PgMediaJobs, PgMemberAdmin, PgMembers, PgMetrics,
    PgMonitoring, PgOperationCommands, PgOperationResults, PgOperations, PgOrders, PgOutputBinding,
    PgOverview, PgPayments, PgPayouts, PgPersonalProfile, PgProfileFields, PgPromotions, PgProxies,
    PgRebuild, PgReconciliation, PgRecovery, PgRedemptions, PgRefunds, PgReview, PgSettlement,
    PgSignals, PgStorage, PgStore, PgSubscriptions, PgTelemetry, PgTrafficReports, PgUserSignals,
    PgVoucherAdmin, StorageError,
};
pub use redis::RedisWaitRoom;
