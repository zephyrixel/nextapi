use application::write::AuthenticatedWrite;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use core_types::GroupId;
use pool::routes::{CheckedPublication, Publication, Rejection};
use std::sync::Arc;

use crate::http::{Operation, error::Error, session::Admin, write};

type Read = Operation<GroupId, serde_json::Value>;
type Publish = Operation<(AuthenticatedWrite, i64, i64, CheckedPublication), i64>;
type PlatformAvailable = dyn Fn(&str) -> bool + Send + Sync;
type AliasAvailable = dyn Fn(&str, &str) -> bool + Send + Sync;

#[derive(Clone)]
struct Routing {
    supports_platform: Arc<PlatformAvailable>,
    has_alias: Arc<AliasAvailable>,
    publish: Publish,
}

pub fn routes(
    supports_platform: impl Fn(&str) -> bool + Send + Sync + 'static,
    has_alias: impl Fn(&str, &str) -> bool + Send + Sync + 'static,
    publish: Publish,
    read: Read,
) -> Router {
    let routing = Routing {
        supports_platform: Arc::new(supports_platform),
        has_alias: Arc::new(has_alias),
        publish,
    };
    Router::new().route(
        "/admin/groups/{id}/policy",
        get(get_policy)
            .with_state(read)
            .merge(axum::routing::put(put_policy).with_state(routing)),
    )
}

async fn get_policy(
    State(read): State<Read>,
    Admin(_): Admin,
    Path(group): Path<i64>,
) -> Result<Json<serde_json::Value>, Error> {
    Ok(Json(
        read(group.try_into().map_err(|_| Error::NotFound)?).await?,
    ))
}

async fn put_policy(
    State(routing): State<Routing>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    headers: HeaderMap,
    Json(policy): Json<Publication>,
) -> Result<StatusCode, Error> {
    let cmd = write::authenticated(&actor, &headers, Some(group), &policy)?;
    let checked = policy
        .check(
            |operation| wire::profiles::for_operation(operation).is_some(),
            &*routing.supports_platform,
            &*routing.has_alias,
        )
        .map_err(|rejection| match rejection {
            Rejection::Invalid => Error::InvalidInput,
            Rejection::Unsupported => Error::Unsatisfied,
        })?;
    let revision = write::revision(&headers)?;
    (routing.publish)((cmd, group, revision, checked)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{bind, boundary, session::Session};
    use access::Actor;
    use access::session::ConsolePolicy;
    use axum::{body::Body, http::Request, middleware};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    #[tokio::test]
    async fn policy_put_shares_the_existing_path_and_protection() {
        let session = Session {
            load: Arc::new(|digest| {
                Box::pin(async move {
                    let admin = digest == crate::http::session::digest("operator");
                    Ok(Actor {
                        avatar: None,
                        id: 8,
                        name: String::new(),
                        display_name: None,
                        password_generation: 0,
                        revision: 1,
                        admin,
                        scopes: vec![],
                        batch_groups: vec![],
                        review_groups: vec![],
                        order_instances: vec![],
                        reconciliation_owners: vec![],
                        setting_sections: vec![],
                        groups: vec![],
                    })
                })
            }),
            throttle: Arc::new(|_| Box::pin(async { Ok(()) })),
            policy: ConsolePolicy {
                admin_only: false,
                exempt_admin_control: false,
            },
        };
        let writes = Arc::new(AtomicUsize::new(0));
        let count = writes.clone();
        let controls = routes(
            |platform| platform == "gemini",
            |_, _| false,
            bind(
                count,
                |count,
                 (write, group, revision, policy): (
                    AuthenticatedWrite,
                    i64,
                    i64,
                    CheckedPublication,
                )| {
                    async move {
                        assert_eq!(write.actor, 8);
                        assert_eq!((group, revision), (42, 9));
                        assert_eq!(write.meta.key, "publish");
                        assert_eq!(policy.into_policy().display_upstream, Some(vec![]));
                        count.fetch_add(1, Ordering::Relaxed);
                        Ok::<_, application::write::Failure>(group)
                    }
                },
            ),
            bind((), |(), group: GroupId| async move {
                Ok::<_, application::write::Failure>(serde_json::json!({"id":group.get()}))
            }),
        );
        let origin = "https://nextapi.example";
        let router = Router::new().nest(
            "/api/v2",
            controls.route_layer(axum::Extension(session)).route_layer(
                middleware::from_fn_with_state(origin.to_owned(), boundary::origin),
            ),
        );
        let uri = "/api/v2/admin/groups/42/policy";
        let get = Request::get(uri)
            .header("cookie", "session=operator")
            .body(Body::empty())
            .unwrap();
        assert_eq!(router.clone().oneshot(get).await.unwrap().status(), 200);
        let valid = r#"{"mixed":false,"sort_order":3,"rules":[],"display_upstream":[]}"#;
        let invalid = r#"{"mixed":false,"sort_order":3,"rules":[{"endpoint":"chat","pattern":"a","prefix":false,"priority":1,"platforms":["gemini"]}]}"#;
        for (site, cookie, body, version, expected) in [
            (
                "https://other.example",
                "operator",
                valid,
                Some("\"9\""),
                403,
            ),
            (origin, "member", valid, Some("\"9\""), 403),
            (origin, "operator", invalid, None, 400),
            (origin, "operator", valid, None, 428),
            (origin, "operator", valid, Some("\"9\""), 204),
        ] {
            let request = Request::put(uri)
                .header("origin", site)
                .header("cookie", format!("session={cookie}"))
                .header("content-type", "application/json")
                .header("idempotency-key", "publish");
            let request = match version {
                Some(version) => request.header("if-match", version),
                None => request,
            };
            let response = router
                .clone()
                .oneshot(request.body(Body::from(body)).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), expected);
        }
        assert_eq!(writes.load(Ordering::Relaxed), 1);
    }
}
