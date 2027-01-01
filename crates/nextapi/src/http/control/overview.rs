use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UserStatus {
    enabled: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum RateChange {
    Set { rpm: i32 },
    Clear,
}

#[utoipa::path(put,path="/api/v2/admin/users/{id}/status",operation_id="setUserStatus",request_body=UserStatus,
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set_status(
    State(members): State<storage::PgMemberAdmin>,
    Admin(actor): Admin,
    Path(user): Path<i64>,
    headers: HeaderMap,
    Json(body): Json<UserStatus>,
) -> Result<StatusCode> {
    set_member_status(
        &members,
        WriteRequest::console(&actor, &headers),
        user,
        body,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn set_member_status(
    members: &storage::PgMemberAdmin,
    write: WriteRequest<'_>,
    user: i64,
    body: UserStatus,
) -> Result<()> {
    let expected = write.revision()?;
    let cmd = write.authenticated(Some(user), &body)?;
    members
        .set_enabled(cmd, user, expected, body.enabled)
        .await?;
    Ok(())
}

#[utoipa::path(put,path="/api/v2/admin/users/{id}/groups/{group}/rpm",operation_id="setGroupRpm",request_body=RateChange,
    params(("id"=String,Path),("group"=String,Path),("Idempotency-Key"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn set_rpm(
    State(members): State<storage::PgMemberAdmin>,
    Admin(actor): Admin,
    Path((user, group)): Path<(i64, i64)>,
    headers: HeaderMap,
    Json(body): Json<RateChange>,
) -> Result<StatusCode> {
    let cmd = authenticated_write(&actor, &headers, Some(user), &(group, &body))?;
    let rpm = match body {
        RateChange::Set { rpm } if (0..=1_000_000).contains(&rpm) => Some(rpm),
        RateChange::Clear => None,
        _ => return Err(ErrorCode::InvalidInput),
    };
    members
        .change_rpm(
            cmd,
            user,
            group.try_into().map_err(|_| ErrorCode::NotFound)?,
            rpm,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
