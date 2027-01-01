use crate::http::{common::*, dto::*};
use access::Actor;
use storage::pg::control::Settings;

fn field(section: &Section) -> Result<(&'static str, &'static str)> {
    match section {
        Section::Site => Ok(("site", "title")),
        Section::Billing => Ok(("billing", "orders_open")),
        Section::Gateway => Ok(("gateway", "admission_open")),
        _ => Err(ErrorCode::Unsatisfied),
    }
}

async fn view(control: &storage::PgControl, actor: &Actor, section: Section) -> Result<Response> {
    let (key, name) = field(&section)?;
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
    let (key, name) = field(&section)?;
    let rev = revision(&headers)?;
    let cmd = command(&actor, &headers, "settings", None, &(key, &body))?;
    let [change] = body.fields.as_slice() else {
        return Err(ErrorCode::InvalidInput);
    };
    if change.name != name {
        return Err(ErrorCode::InvalidInput);
    }
    let (title, enabled) = match (&section, &change.change) {
        (
            Section::Site,
            NullableEdit::Set {
                value: SettingValue::Text(v),
            },
        ) => (Some(text(v.clone())?), None),
        (Section::Site, NullableEdit::Clear {}) => (Some("NextAPI".into()), None),
        (
            Section::Billing | Section::Gateway,
            NullableEdit::Set {
                value: SettingValue::Flag(b),
            },
        ) => (None, Some(*b)),
        _ => return Err(ErrorCode::InvalidInput),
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
