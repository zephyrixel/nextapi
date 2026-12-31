use super::{PgImageStores, PgStore, Result};
use sqlx::{
    Connection,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::time::Duration;

/// Split these capabilities at startup. Only the composition root needs the whole set.
pub struct PgStorage {
    pub store: PgStore,
    pub image_stores: PgImageStores,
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
        Self {
            image_stores: PgImageStores {
                ordinary: ordinary.clone(),
            },
            store: PgStore {
                ordinary,
                renewal: pool(4),
                settlement: pool(8),
                callback: pool(2),
                recovery: pool(2),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn image_queries_share_only_the_ordinary_pool() {
        let PgStorage {
            store,
            image_stores,
        } = PgStorage::from_options(PgConnectOptions::new_without_pgpass());
        let pools = [
            &store.ordinary,
            &store.renewal,
            &store.settlement,
            &store.callback,
            &store.recovery,
        ];
        assert_eq!(
            pools.map(|p| p.options().get_max_connections()),
            [24, 4, 8, 2, 2]
        );
        assert!(!image_stores.ordinary.is_closed());
        store.ordinary.close().await;
        assert!(image_stores.ordinary.is_closed());
        assert!(pools[1..].iter().all(|p| !p.is_closed()));
    }
}
