//! Persistence adapters and scoped read models. Database row mappings stay private.
pub mod migration;
pub mod objects;
pub mod pg;
pub mod read;
mod redis;

pub use pg::{
    PgAdjustments, PgAdmission, PgAffiliateRules, PgAffiliates, PgAnnouncements, PgAudit,
    PgCatalog, PgCommunity, PgDelegations, PgEntitlements, PgGrok, PgHardLimits, PgHoldChanges,
    PgIdentity, PgImageStores, PgLeases, PgLedger, PgMailTemplates, PgMediaJobs, PgMemberAdmin,
    PgMembers, PgOperations, PgOrders, PgOutputBinding, PgOverview, PgPayments, PgPayouts,
    PgPersonalProfile, PgProfileFields, PgPromotions, PgRecovery, PgRedemptions, PgRefunds,
    PgReview, PgSettlement, PgStorage, PgStore, PgSubscriptions, PgVoucherAdmin, StorageError,
};
pub use redis::RedisWaitRoom;
