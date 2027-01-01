use crate::http::{common::*, dto::*};
use access::Actor;
use storage::pg::control::Settings;

use application::site;

fn setting(section: &Section) -> Result<site::Setting> {
    match section {
        Section::Site => Ok(site::Setting::Title),
        Section::Billing => Ok(site::Setting::OrdersOpen),
        Section::Gateway => Ok(site::Setting::AdmissionOpen),
        _ => Err(ErrorCode::Unsatisfied),
    }
}

async fn view(control: &storage::PgControl, actor: &Actor, section: Section) -> Result<Response> {
    let (key, name) = setting(&section)?.key();
    let row = control.settings(key, Some(actor)).await?;
    let value = match (row.title, row.enabled) {
        (Some(title), None) => SettingValue::Text(title),
        (None, Some(enabled)) => SettingValue::Flag(enabled),
        _ => return Err(ErrorCode::Unavailable),
    };
    let rev = row.revision.to_string();
    Ok(tagged(
        &rev,
        SettingsView {
            section,
            revision: rev.clone(),
            fields: vec![Setting::Value {
                name: name.into(),
                value,
            }],
        },
    ))
}

#[utoipa::path(
    get, path = "/api/v2/admin/settings/{section}", operation_id = "getSettings",
    params(("section" = Section, Path)),
    responses(
        (status = 200, body = SettingsView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_settings(
    State(control): State<storage::PgControl>,
    User(actor): User,
    Path(section): Path<Section>,
) -> Result<Response> {
    actor.require("read_settings")?;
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
pub async fn update_settings(
    State(control): State<storage::PgControl>,
    User(actor): User,
    Path(section): Path<Section>,
    headers: HeaderMap,
    Json(body): Json<SettingsPatch>,
) -> Result<Response> {
    actor.require("settings")?;
    let setting = setting(&section)?;
    let (key, name) = setting.key();
    let rev = revision(&headers)?;
    let cmd = command(&actor, &headers, "settings", None, &(key, &body))?;
    let [change] = body.fields.as_slice() else {
        return Err(ErrorCode::InvalidInput);
    };
    if change.name != name {
        return Err(ErrorCode::InvalidInput);
    }
    let edit = match &change.change {
        NullableEdit::Set {
            value: SettingValue::Text(title),
        } => site::Edit::Text(title.clone()),
        NullableEdit::Set {
            value: SettingValue::Flag(flag),
        } => site::Edit::Flag(*flag),
        NullableEdit::Clear {} => site::Edit::Clear,
        _ => return Err(ErrorCode::InvalidInput),
    };
    let (title, enabled) = match setting.apply(edit).ok_or(ErrorCode::InvalidInput)? {
        site::Value::Text(title) => (Some(text(title)?), None),
        site::Value::Flag(flag) => (None, Some(flag)),
    };
    control
        .configure(
            cmd,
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
