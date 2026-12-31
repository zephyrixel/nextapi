pub mod accounts;
pub mod affiliates;
pub mod audit;
pub mod batch;
pub mod catalog;
mod command;
pub mod community;
mod connections;
pub mod control;
pub mod dispatch;
pub mod entitlements;
pub mod factors;
mod finish;
pub mod governance;
pub mod grok;
pub mod identity;
pub mod image_stores;
mod import;
pub mod jobs;
pub mod ledger;
mod management;
pub mod mcp;
pub mod media;
pub mod members;
pub mod metrics;
pub mod moderation;
pub mod monitor;
pub mod oauth;
pub mod operations;
pub mod orders;
pub mod overview;
pub mod payments;
pub mod presence;
pub mod production;
pub mod profiles;
pub mod promotions;
pub mod provider_objects;
pub mod proxies;
pub mod rebuild;
mod recovery;
mod refunds;
pub mod resets;
pub mod routing;
pub mod runs;
pub mod search;
pub mod signals;
mod slots;
pub mod tariffs;
pub mod telemetry;
#[cfg(test)]
mod tests;
pub mod usage;
pub mod voices;
pub mod work;

use StorageError as Error;
pub use accounts::{PgMailTemplates, PgPersonalProfile};
pub use affiliates::{PgAffiliateRules, PgAffiliates, PgPayouts};
pub use audit::PgAudit;
pub use catalog::PgCatalog;
pub use community::{PgAnnouncements, PgCommunity, PgRedemptions, PgVoucherAdmin};
pub use connections::PgStorage;
pub use entitlements::{PgEntitlements, PgHardLimits, PgSubscriptions};
pub use finish::PgHoldChanges;
pub use finish::{PgRecovery, PgReview, PgSettlement};
pub use governance::{PgAccountReports, PgGovernance};
pub use grok::PgGrok;
pub use identity::{PgDelegations, PgIdentity};
pub use image_stores::PgImageStores;
pub use ledger::{PgAdjustments, PgLedger, PgReconciliation};
pub use management::{PgManagement, PgManagementReports};
pub use members::{PgMemberAdmin, PgMembers};
pub use metrics::{PgMetrics, PgMonitoring};
pub use operations::{PgOperationCommands, PgOperations};
pub use orders::{PgOrders, PgPayments};
pub use overview::PgOverview;
pub use production::PgMediaJobs;
pub use profiles::PgProfileFields;
pub use promotions::PgPromotions;
pub use proxies::PgProxies;
pub use rebuild::PgRebuild;
pub use refunds::PgRefunds;
pub use runs::{PgAdmission, PgOutputBinding};
pub use signals::{PgSignals, PgUserSignals};
pub use slots::PgLeases;
use sqlx::{PgPool, Postgres, Transaction};
pub use telemetry::{PgTelemetry, PgTrafficReports};

pub use command::{Command, Operation, PgOperationResults};

pub struct PgStore {
    pub routes: proxies::ProxyRoutes,
    ordinary: PgPool,
    renewal: PgPool,
    settlement: PgPool,
    recovery: PgPool,
}
type Tx<'a> = Transaction<'a, Postgres>;
type Result<T> = std::result::Result<T, Error>;
type Time = chrono::DateTime<chrono::Utc>;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database unavailable")]
    Unavailable,
    #[error("invalid input")]
    Invalid,
    #[error("not authenticated")]
    Authentication,
    #[error("insufficient scope")]
    Forbidden,
    #[error("resource not found")]
    Missing,
    #[error("revision changed")]
    Stale,
    #[error("conflicting operation")]
    Conflict,
    #[error("not eligible")]
    Denied,
    #[error("rate exceeded")]
    Rate,
    #[error("commit not confirmed")]
    CommitUnknown,
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::PoolTimedOut => {
                eprintln!("database pool timeout");
                Self::Unavailable
            }
            sqlx::Error::RowNotFound => Self::Missing,
            sqlx::Error::Database(e) if e.is_unique_violation() => Self::Conflict,
            sqlx::Error::Database(e) if e.is_foreign_key_violation() || e.is_check_violation() => {
                Self::Invalid
            }
            sqlx::Error::Database(e) => {
                // Never include SQL parameters, server detail or connection strings.
                eprintln!("database error code {:?}", e.code());
                Self::Unavailable
            }
            _ => Self::Unavailable,
        }
    }
}

pub static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!();

pub fn numeric(amount: &core_types::Amount) -> sqlx::types::BigDecimal {
    sqlx::types::BigDecimal::new(amount.atoms().into(), core_types::Amount::SCALE)
}

impl PgStore {
    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.ordinary).await?;
        Ok(())
    }
}
