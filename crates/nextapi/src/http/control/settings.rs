use crate::http::dto::*;

#[utoipa::path(
    get, path = "/api/v2/admin/settings/{section}", operation_id = "getSettings",
    params(("section" = Section, Path)),
    responses(
        (status = 200, body = SettingsView, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn get_settings(_section: Section) -> Result<SettingsView, ErrorEnvelope> {
    todo!()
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
    _section: Section,
    _operation_id: String,
    _revision: String,
    _body: SettingsPatch,
) -> Result<SettingsView, ErrorEnvelope> {
    todo!()
}
