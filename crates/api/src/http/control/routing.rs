use access::Actor;
use application::write::{Failure, WriteMeta};
use axum::{
    Json, Router,
    extract::{FromRef, FromRequestParts, Path, State},
    http::{HeaderMap, StatusCode, request::Parts},
    routing::get,
};
use pool::routes::{CheckedPublication, Publication, Rejection};
use std::{future::Future, sync::Arc};

use crate::http::{error::Error, profiles::profiles, session::Session, write};

type PlatformAvailable = dyn Fn(&str) -> bool + Send + Sync;
type AliasAvailable = dyn Fn(&str, &str) -> bool + Send + Sync;

#[derive(Clone)]
struct Routing<P, R> {
    session: Session,
    supports_platform: Arc<PlatformAvailable>,
    has_alias: Arc<AliasAvailable>,
    publish: P,
    read: R,
}

impl<P, R> FromRef<Routing<P, R>> for Session {
    fn from_ref(state: &Routing<P, R>) -> Self {
        state.session.clone()
    }
}

pub fn routes<S, P, F, R, G>(
    session: Session,
    supports_platform: impl Fn(&str) -> bool + Send + Sync + 'static,
    has_alias: impl Fn(&str, &str) -> bool + Send + Sync + 'static,
    publish: P,
    read: R,
) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    P: Fn(Actor, WriteMeta, i64, i64, CheckedPublication) -> F + Clone + Send + Sync + 'static,
    F: Future<Output = Result<(), Failure>> + Send + 'static,
    R: Fn(i64) -> G + Clone + Send + Sync + 'static,
    G: Future<Output = Result<serde_json::Value, Failure>> + Send + 'static,
{
    Router::new()
        .route(
            "/admin/groups/{id}/policy",
            get(get_policy::<P, R, G>).put(put_policy::<P, F, R>),
        )
        .with_state(Routing {
            session,
            supports_platform: Arc::new(supports_platform),
            has_alias: Arc::new(has_alias),
            publish,
            read,
        })
}

struct Admin(Actor);

impl<S: Sync> FromRequestParts<S> for Admin
where
    Session: FromRef<S>,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Error> {
        Ok(Self(Session::from_ref(state).admin(parts).await?))
    }
}

async fn get_policy<P, R, G>(
    State(routing): State<Routing<P, R>>,
    Admin(_): Admin,
    Path(group): Path<i64>,
) -> Result<Json<serde_json::Value>, Error>
where
    P: Clone + Send + Sync + 'static,
    R: Fn(i64) -> G + Clone + Send + Sync + 'static,
    G: Future<Output = Result<serde_json::Value, Failure>> + Send + 'static,
{
    Ok(Json((routing.read)(group).await?))
}

async fn put_policy<P, F, R>(
    State(routing): State<Routing<P, R>>,
    Admin(actor): Admin,
    Path(group): Path<i64>,
    headers: HeaderMap,
    Json(policy): Json<Publication>,
) -> Result<StatusCode, Error>
where
    P: Fn(Actor, WriteMeta, i64, i64, CheckedPublication) -> F + Clone + Send + Sync + 'static,
    F: Future<Output = Result<(), Failure>> + Send + 'static,
    R: Clone + Send + Sync + 'static,
{
    let meta = write::metadata(&headers, Some(group), &policy)?;
    let checked = policy
        .check(
            |operation| profiles(operation).is_some(),
            &*routing.supports_platform,
            &*routing.has_alias,
        )
        .map_err(|rejection| match rejection {
            Rejection::Invalid => Error::InvalidInput,
            Rejection::Unsupported => Error::Unsatisfied,
        })?;
    let revision = write::revision(&headers)?;
    (routing.publish)(actor, meta, group, revision, checked).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::boundary;
    use access::session::ConsolePolicy;
    use axum::{body::Body, http::Request, middleware};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    #[tokio::test]
    async fn policy_put_shares_the_existing_path_and_protection() {
        let session = Session::new(
            |digest| async move {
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
            },
            |_, _, _| async { Ok(()) },
            ConsolePolicy {
                admin_only: false,
                exempt_admin_control: false,
            },
        );
        let writes = Arc::new(AtomicUsize::new(0));
        let count = writes.clone();
        let controls = routes::<(), _, _, _, _>(
            session,
            |platform| platform == "gemini",
            |_, _| false,
            move |actor, meta, group, revision, policy| {
                let count = count.clone();
                async move {
                    assert!(actor.admin);
                    assert_eq!((group, revision), (42, 9));
                    assert_eq!(meta.key, "publish");
                    assert_eq!(policy.into_policy().display_upstream, Some(vec![]));
                    count.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }
            },
            |group| async move { Ok(serde_json::json!({"id":group})) },
        );
        let origin = "https://nextapi.example";
        let router = Router::new().nest(
            "/api/v2",
            controls.route_layer(middleware::from_fn_with_state(
                origin.to_owned(),
                boundary::origin,
            )),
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
