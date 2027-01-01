mod common;
pub mod control;
pub mod dto;
pub mod federation;
pub(crate) use api::http::boundary::Rejections;
mod av;
mod images;
mod inference;
pub mod mcp;
use crate::{composition, moderation};
use axum::{
    Router,
    routing::{delete, get, patch, post},
};
use control::{accounts, identity};
use std::sync::Arc;
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use utoipa::{OpenApi, openapi};

pub fn contract() -> openapi::OpenApi {
    api::contract::export(control::RemainingControlApi::openapi())
}

pub(crate) struct Runtime {
    pub integrations: crate::integrations::Configured,
    pub checks: runtime::checks::Checks,
    pub refund_driver: runtime::refunds::Refunds,
    pub inference: crate::invoke::Driver,
    pub waiting: Arc<storage::RedisWaitRoom>,
    pub model_routes: crate::routing::ModelRoutes,
    pub origin: String,
    pub shutdown: CancellationToken,
    pub tasks: TaskTracker,
    pub rejections: Arc<Rejections>,
    pub downloads: composition::Downloads,
    pub inspection: moderation::Inspection,
    pub detector_probe: moderation::DetectorProbe,
    pub admission_budget: composition::AdmissionBudget,
    #[cfg(feature = "fixtures")]
    pub simulator: Option<Arc<payments::simulated::Simulated>>,
}

pub(crate) fn routes(
    db: &storage::PgPools,
    runtime: Runtime,
    session: api::http::session::Session,
    bound_control: Router,
) -> Router {
    use axum::routing::put;
    let Runtime {
        integrations,
        checks,
        refund_driver,
        inference,
        waiting,
        model_routes,
        origin,
        shutdown,
        tasks,
        rejections,
        downloads,
        inspection,
        detector_probe,
        admission_budget,
        #[cfg(feature = "fixtures")]
        simulator,
    } = runtime;
    let login_budget = composition::LoginBudget(Arc::new(tokio::sync::Semaphore::new(4)));
    let inflating = api::http::boundary::InflationLimit(Arc::new(tokio::sync::Semaphore::new(32)));
    let boundary = api::http::boundary::Boundary {
        inflating: inflating.clone(),
        provider_policy: integrations.is_some(),
        protocol: integrations
            .as_ref()
            .and_then(|config| config.protocol.clone()),
        trusted_proxy: integrations
            .as_ref()
            .and_then(|config| config.trusted_proxy),
        origin: origin.clone(),
        shutdown: shutdown.clone(),
        throttle: Arc::new({
            let waiting = waiting.clone();
            move |ip, category, limit| {
                let waiting = waiting.clone();
                Box::pin(async move {
                    waiting
                        .throttle(ip, category, limit)
                        .await
                        .map_err(Into::into)
                })
            }
        }),
        reject_identity: Arc::new({
            let waiting = waiting.clone();
            move |ip| {
                let waiting = waiting.clone();
                Box::pin(async move { waiting.reject_identity(ip).await.map_err(Into::into) })
            }
        }),
    };
    let readiness = api::http::health::Readiness::new(shutdown.clone(), {
        let health = db.health();
        let waiting = waiting.clone();
        move || {
            let health = health.clone();
            let waiting = waiting.clone();
            async move { health.ping().await.is_ok() && waiting.ping().await.is_ok() }
        }
    });
    let invocation_access = inference::InvocationAccess {
        admission: db.admission(),
        waiting: waiting.clone(),
    };
    let live_calls = inference::LiveCalls {
        engine: inference.clone(),
        gate: invocation_access.clone(),
        tasks: tasks.clone(),
        shutdown: shutdown.clone(),
    };
    let media_transport =
        integrations
            .as_ref()
            .map(|config| runtime::media::admission::Transport {
                connections: config.connections.clone(),
                sealing: config.sealing.clone(),
            });
    let media_client = av::MediaClient {
        transport: media_transport.clone(),
        proxy_routes: db.proxy_routes(),
    };
    let media_launch = av::MediaLaunch {
        outbound: media_client.clone(),
        catalog: db.catalog(),
        admission_budget: admission_budget.0.clone(),
        media_jobs: db.media_jobs(),
        screening: inspection.clone(),
    };
    let media_stream = av::MediaStream {
        launch: media_launch.clone(),
        downloads: downloads.clone(),
    };
    let outbox = control::accounts::Outbox {
        accounts: db.accounts(),
        integrations: integrations.clone(),
        challenges: integrations.as_ref().and_then(|cfg| {
            cfg.email.as_ref().map(|mail| runtime::mail::Challenges {
                accounts: db.accounts(),
                mail_templates: db.mail_templates(),
                sealing: cfg.sealing.clone(),
                sender: mail.config.sender.clone(),
                origin: origin.clone(),
            })
        }),
    };
    let payment_channel = integrations
        .as_ref()
        .map(|config| runtime::checkout::Channel {
            rails: config.rails.clone(),
            sealing: config.sealing.clone(),
        });
    let verification = control::factors::Verification {
        factors: db.factors(),
        sealing: integrations.as_ref().map(|cfg| cfg.sealing.clone()),
        waiting: waiting.clone(),
    };
    let confirmation = control::factors::Confirmation {
        identity: db.identity(),
        budget: login_budget.0.clone(),
        waiting: waiting.clone(),
    };
    let issuer = control::identity::Issuer {
        identity: db.identity(),
        members: db.members(),
        integrations: integrations.clone(),
        origin: origin.clone(),
    };
    let proxy_policy = control::proxies::ProxyPolicy {
        config: integrations.clone(),
        routes: db.proxy_routes(),
    };
    let outbound = federation::checks::Outbound {
        config: integrations.clone(),
        egress: db.account_egress(),
        routes: db.proxy_routes(),
    };
    let image_downloads = runtime::media::images::Downloads {
        slots: downloads.0.clone(),
        transport: media_transport,
    };
    let batch_submission = images::BatchSubmission {
        catalog: db.catalog(),
        transport: media_client.transport.clone(),
        jobs: db.media_jobs(),
        screening: inspection.clone(),
    };
    let generation_request = images::api::GenerationRequest {
        batch: batch_submission.clone(),
        access: invocation_access.clone(),
        downloads: image_downloads.clone(),
        shutdown: shutdown.clone(),
    };
    let discovery = inference::models::Discovery {
        access: invocation_access.clone(),
        catalog: db.catalog(),
        model_routes: model_routes.clone(),
    };
    let mut realtime_models = Vec::new();
    if let Some(config) = &integrations {
        for (name, client) in config.connections.oauth.iter() {
            realtime_models.extend(
                client
                    .models()
                    .keys()
                    .filter(|model| client.route(model, "realtime").is_some())
                    .map(|model| (name.clone(), model.clone())),
            );
        }
    }
    let notices = api::http::payment::notices({
        let rails = integrations.as_ref().map(|cfg| cfg.rails.clone());
        let payments = db.payments();
        move |method, revision, notice| {
            let rails = rails.clone();
            let payments = payments.clone();
            async move {
                runtime::checkout::orders::notice(
                    &payments,
                    rails.as_deref(),
                    &method,
                    revision,
                    notice,
                )
                .await
            }
        }
    });
    let control = Router::new()
        .merge(api::http::control::members::routes(
            db.member_admin(),
            db.member_admin(),
            db.oauth(),
            {
                let budget = login_budget.0.clone();
                move |password| runtime::credentials::password_hash(budget.clone(), password, None)
            },
        ))
        .merge(api::http::control::permissions::routes(db.delegations()))
        .merge(
            api::http::control::routes::Routing {
                admin_accounts_id_grok: get(inference::grok::policy)
                    .with_state(db.grok())
                    .merge(put(inference::grok::set_policy).with_state(db.grok())),
                admin_search_provider_group: get(inference::search::connector)
                    .with_state((integrations.clone(), db.search(), waiting.clone()))
                    .merge(post(inference::search::connector).with_state((
                        integrations.clone(),
                        db.search(),
                        waiting.clone(),
                    )))
                    .merge(delete(inference::search::connector).with_state((
                        integrations.clone(),
                        db.search(),
                        waiting.clone(),
                    ))),
                admin_accounts_id_health: post(federation::checks::check)
                    .with_state(checks.clone()),
                admin_accounts_id_monitor: get(control::monitor::monitor).with_state((
                    db.account_reports(),
                    db.resource_inventory(),
                    proxy_policy.clone(),
                )),
                admin_accounts_id_models: put(control::monitor::sync).with_state(db.governance()),
                admin_accounts_policy: put(control::monitor::policy).with_state((
                    db.governance(),
                    db.resource_inventory(),
                    db.operation_results(),
                    proxy_policy.clone(),
                )),
                admin_accounts_refresh: post(federation::checks::refresh_batch)
                    .with_state(checks.clone()),
                admin_accounts_id_refresh: post(federation::checks::refresh)
                    .with_state(checks.clone()),
                admin_accounts_id_authorization: get(federation::checks::status)
                    .with_state(db.account_reports())
                    .merge(put(federation::checks::bind_direct).with_state((
                        db.account_bindings(),
                        db.catalog(),
                        outbound.clone(),
                    )))
                    .merge(
                        delete(federation::checks::disconnect).with_state(db.account_bindings()),
                    ),
            }
            .bind(),
        )
        .merge(
            api::http::control::routes::Operations {
                images: get(images::console::list)
                    .with_state(db.media_jobs())
                    .merge(
                        post(images::console::create)
                            .with_state((batch_submission.clone(), waiting.clone())),
                    ),
                images_grant_id: post(images::console::change).with_state(db.media_jobs()),
                images_grant_id_kind: get(images::console::download)
                    .with_state((image_downloads.clone(), db.media_jobs())),
            }
            .bind(),
        )
        .merge(
            api::http::control::routes::Identity {
                admin_email_domains_domain: get(accounts::domain)
                    .with_state((integrations.clone(), db.promotions())),
                email_promotions_check: post(accounts::check_promotion)
                    .with_state((integrations.clone(), db.promotions())),
                me_email: post(accounts::bind).with_state((
                    confirmation.clone(),
                    verification.clone(),
                    outbox.clone(),
                    db.presence(),
                )),
                me: patch(accounts::update_profile).with_state(db.personal_profile()),
                me_password: post(accounts::change_password).with_state((
                    verification.clone(),
                    db.accounts(),
                    db.identity(),
                    login_budget.clone(),
                )),
                me_identities_provider: delete(accounts::unlink).with_state((
                    verification.clone(),
                    db.accounts(),
                    integrations.clone(),
                )),
                email_invitations_check: post(accounts::check_invitation)
                    .with_state((db.community(), integrations.clone())),
                email_requests: post(accounts::request_email).with_state((
                    db.promotions(),
                    outbox.clone(),
                    db.community(),
                )),
                email_confirm: post(accounts::confirm_email).with_state((
                    integrations.clone(),
                    db.accounts(),
                    login_budget.clone(),
                )),
                sessions_verify: post(accounts::verify_session).with_state((
                    verification.clone(),
                    issuer.clone(),
                    db.accounts(),
                )),
                sessions: delete(accounts::end_all).with_state(db.accounts()),
            }
            .bind(),
        )
        .merge(api::http::control::referrals::routes(
            db.affiliates(),
            db.affiliate_rules(),
            db.payouts(),
        ))
        .merge(api::http::control::refunds::routes(
            db.refunds(),
            refund_driver,
        ))
        .merge(api::http::control::stores::routes(
            db.image_stores(),
            db.image_store_admin(),
            {
                let stores = db.image_stores();
                move || {
                    let stores = stores.clone();
                    async move { stores.probe().await }
                }
            },
        ))
        .merge(api::http::control::metrics::routes(
            db.monitoring(),
            realtime_models,
            api::http::control::metrics::LiveMetrics {
                origin: integrations.as_ref().map(|cfg| cfg.origin.clone()),
                budget: admission_budget.0.clone(),
                shutdown: shutdown.clone(),
            },
            db.metrics(),
        ))
        .merge(api::http::control::signals::routes(
            db.user_signals(),
            db.monitoring(),
            db.signals(),
            db.metrics(),
        ))
        .merge(api::http::control::announcements::routes(
            db.community(),
            db.announcements(),
        ))
        .merge(federation::routes(db, issuer.clone()))
        .merge(api::http::control::dispatch::routes(
            db.routing(),
            db.routing_admin(),
            db.pricing(),
            {
                let model_routes = model_routes.clone();
                move |name: &str| {
                    model_routes
                        .providers()
                        .and_then(|providers| providers.get(name))
                        .and_then(|provider| provider.upstream())
                        .is_some()
                }
            },
            {
                let dispatch = db.dispatch();
                move || {
                    let dispatch = dispatch.clone();
                    async move { dispatch.refresh_candidates(true).await.map_err(Into::into) }
                }
            },
        ))
        .merge(api::http::control::catalog::routes(
            db.catalog(),
            db.catalog_admin(),
            model_routes.clone(),
            runtime::routing::Discovery {
                catalog: db.catalog(),
                routes: model_routes.clone(),
            },
            db.account_batches(),
            wake_account(waiting.clone()),
        ))
        .merge(api::http::control::keys::routes(db.keys()))
        .merge(api::http::control::promotions::routes(db.promotions()))
        .merge(api::http::control::vouchers::routes(
            db.community(),
            db.voucher_admin(),
            db.redemptions(),
        ))
        .merge(api::http::control::wallet::routes(db.ledger()))
        .merge(api::http::control::orders::routes(
            runtime::checkout::orders::Checkout {
                orders: db.orders(),
                payments: db.payments(),
                channel: payment_channel.clone(),
            },
            db.orders(),
        ))
        .merge(api::http::payment::wechat::routes(
            runtime::checkout::wechat::Checkout {
                orders: db.orders(),
                payments: db.payments(),
                identity: db.identity(),
                channel: payment_channel.clone(),
            },
            origin.clone(),
        ))
        .merge(api::http::control::subscriptions::routes(
            db.entitlements(),
            db.subscriptions(),
        ))
        .merge(api::http::control::sessions::routes(
            identity::Sessions {
                login: runtime::identity::password::Login {
                    identity: db.identity(),
                    factors: db.factors(),
                    members: db.members(),
                    waiting: waiting.clone(),
                    budget: login_budget.0.clone(),
                },
                outbox: outbox.clone(),
                issuer: issuer.clone(),
            },
            origin.clone(),
        ))
        .merge(api::http::control::adjustments::routes(db.adjustments()))
        .merge(api::http::control::receipts::routes(db.operation_results()))
        .merge(api::http::control::products::routes(
            integrations.as_ref().map(|config| {
                config
                    .rails
                    .iter()
                    .filter_map(::commerce::products::Product::from_rail)
                    .collect()
            }),
            db.payments(),
        ))
        .merge(api::http::control::finance::routes(
            db.reconciliation(),
            db.rebuild(),
            db.hard_limits(),
            db.entitlements(),
        ))
        .merge(api::http::control::finance::archive_route(db.rebuild()))
        .merge(api::http::control::finance::notices_route(
            db.user_signals(),
        ))
        .merge(api::http::control::usage::routes(
            db.usage(),
            db.review(),
            {
                let waiting = waiting.clone();
                move |account| {
                    let waiting = waiting.clone();
                    async move {
                        waiting.wake(account).await;
                    }
                }
            },
        ))
        .merge(api::http::federation::resets::routes(
            runtime::checks::resets::Offers {
                account_egress: db.account_egress(),
                transport: integrations
                    .as_ref()
                    .map(|cfg| runtime::checks::resets::Transport {
                        connections: cfg.connections.clone(),
                        sealing: cfg.sealing.clone(),
                    }),
                proxy_routes: db.proxy_routes(),
                resets: db.resets(),
                results: db.operation_results(),
            },
        ))
        .merge(api::http::federation::options::routes(
            integrations
                .as_deref()
                .map(crate::config::integration_options::public)
                .map(Arc::new),
            db.payments(),
            {
                let payments = db.payments();
                move || {
                    let payments = payments.clone();
                    async move { payments.billing_enabled().await.map_err(Into::into) }
                }
            },
        ))
        .merge(api::http::control::overview::routes(db.overview()))
        .merge(api::http::control::site::metadata(
            db.control(),
            integrations.as_ref().is_some_and(|cfg| {
                application::site::registration_open(
                    cfg.publication.admin_only,
                    cfg.email
                        .as_ref()
                        .is_some_and(|mail| mail.config.registration_open),
                )
            }),
        ))
        .merge(api::http::control::site::routes(
            {
                let integrations = integrations.clone();
                let members = db.members();
                let routes = model_routes.clone();
                move || {
                    let integrations = integrations.clone();
                    let members = members.clone();
                    let routes = routes.clone();
                    async move {
                        let publication = integrations.as_ref().map(|cfg| &cfg.publication);
                        let groups = publication
                            .map(application::site::Publication::public_groups)
                            .transpose()?
                            .unwrap_or_default();
                        let prices =
                            runtime::routing::public_prices(&members, &routes, &groups).await?;
                        Ok::<_, dto::ErrorCode>(api::http::control::site::content(
                            publication,
                            prices,
                        ))
                    }
                }
            },
            {
                let integrations = integrations.clone();
                move |id| {
                    integrations
                        .as_ref()
                        .and_then(|cfg| cfg.publication.published().find(|doc| doc.id == id))
                        .and_then(|doc| doc.png.clone())
                }
            },
        ))
        .merge(control::governance::routes(
            db,
            proxy_policy.clone(),
            verification.clone(),
        ))
        .merge(api::http::control::passkeys::routes(
            runtime::identity::passkeys::Driver {
                devices: db.passkeys(),
                identity: db.identity(),
                factors: db.factors(),
                members: db.members(),
                waiting: waiting.clone(),
                origin: origin.clone(),
                terms_revision: integrations.as_ref().map(|cfg| cfg.publication.revision()),
                admin_only: integrations
                    .as_ref()
                    .is_some_and(|cfg| cfg.publication.admin_only),
            },
            origin.clone(),
            verification.clone(),
        ))
        .merge(api::http::control::factors::routes(verification.clone(), {
            let confirmation = confirmation.clone();
            move |user, name, password| {
                let confirmation = confirmation.clone();
                async move { control::factors::confirm(&confirmation, user, name, password).await }
            }
        }))
        .merge(control::notifications::routes(
            db,
            outbox.clone(),
            waiting.clone(),
            integrations.clone(),
        ))
        .merge(mcp::control(
            db,
            origin.clone(),
            confirmation.clone(),
            verification.clone(),
        ))
        .merge(api::http::control::audit::routes(
            db.audit(),
            integrations
                .as_ref()
                .and_then(|config| config.compliance_notice.clone()),
        ))
        .merge(api::http::control::templates::routes(
            db.mail_templates(),
            origin.clone(),
        ))
        .merge(api::http::control::templates::probe_route({
            let integrations = integrations.clone();
            let waiting = waiting.clone();
            move |actor, deliver| {
                let integrations = integrations.clone();
                let waiting = waiting.clone();
                async move {
                    let submission = integrations
                        .as_ref()
                        .and_then(|cfg| cfg.email.as_ref())
                        .and_then(|mailer| mailer.config.smtp.as_ref());
                    runtime::mail::probe(submission, &waiting, actor, deliver).await
                }
            }
        }))
        .merge(api::http::control::proxies::routes(
            db.resource_inventory(),
            db.proxies(),
            db.proxies(),
            integrations.as_ref().map(|config| config.connections.proxies.iter()
                .map(|(name, proxy)| (name.clone(), proxy.groups.clone())).collect()),
        ))
        .merge(api::http::control::profiles::routes(db.profile_fields()))
        .merge(api::http::control::candidates::routes(db.candidates()))
        .merge(api::http::control::moderation::routes(
            inspection.detectors.clone(),
            detector_probe,
            db.operation_results(),
            db.moderation(),
        ))
        .merge(api::http::control::operations::traffic_routes(db.traffic_reports(), db.telemetry()))
        .merge(api::http::control::operations::settings_routes(db.operations(), db.operation_commands(), db.telemetry()))
        .merge(api::http::control::operations::report_routes(
            db.operations(), db.operation_commands(), db.operation_results(),
            integrations.as_ref().is_some_and(|config| config.email.is_some()),
        ))
        .merge(api::http::control::operations::probe_routes(db.operations(), db.operation_commands()))
        .merge(api::http::health::ingress_route(
            readiness.clone(),
            rejections.clone(),
        ))
        .merge(api::http::control::settings::routes(db.control()));
    #[cfg(feature = "fixtures")]
    let simulated = runtime::checkout::simulated::Checkout {
        simulator,
        payments: db.payments(),
    };
    #[cfg(feature = "fixtures")]
    let control = control.merge(api::http::fixtures::payment::order_routes({
        let simulated = simulated.clone();
        move |user, order| {
            let simulated = simulated.clone();
            async move { simulated.issue(user, order).await }
        }
    }));
    let control = control.merge(bound_control);
    let routes = Router::new()
        .merge(av::routes(
            db,
            invocation_access.clone(),
            media_stream.clone(),
            live_calls.clone(),
        ))
        .merge(images::api::routes(
            generation_request.clone(),
            inflating.clone(),
        ));
    #[cfg(feature = "fixtures")]
    let routes = routes.merge(api::http::fixtures::payment::notice_routes(
        move |payment, proof, currency| {
            let simulated = simulated.clone();
            async move { simulated.receive(payment, proof, currency).await }
        },
    ));
    let inference_routes = api::http::inference::Endpoints {
        alpha_search: post(inference::search::alpha)
            .with_state((inference.clone(), invocation_access.clone())),
        compact: post(inference::history::compact)
            .with_state((inference.clone(), invocation_access.clone())),
        models: get(inference::models::list).with_state(discovery.clone()),
        model: get(inference::models::get).with_state(discovery.clone()),
        responses: post(api::http::inference::responses::<inference::Responses>).with_state(
            inference::Responses {
                engine: inference.clone(),
                video: media_stream.clone(),
                images: generation_request.clone(),
            },
        ),
        search: post(inference::search::search)
            .with_state((inference.clone(), invocation_access.clone())),
        chat: post(inference::infer).with_state((inference.clone(), invocation_access.clone())),
        response_tokens: post(inference::models::response_tokens)
            .with_state((inference.clone(), invocation_access.clone())),
        message_tokens: post(inference::models::count)
            .with_state((inference.clone(), invocation_access.clone())),
        messages: post(inference::messages)
            .with_state((inference.clone(), invocation_access.clone())),
        embeddings: post(inference::models::embed)
            .with_state((inference.clone(), invocation_access.clone())),
        generate: get(inference::models::get)
            .with_state(discovery.clone())
            .merge(
                post(inference::models::generate)
                    .with_state((inference.clone(), invocation_access.clone())),
            ),
        usage: get(inference::usage).with_state((db.usage(), waiting.clone())),
        system_one: post(inference::system_one)
            .with_state((inference.clone(), invocation_access.clone())),
        interactions: post(inference::objects::interact)
            .with_state((inference.clone(), invocation_access.clone())),
        caches: post(inference::objects::create)
            .with_state((inference.clone(), invocation_access.clone()))
            .merge(
                get(inference::objects::list)
                    .with_state((invocation_access.clone(), db.provider_objects())),
            ),
        cache: get(inference::objects::read)
            .with_state((inference.clone(), invocation_access.clone()))
            .merge(
                patch(inference::objects::update)
                    .with_state((inference.clone(), invocation_access.clone())),
            )
            .merge(
                delete(inference::objects::read)
                    .with_state((inference.clone(), invocation_access.clone())),
            ),
    }
    .routes();
    let routes = routes
        .merge(mcp::routes(
            db,
            origin.clone(),
            integrations
                .as_ref()
                .is_some_and(|config| config.publication.admin_only),
            shutdown.clone(),
            model_routes,
            waiting.clone(),
        ))
        .merge(inference_routes)
        .merge(api::http::inference::socket::routes(
            live_calls,
            tasks,
            shutdown.clone(),
        ))
        .merge(notices);
    api::http::router(routes, control, session, boundary, readiness, rejections)
}

fn wake_account(waiting: Arc<storage::RedisWaitRoom>) -> impl application::catalog::WakeAccount {
    move |account| {
        let waiting = waiting.clone();
        async move { waiting.wake(account).await }
    }
}
