use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope, Reference},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewMember {
    name: String,
    password: String,
}

#[utoipa::path(post,path="/api/v2/admin/users",operation_id="createMember",request_body=NewMember,
 params(("Idempotency-Key"=String,Header)),responses((status=201,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn create(
    State((members, crate::composition::LoginBudget(budget))): State<(
        storage::PgMemberAdmin,
        crate::composition::LoginBudget,
    )>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<NewMember>,
) -> Result<(StatusCode, Json<Reference>)> {
    let name = text(input.name)?;
    if name.len() > 96
        || name.starts_with("external-")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(ErrorCode::InvalidInput);
    }
    let cmd = authenticated_write(&actor, &h, None, &name)?;
    let verifier = runtime::credentials::password_hash(budget, input.password, None).await?;
    let key = members.create_member(cmd, name, verifier).await?;
    Ok((
        StatusCode::CREATED,
        Json(Reference {
            id: key.to_string(),
            revision: "1".into(),
        }),
    ))
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberBatch {
    members: Vec<Reference>,
    groups: Option<Vec<String>>,
    capacity: Option<i32>,
    rpm: Option<i32>,
}

#[utoipa::path(put,path="/api/v2/admin/users/batch",operation_id="changeMembers",request_body=MemberBatch,
 params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn change(
    State(members): State<storage::PgMemberAdmin>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<MemberBatch>,
) -> Result<StatusCode> {
    edit_members(&members, WriteRequest::console(&actor, &h), input).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn edit_members(
    members: &storage::PgMemberAdmin,
    write: WriteRequest<'_>,
    input: MemberBatch,
) -> Result<()> {
    let actor = write.actor;
    let meta = write.metadata(None, &input)?;
    let change = application::members::Change::checked(
        input
            .members
            .iter()
            .map(|v| Ok((typed_id(&v.id)?, id(&v.revision)?)))
            .collect::<Result<_>>()?,
        input
            .groups
            .map(|groups| groups.iter().map(|g| typed_id(g)).collect::<Result<_>>())
            .transpose()?,
        input.capacity,
        input.rpm,
    )
    .map_err(api::http::error::Error::from)?;
    members.change_members(actor, meta, change).await?;
    Ok(())
}

#[utoipa::path(patch,path="/api/v2/admin/users/{id}",operation_id="renameMember",request_body=String,
 params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn rename(
    State(members): State<storage::PgMemberAdmin>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
    Json(name): Json<String>,
) -> Result<StatusCode> {
    rename_member(&members, WriteRequest::console(&actor, &h), key, name).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn rename_member(
    members: &storage::PgMemberAdmin,
    write: WriteRequest<'_>,
    key: i64,
    name: String,
) -> Result<()> {
    if name.chars().any(char::is_control) {
        return Err(ErrorCode::InvalidInput);
    }
    let expected = write.revision()?;
    let cmd = write.authenticated(Some(key), &name)?;
    members
        .maintain_member(cmd, key, expected, Some(text(name)?))
        .await?;
    Ok(())
}

#[utoipa::path(delete,path="/api/v2/admin/users/{id}",operation_id="deleteMember",
 params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn delete(
    State(members): State<storage::PgMemberAdmin>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let cmd = authenticated_write(&actor, &h, Some(key), &())?;
    members
        .maintain_member(cmd, key, revision(&h)?, None)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/v2/admin/users/{id}/identities",operation_id="memberIdentities",
 params(("id"=String,Path)),responses((status=200,body=[String]),(status="default",body=ErrorEnvelope)))]
pub async fn identities(
    State(oauth): State<storage::PgOAuth>,
    Admin(_): Admin,
    Path(key): Path<i64>,
) -> Result<Json<Vec<String>>> {
    Ok(Json(oauth.identity_issuers(key).await?))
}
