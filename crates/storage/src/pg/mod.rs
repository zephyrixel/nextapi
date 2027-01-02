// Pure named projections. SQLx owns column decoding here, while the target
// type belongs to another crate and must stay independent of the database.
// Delegate field conversions to domain TryFrom via SQLx. Keep multi-field rules explicit.
macro_rules! projection {
    ($row:ident => $target:path { $($(#[$attr:meta])* $field:ident : $ty:ty),+ $(,)? }) => {
        #[derive(sqlx::FromRow)]
        struct $row { $($(#[$attr])* $field: $ty),+ }

        impl From<$row> for $target {
            fn from(row: $row) -> Self {
                Self { $($field: row.$field),+ }
            }
        }
    };
}

fn project_rows<T>(rows: Vec<impl Into<T>>) -> Vec<T> {
    rows.into_iter().map(Into::into).collect()
}

mod accounts;
mod affiliates;
mod audit;
mod batch;
mod billing;
mod catalog;
mod checkout;
mod command;
mod community;
mod connections;
mod control;
mod dispatch;
mod entitlements;
mod factors;
mod finish;
mod governance;
mod grants;
mod grok;
mod identity;
mod installation;
pub use installation::PgInstallation;
mod image_stores;
mod import;
mod jobs;
mod keys;
mod ledger;
mod management;
mod mcp;
mod media;
mod members;
mod metrics;
#[cfg(test)]
mod migration_tests;
mod moderation;
mod monitor;
mod oauth;
mod operations;
mod orders;
mod passkeys;
mod payments;
mod presence;
mod production;
mod profiles;
mod promotions;
mod provider_objects;
mod proxies;
mod rebuild;
mod recovery;
mod refunds;
mod reports;
mod resets;
mod routing;
mod runs;
mod search;
mod signals;
mod slots;
mod tariffs;
mod telemetry;
#[cfg(test)]
mod tests;
mod usage;
mod voices;

use StorageError as Error;
pub use accounts::{PgAccounts, PgMailTemplates, PgPersonalProfile};
pub use affiliates::{PgAffiliateRules, PgAffiliates, PgPayouts};
pub use audit::PgAudit;
pub use catalog::{PgCatalog, PgCatalogAdmin, PgPricing};
pub use community::{PgAnnouncements, PgCommunity, PgRedemptions, PgVoucherAdmin};
pub use connections::{PgHealth, PgPools};
pub use control::{PgAccountBatches, PgControl};
pub use dispatch::PgDispatch;
pub use entitlements::{PgEntitlements, PgHardLimits, PgSubscriptions};
pub use factors::PgFactors;
pub use finish::PgHoldChanges;
pub use finish::PgSettlement;
pub use governance::{PgAccountReports, PgGovernance};
pub use grok::PgGrok;
pub use identity::members::PgMemberAdmin;
pub use identity::{PgDelegations, PgIdentity};
pub use image_stores::{PgImageStoreAdmin, PgImageStores};
pub use import::PgImport;
pub use keys::PgKeys;
pub use ledger::{PgAdjustments, PgLedger, PgReconciliation};
pub use management::PgManagement;
pub use mcp::PgMcp;
pub use members::PgMembers;
pub use metrics::{PgMetrics, PgMonitoring};
pub use moderation::PgModeration;
pub use monitor::PgAccountEgress;
pub use oauth::PgOAuth;
pub use oauth::{PgAccountBindings, PgAccountChecks, PgInferenceAccess};
pub use operations::{PgOperationCommands, PgOperations};
pub use orders::{PgOrders, PgPayments};
pub use passkeys::PgPasskeys;
pub use presence::PgPresence;
pub use production::PgMediaJobs;
pub use profiles::{PgCandidates, PgProfileFields};
pub use promotions::PgPromotions;
pub use provider_objects::PgProviderObjects;
pub use proxies::{PgProxies, PgResourceInventory, ProxyRoutes};
pub use rebuild::PgRebuild;
pub use recovery::{PgRecovery, PgReview};
pub use refunds::PgRefunds;
pub use reports::PgOverview;
pub use resets::PgResets;
pub use routing::{PgRouting, PgRoutingAdmin};
pub use runs::{AdmissionTiming, PgAdmission, PgOutputBinding};
pub use search::PgSearch;
pub use signals::{PgSignals, PgUserSignals};
pub use slots::PgLeases;
use sqlx::{PgPool, Postgres, Transaction};
pub use tariffs::PgTariffs;
pub use telemetry::{PgTelemetry, PgTrafficReports};
pub use usage::PgUsage;
pub use voices::PgVoices;

use application::write::{AuthenticatedWrite, WriteMeta};
use command::Command;
pub use command::PgOperationResults;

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

impl From<StorageError> for application::write::Failure {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Invalid => Self::Invalid,
            StorageError::Authentication => Self::Authentication,
            StorageError::Forbidden => Self::Forbidden,
            StorageError::Missing => Self::Missing,
            StorageError::Conflict => Self::Conflict,
            StorageError::Stale => Self::Stale,
            StorageError::Denied => Self::Denied,
            StorageError::Rate => Self::Rate,
            StorageError::CommitUnknown => Self::CommitUnknown,
            StorageError::Unavailable => Self::Unavailable,
        }
    }
}

impl From<application::write::Failure> for StorageError {
    fn from(error: application::write::Failure) -> Self {
        use application::write::Failure;
        match error {
            Failure::Invalid => Self::Invalid,
            Failure::Authentication => Self::Authentication,
            Failure::Forbidden => Self::Forbidden,
            Failure::Missing => Self::Missing,
            Failure::Conflict => Self::Conflict,
            Failure::Stale => Self::Stale,
            Failure::Denied => Self::Denied,
            Failure::Rate => Self::Rate,
            Failure::CommitUnknown => Self::CommitUnknown,
            Failure::Unavailable | Failure::Capacity | Failure::Upstream | Failure::Timeout => {
                Self::Unavailable
            }
        }
    }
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

static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!();

fn numeric(amount: &core_types::Amount) -> sqlx::types::BigDecimal {
    sqlx::types::BigDecimal::new(amount.atoms().into(), core_types::Amount::SCALE)
}

pub fn schema_version() -> Option<i64> {
    MIGRATIONS
        .iter()
        .next_back()
        .map(|migration| migration.version)
}
