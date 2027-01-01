use access::Actor;
use application::site::{self, Settings, SettingsStore};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::http::{
    dto::{Money, NullableEdit},
    error::{Error, ErrorEnvelope},
    session::User,
    write::{metadata, revision, text},
};

type Result<T> = std::result::Result<T, Error>;

pub fn routes<S: SettingsStore>(store: S) -> Router {
    Router::new().route(
        "/admin/settings/{section}",
        get(get_settings::<S>)
            .patch(update_settings::<S>)
            .with_state(store),
    )
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Site,
    Identity,
    Mail,
    Gateway,
    Billing,
    Operations,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum SettingValue {
    Text(String),
    Flag(bool),
    Count(u32),
    List(Vec<String>),
    Money(Money),
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Setting {
    Value { name: String, value: SettingValue },
    Configured { name: String, configured: bool },
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SettingsView {
    pub section: Section,
    pub revision: String,
    pub fields: Vec<Setting>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingChange {
    pub name: String,
    pub change: NullableEdit<SettingValue>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsPatch {
    pub fields: Vec<SettingChange>,
}

fn setting(section: &Section) -> Result<site::Setting> {
    match section {
        Section::Site => Ok(site::Setting::Title),
        Section::Billing => Ok(site::Setting::OrdersOpen),
        Section::Gateway => Ok(site::Setting::AdmissionOpen),
        _ => Err(Error::Unsatisfied),
    }
}

async fn view(control: &impl SettingsStore, actor: &Actor, section: Section) -> Result<Response> {
    let (key, name) = setting(&section)?.key();
    let row = control.read_settings(key, actor).await?;
    let value = match (row.title, row.enabled) {
        (Some(title), None) => SettingValue::Text(title),
        (None, Some(enabled)) => SettingValue::Flag(enabled),
        _ => return Err(Error::Unavailable),
    };
    let rev = row.revision.to_string();
    Ok((
        [("etag", format!("\"{rev}\""))],
        Json(SettingsView {
            section,
            revision: rev.clone(),
            fields: vec![Setting::Value {
                name: name.into(),
                value,
            }],
        }),
    )
        .into_response())
}

#[utoipa::path(
    get, path = "/api/v2/admin/settings/{section}", operation_id = "getSettings",
    params(("section" = Section, Path)),
    responses(
        (status = 200, body = SettingsView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_settings<S: SettingsStore>(
    State(control): State<S>,
    User(actor): User,
    Path(section): Path<Section>,
) -> Result<Response> {
    actor
        .require("read_settings")
        .map_err(|_| Error::Forbidden)?;
    view(&control, &actor, section).await
}

#[utoipa::path(
    patch, path = "/api/v2/admin/settings/{section}", operation_id = "updateSettings",
    params(("section" = Section, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    request_body = SettingsPatch,
    responses(
        (status = 200, body = SettingsView),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn update_settings<S: SettingsStore>(
    State(control): State<S>,
    User(actor): User,
    Path(section): Path<Section>,
    headers: HeaderMap,
    Json(body): Json<SettingsPatch>,
) -> Result<Response> {
    actor.require("settings").map_err(|_| Error::Forbidden)?;
    let setting = setting(&section)?;
    let (key, name) = setting.key();
    let rev = revision(&headers)?;
    let write = metadata(&headers, None, &(key, &body))?;
    let [change] = body.fields.as_slice() else {
        return Err(Error::InvalidInput);
    };
    if change.name != name {
        return Err(Error::InvalidInput);
    }
    let edit = match &change.change {
        NullableEdit::Set {
            value: SettingValue::Text(title),
        } => site::Edit::Text(title.clone()),
        NullableEdit::Set {
            value: SettingValue::Flag(flag),
        } => site::Edit::Flag(*flag),
        NullableEdit::Clear {} => site::Edit::Clear,
        _ => return Err(Error::InvalidInput),
    };
    let (title, enabled) = match setting.apply(edit).ok_or(Error::InvalidInput)? {
        site::Value::Text(title) => (Some(text(title)?), None),
        site::Value::Flag(flag) => (None, Some(flag)),
    };
    control
        .configure(
            &actor,
            write,
            key,
            Settings {
                revision: rev,
                title,
                enabled,
            },
        )
        .await?;
    view(&control, &actor, section).await
}
