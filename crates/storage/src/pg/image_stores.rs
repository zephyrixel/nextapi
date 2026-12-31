use super::Result;
use sqlx::PgPool;

/// The list handler gets a projection, with no administrative write capability.
///
/// ```compile_fail,E0599
/// async fn retire(stores: &storage::PgImageStores, cmd: storage::pg::Command) {
///     stores.retire_store(cmd, 1).await.unwrap();
/// }
/// ```
///
/// ```compile_fail,E0599
/// async fn adjust(stores: &storage::PgImageStores, cmd: storage::pg::Command, change: core_types::Amount) {
///     stores.adjust(cmd, 1, None, change, String::new()).await.unwrap();
/// }
/// ```
///
/// ```compile_fail,E0616
/// fn pool(stores: &storage::PgImageStores) -> &sqlx::PgPool {
///     &stores.ordinary
/// }
/// ```
#[derive(Clone)]
pub struct PgImageStores {
    pub(super) ordinary: PgPool,
}

#[derive(sqlx::FromRow)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub retention_hours: i32,
    pub active: bool,
    pub objects: i64,
}

impl PgImageStores {
    pub async fn list(&self) -> Result<Vec<Profile>> {
        Ok(sqlx::query_as(
            "SELECT s.id, s.name, s.retention_hours, s.active,
                    (SELECT count(*) FROM image_jobs j
                     WHERE j.storage_profile = s.id AND j.state IN ('completed','sending','queued')) AS objects
             FROM image_stores s WHERE s.retired_at IS NULL ORDER BY s.id",
        )
        .fetch_all(&self.ordinary)
        .await?)
    }
}
