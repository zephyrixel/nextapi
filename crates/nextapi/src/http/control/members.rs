use super::state::{LoginBudget, MemberAdmin};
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
    State(MemberAdmin(members)): State<MemberAdmin>,
    State(LoginBudget(budget)): State<LoginBudget>,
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
    let cmd = command(&actor, &h, "create_member", None, &name)?;
    let verifier = super::accounts::password_hash(budget, input.password, None).await?;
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
    State(MemberAdmin(members)): State<MemberAdmin>,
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
    let cmd = write.command("change_members", None, &input)?;
    if !(1..=100).contains(&input.members.len())
        || input.groups.as_ref().is_some_and(|g| g.len() > 100)
        || input.capacity.is_some_and(|v| !(0..=10000).contains(&v))
        || input.rpm.is_some_and(|v| v <= 0)
        || (input.capacity.is_none() && input.rpm.is_none() && input.groups.is_none())
    {
        return Err(ErrorCode::InvalidInput);
    }
    members
        .change_members(
            cmd,
            storage::pg::members::MemberChange {
                members: input
                    .members
                    .iter()
                    .map(|v| Ok((typed_id(&v.id)?, id(&v.revision)?)))
                    .collect::<Result<_>>()?,
                groups: input
                    .groups
                    .map(|groups| groups.iter().map(|g| typed_id(g)).collect::<Result<_>>())
                    .transpose()?,
                rpm: input.rpm,
                capacity: input.capacity,
            },
        )
        .await?;
    Ok(())
}

#[utoipa::path(patch,path="/api/v2/admin/users/{id}",operation_id="renameMember",request_body=String,
 params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn rename(
    State(MemberAdmin(members)): State<MemberAdmin>,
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
    let cmd = write.command("rename_member", Some(key), &name)?;
    members
        .maintain_member(cmd, expected, Some(text(name)?))
        .await?;
    Ok(())
}

#[utoipa::path(delete,path="/api/v2/admin/users/{id}",operation_id="deleteMember",
 params(("id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn delete(
    State(MemberAdmin(members)): State<MemberAdmin>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let cmd = command(&actor, &h, "delete_member", Some(key), &())?;
    members.maintain_member(cmd, revision(&h)?, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/v2/admin/users/{id}/identities",operation_id="memberIdentities",
 params(("id"=String,Path)),responses((status=200,body=[String]),(status="default",body=ErrorEnvelope)))]
pub async fn identities(
    State(app): State<Services>,
    Admin(_): Admin,
    Path(key): Path<i64>,
) -> Result<Json<Vec<String>>> {
    Ok(Json(app.store.identity_issuers(key).await?))
}
