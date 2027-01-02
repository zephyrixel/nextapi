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

pub(super) struct Publication {
    pub site: Option<Arc<application::site::Publication>>,
    pub registration_open: bool,
    pub compliance_notice: Option<String>,
    pub submission: Option<Arc<runtime::mail::Submission>>,
    pub mail_enabled: bool,
}

pub(super) fn bind_operations(
    db: &PgPools,
    publication: Publication,
    origin: &str,
    models: ModelRoutes,
    waiting: Arc<RedisWaitRoom>,
    detectors: Detectors,
    metrics: LiveMetrics,
) -> Router {
    let probe = DetectorProbe {
        results: db.operation_results(),
        detectors: detectors.clone(),
        waiting: waiting.clone(),
    };
    let realtime = models.realtime_models();
    let site = control::site::routes(
        publication.site,
        bind((db.members(), models), routing::public_prices),
        bind(db.control(), |store, ()| async move {
            store.public_site().await
        }),
        publication.registration_open,
    );
    let stores = control::stores::routes(db.image_stores(), db.image_store_admin());
    let usage = control::usage::routes(
        db.usage(),
        bind(db.review(), storage::PgReview::resolve),
        super::wake_account(waiting.clone()),
    );
    let mail_probe = templates::probe_route(bind(
        (publication.submission, waiting),
        runtime::mail::probe,
    ));
    site.merge(control::profiles::routes(db.profile_fields()))
        .merge(control::candidates::routes(bind(
            db.candidates(),
            storage::PgCandidates::scoped,
        )))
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
            publication.compliance_notice,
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
            publication.mail_enabled,
        ))
        .merge(operations::probes::routes(
            db.operations(),
            db.operation_commands(),
        ))
        .merge(control::settings::routes(db.control()))
}
