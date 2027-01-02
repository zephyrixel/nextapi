//! Bind the MCP transport to the console and the PostgreSQL delegation store.
use api::http::bind;
use api::http::mcp::{self, Connection};
use axum::Router;
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom};
use tokio_util::sync::CancellationToken;

pub(super) fn bind_tools(
    db: &PgPools,
    origin: String,
    admin_only: bool,
    shutdown: CancellationToken,
    model_routes: crate::routing::ModelRoutes,
    waiting: Arc<RedisWaitRoom>,
) -> Router {
    use mcp::dispatch::{self, CatalogTools, CommerceTools, KeyTools, MemberTools, ReportsTools};
    let dispatch = dispatch::dispatcher(
        MemberTools {
            manage: db.member_admin(),
            channels: bind(db.members(), storage::PgMembers::member_channels),
        },
        KeyTools { keys: db.keys() },
        CatalogTools {
            catalog: db.catalog(),
            edit: db.catalog_admin(),
            management: db.management(),
            availability: model_routes,
            wake: super::wake_account(waiting.clone()),
        },
        ReportsTools {
            overview: db.overview(),
            usage: db.usage(),
        },
        CommerceTools {
            entitlements: db.entitlements(),
            subscriptions: db.subscriptions(),
            adjustments: bind(db.adjustments(), storage::PgAdjustments::adjust),
        },
    );
    let connection = Connection {
        mcp: db.mcp(),
        origin: origin.clone(),
        admin_only,
        version: env!("CARGO_PKG_VERSION"),
        throttle: Arc::new(move |user| {
            let waiting = waiting.clone();
            Box::pin(async move {
                waiting
                    .throttle_subject("mcp", user, access::delegation::MCP_LIMIT)
                    .await
                    .map_err(Into::into)
            })
        }),
    };
    mcp::routes(connection, shutdown, dispatch).merge(mcp::oauth::public_routes(origin, db.mcp()))
}
