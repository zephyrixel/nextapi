use crate::http::{
    error::{Error, ErrorEnvelope},
    session::User,
    write,
};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::HeaderMap,
    routing::get,
};

type Result<T> = std::result::Result<T, Error>;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use application::profiles as stored;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileField {
    id: Option<String>,
    name: String,
    kind: String,
    position: i32,
    from_display_name: bool,
    revision: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Attribute {
    user_id: String,
    field_id: String,
    value: Option<String>,
    revision: String,
}

fn number(value: &str) -> Result<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|v| *v >= 0)
        .ok_or(Error::InvalidInput)
}

impl From<stored::ProfileField> for ProfileField {
    fn from(field: stored::ProfileField) -> Self {
        Self {
            id: field.id.map(|id| id.to_string()),
            name: field.name,
            kind: field.kind,
            position: field.position,
            from_display_name: field.from_display_name,
            revision: field.revision.to_string(),
        }
    }
}

impl TryFrom<ProfileField> for stored::ProfileField {
    type Error = Error;
    fn try_from(field: ProfileField) -> Result<Self> {
        Ok(Self {
            id: field.id.as_deref().map(number).transpose()?,
            name: field.name,
            kind: field.kind,
            position: field.position,
            from_display_name: field.from_display_name,
            revision: number(&field.revision)?,
        })
    }
}

impl From<stored::Attribute> for Attribute {
    fn from(value: stored::Attribute) -> Self {
        Self {
            user_id: value.user_id.to_string(),
            field_id: value.field_id.to_string(),
            value: value.value,
            revision: value.revision.to_string(),
        }
    }
}

impl TryFrom<Attribute> for stored::Attribute {
    type Error = Error;
    fn try_from(value: Attribute) -> Result<Self> {
        Ok(Self {
            user_id: number(&value.user_id)?,
            field_id: number(&value.field_id)?,
            value: value.value,
            revision: number(&value.revision)?,
        })
    }
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    fields: Vec<ProfileField>,
    values: Vec<Attribute>,
}

#[utoipa::path(get,path="/api/v2/admin/profiles",operation_id="profiles",params(("users"=Option<String>,Query)),
 responses((status=200,body=Profiles),(status="default",body=ErrorEnvelope)))]
pub async fn profiles<S: stored::Profiles>(
    State(profile_fields): State<S>,
    User(actor): User,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<Profiles>> {
    actor.require("profiles").map_err(|_| Error::Forbidden)?;
    let values = if let Some(users) = q.users {
        profile_fields
            .attributes(
                &users
                    .split(',')
                    .map(write::id)
                    .collect::<Result<Vec<_>>>()?,
            )
            .await?
    } else {
        vec![]
    };
    Ok(Json(Profiles {
        fields: profile_fields
            .fields()
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
        values: values.into_iter().map(Into::into).collect(),
    }))
}
#[derive(Deserialize)]
pub struct ProfileQuery {
    users: Option<String>,
}

#[utoipa::path(put,path="/api/v2/admin/profiles",operation_id="saveProfiles",params(("Idempotency-Key"=String,Header)),request_body=Profiles,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn save_profiles<S: stored::Profiles>(
    State(profiles): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Profiles>,
) -> Result<Json<String>> {
    let meta = write::metadata(&h, None, &body)?;
    Ok(Json(
        profiles
            .save(
                &actor,
                meta,
                body.fields
                    .into_iter()
                    .map(TryInto::try_into)
                    .collect::<Result<_>>()?,
                body.values
                    .into_iter()
                    .map(TryInto::try_into)
                    .collect::<Result<_>>()?,
            )
            .await?
            .to_string(),
    ))
}

pub fn routes<S: stored::Profiles>(store: S) -> Router {
    Router::new().route(
        "/admin/profiles",
        get(profiles::<S>).put(save_profiles::<S>).with_state(store),
    )
}
