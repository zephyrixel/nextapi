use crate::http::{
    dto::Reference,
    error::{Error, ErrorEnvelope},
    member_write::{self, MemberBatch, UserStatus},
    session::Admin,
    write::{WriteRequest, authenticated, revision},
};
use application::{
    members::{Create, Identities, Manage},
    write::Failure,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, patch, post, put},
};
use serde::{Deserialize, Serialize};
use std::future::Future;
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewMember {
    name: String,
    password: String,
}

#[utoipa::path(post,path="/api/v2/admin/users",tag="members",operation_id="createMember",request_body=NewMember,
 params(("Idempotency-Key"=String,Header)),responses((status=201,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn create<C, H, F>(
    State((members, hash)): State<(C, H)>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<NewMember>,
) -> Result<(StatusCode, Json<Reference>)>
where
    C: Create,
    H: Fn(String) -> F + Clone + Send + Sync + 'static,
    F: Future<Output = std::result::Result<String, Failure>> + Send,
{
    let name = input.name;
    if !access::registration::valid_local_name(&name) {
        return Err(Error::InvalidInput);
    }
    let cmd = authenticated(&actor, &h, None, &name)?;
    let verifier = hash(input.password).await?;
    let key = members.create_member(cmd, name, verifier).await?;
    Ok((
        StatusCode::CREATED,
        Json(Reference {
            id: key.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[utoipa::path(put,path="/api/v2/admin/users/batch",tag="members",operation_id="changeMembers",request_body=MemberBatch,
 params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn change<M: Manage>(
    State(members): State<M>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<MemberBatch>,
) -> Result<StatusCode> {
    let (write, change) = input.prepare(WriteRequest::console(&actor, &h))?;
    members.change_members(write, change).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(patch,path="/api/v2/admin/users/{id}",tag="members",operation_id="renameMember",request_body=String,
 params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn rename<M: Manage>(
    State(members): State<M>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
    Json(name): Json<String>,
) -> Result<StatusCode> {
    let (write, expected, name) =
        member_write::rename(WriteRequest::console(&actor, &h), key, name)?;
    members
        .maintain_member(write, key, expected, Some(name))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/v2/admin/users/{id}",tag="members",operation_id="deleteMember",
 params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn delete<M: Manage>(
    State(members): State<M>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, Some(key), &())?;
    members
        .maintain_member(cmd, key, revision(&h)?, None)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/v2/admin/users/{id}/identities",tag="members",operation_id="memberIdentities",
 params(("id"=String,Path)),responses((status=200,body=[String]),(status="default",body=ErrorEnvelope)))]
pub async fn identities<I: Identities>(
    State(oauth): State<I>,
    Admin(_): Admin,
    Path(key): Path<i64>,
) -> Result<Json<Vec<String>>> {
    Ok(Json(oauth.identity_issuers(key).await?))
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum RateChange {
    Set { rpm: i32 },
    Clear,
}

#[utoipa::path(put,path="/api/v2/admin/users/{id}/status",tag="overview",operation_id="setUserStatus",request_body=UserStatus,
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set_status<M: Manage>(
    State(members): State<M>,
    Admin(actor): Admin,
    Path(user): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<UserStatus>,
) -> Result<StatusCode> {
    let (write, expected, enabled) = body.prepare(WriteRequest::console(&actor, &headers), user)?;
    members.set_enabled(write, user, expected, enabled).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(put,path="/api/v2/admin/users/{id}/groups/{group}/rpm",tag="overview",operation_id="setGroupRpm",request_body=RateChange,
    params(("id"=String,Path),("group"=String,Path),("Idempotency-Key"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set_rpm<M: Manage>(
    State(members): State<M>,
    Admin(actor): Admin,
    Path((user, group)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(body): Json<RateChange>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &headers, Some(user), &(group, &body))?;
    let rpm = match body {
        RateChange::Set { rpm } if (0..=1_000_000).contains(&rpm) => Some(rpm),
        RateChange::Clear => None,
        _ => return Err(Error::InvalidInput),
    };
    members
        .change_rpm(
            cmd,
            user,
            group.try_into().map_err(|_| Error::NotFound)?,
            rpm,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<C, M, I, H, F>(create_member: C, manage: M, identities_store: I, hash: H) -> Router
where
    C: Create,
    M: Manage,
    I: Identities,
    H: Fn(String) -> F + Clone + Send + Sync + 'static,
    F: Future<Output = std::result::Result<String, Failure>> + Send + 'static,
{
    Router::new()
        .route(
            "/admin/users",
            post(create::<C, H, F>).with_state((create_member, hash)),
        )
        .route(
            "/admin/users/batch",
            put(change::<M>).with_state(manage.clone()),
        )
        .route(
            "/admin/users/{id}",
            patch(rename::<M>)
                .delete(delete::<M>)
                .with_state(manage.clone()),
        )
        .route(
            "/admin/users/{id}/status",
            put(set_status::<M>).with_state(manage.clone()),
        )
        .route(
            "/admin/users/{id}/groups/{group}/rpm",
            put(set_rpm::<M>).with_state(manage),
        )
        .route(
            "/admin/users/{id}/identities",
            get(identities::<I>).with_state(identities_store),
        )
}
