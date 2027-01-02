use crate::http::{
    Operation,
    error::{Error, ErrorEnvelope},
    session::User,
    write::metadata,
};
use application::operations as ops;
use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;
type ReportSettings = Operation<access::Actor, (ops::Preference, Vec<ops::ReportDelivery>)>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Preference {
    enabled: bool,
    hour_utc: i32,
}

impl From<ops::Preference> for Preference {
    fn from(row: ops::Preference) -> Self {
        Self {
            enabled: row.enabled,
            hour_utc: row.hour_utc,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ReportDelivery {
    id: String,
    kind: String,
    state: String,
    attempts: i32,
    created_at: String,
}

impl From<ops::ReportDelivery> for ReportDelivery {
    fn from(row: ops::ReportDelivery) -> Self {
        Self {
            id: row.id.to_string(),
            kind: row.kind,
            state: row.state,
            attempts: row.attempts,
            created_at: row.created_at,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct MailConfigured(bool);

#[derive(Serialize, ToSchema)]
pub struct Reports {
    settings: Preference,
    deliveries: Vec<ReportDelivery>,
    configured: bool,
}
#[utoipa::path(get,path="/api/v2/admin/ops/reports",tag="operations",operation_id="reports",responses((status=200,body=Reports),(status="default",body=ErrorEnvelope)))]
pub(super) async fn reports(
    State((operations, MailConfigured(configured))): State<(ReportSettings, MailConfigured)>,
    User(actor): User,
) -> Result<Json<Reports>> {
    let (settings, deliveries) = operations(actor).await?;
    Ok(Json(Reports {
        settings: settings.into(),
        deliveries: deliveries.into_iter().map(ReportDelivery::from).collect(),
        configured,
    }))
}
#[utoipa::path(put,path="/api/v2/admin/ops/reports",tag="operations",operation_id="subscribeReports",params(("Idempotency-Key"=String,Header)),request_body=Preference,
 responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub async fn subscribe<S: ops::ReportCommands>(
    State(commands): State<S>,
    User(actor): User,
    h: HeaderMap,
    Json(body): Json<Preference>,
) -> Result<Json<String>> {
    let meta = metadata(&h, None, &("report", &body))?;
    Ok(Json(
        commands
            .change_report(
                &actor,
                meta,
                Some(ops::Preference {
                    enabled: body.enabled,
                    hour_utc: body.hour_utc,
                }),
            )
            .await?
            .to_string(),
    ))
}
#[utoipa::path(post,path="/api/v2/admin/ops/reports",tag="operations",operation_id="testReport",params(("Idempotency-Key"=String,Header)),responses((status=200,content_type="application/json",body=String),(status="default",body=ErrorEnvelope)))]
pub(super) async fn test<C: ops::ReportCommands>(
    State((commands, MailConfigured(configured))): State<(C, MailConfigured)>,
    User(actor): User,
    h: HeaderMap,
) -> Result<Json<String>> {
    let meta = metadata(&h, None, &"test")?;
    Ok(Json(
        ops::test_report(&commands, &actor, meta, configured)
            .await?
            .to_string(),
    ))
}

pub fn routes<C: ops::ReportCommands>(
    settings: ReportSettings,
    commands: C,
    mail_configured: bool,
) -> Router {
    let mail = MailConfigured(mail_configured);
    Router::new().route(
        "/admin/ops/reports",
        get(reports)
            .with_state((settings, mail))
            .merge(put(subscribe::<C>).with_state(commands.clone()))
            .merge(post(test::<C>).with_state((commands, mail))),
    )
}
