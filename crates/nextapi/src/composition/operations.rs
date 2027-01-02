use crate::integrations::Integrations;
use api::http::{
    bind,
    control::{self, metrics::LiveMetrics, operations, templates},
};
use axum::Router;
use runtime::{
    moderation::{DetectorProbe, Detectors},
    routing::{self, ModelRoutes},
};
use std::sync::Arc;
use storage::{PgOperations, PgPools, PgTrafficReports, RedisWaitRoom};

pub(super) fn bind_operations(
    db: &PgPools,
    config: Option<&Integrations>,
    origin: &str,
    models: ModelRoutes,
    waiting: Arc<RedisWaitRoom>,
    detectors: Detectors,
    metrics: LiveMetrics,
) -> Router {
    let mail = config.and_then(|cfg| cfg.email.as_ref());
    let submission = mail.and_then(|mailer| mailer.smtp.clone());
    let registration_open = application::site::registration_open(
        config.is_some_and(|cfg| cfg.publication.admin_only),
        mail.is_some_and(|m| m.policy.registration_open),
    );
    let probe = DetectorProbe {
        results: db.operation_results(),
        detectors: detectors.clone(),
        waiting: waiting.clone(),
    };
    let publication = config.map(|cfg| cfg.publication.clone());
    let realtime = models.realtime_models();
    let site = control::site::routes(
        publication,
        bind((db.members(), models), routing::public_prices),
        bind(db.control(), |store, ()| async move {
            store.public_site().await
        }),
        registration_open,
    );
    let stores = control::stores::routes(
        db.image_stores(),
        db.image_store_admin(),
        bind(
            db.image_stores(),
            |store, ()| async move { store.probe().await },
        ),
    );
    let usage = control::usage::routes(
        db.usage(),
        db.review(),
        super::wake_account(waiting.clone()),
    );
    let mail_probe = templates::probe_route(bind((submission, waiting), runtime::mail::probe));
    site.merge(control::profiles::routes(db.profile_fields()))
        .merge(control::candidates::routes(db.candidates()))
        .merge(control::overview::routes(db.overview()))
        .merge(stores)
        .merge(control::metrics::routes(
            db.monitoring(),
            realtime,
            metrics,
            db.metrics(),
        ))
        .merge(control::signals::routes(
            db.user_signals(),
            db.monitoring(),
            db.signals(),
            db.metrics(),
        ))
        .merge(control::announcements::routes(
            db.community(),
            db.announcements(),
        ))
        .merge(usage)
        .merge(control::audit::routes(
            db.audit(),
            config.and_then(|cfg| cfg.compliance_notice.clone()),
        ))
        .merge(templates::routes(db.mail_templates(), origin.into()))
        .merge(mail_probe)
        .merge(control::moderation::routes(
            detectors,
            probe,
            db.moderation(),
        ))
        .merge(operations::traffic::routes(
            bind(db.traffic_reports(), PgTrafficReports::traffic_buckets),
            db.telemetry(),
        ))
        .merge(operations::settings_routes(
            db.operations(),
            db.operation_commands(),
            db.telemetry(),
        ))
        .merge(operations::reports::routes(
            bind(db.operations(), PgOperations::report_settings),
            db.operation_commands(),
            mail.is_some(),
        ))
        .merge(operations::probes::routes(
            db.operations(),
            db.operation_commands(),
        ))
        .merge(control::settings::routes(db.control()))
}
