use api::http::{bind, boundary::InflationLimit, inference, media};
use axum::Router;
use runtime::{
    invoke,
    media::{admission::MediaLaunch, artifacts, audio, images, realtime, voices},
    routing::Discovery,
};
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom};
use tokio_util::sync::CancellationToken;

pub(super) fn bind_calls(
    db: &PgPools,
    waiting: Arc<RedisWaitRoom>,
    engine: invoke::Driver,
    discovery: Discovery,
    launch: MediaLaunch,
    inflating: InflationLimit,
    shutdown: CancellationToken,
) -> (Router, Router) {
    let tasks = launch.tasks.clone();
    let gate = bind(
        invoke::Access {
            admission: db.admission(),
            waiting: waiting.clone(),
        },
        invoke::Access::authorize,
    );
    let counter = engine.clone();
    let calls = inference::Calls::new(
        gate.clone(),
        move |request, intent, audio| {
            let engine = engine.clone();
            async move { engine.start(request, intent, audio).await }
        },
        move |cmd, input, intent, local| {
            let counter = counter.clone();
            async move { counter.count(cmd, input, intent, local).await }
        },
    );
    let usage = invoke::Usage {
        usage: db.usage(),
        waiting: waiting.clone(),
    };
    let slots = launch.downloads.clone();
    let transport = launch.outbound.transport.clone();
    let downloads = images::Downloads {
        jobs: db.media_jobs(),
        slots: slots.clone(),
        sealing: transport.as_ref().map(|client| client.sealing.clone()),
    };
    let generation = images::Submission {
        catalog: db.catalog(),
        transport: transport.clone(),
        jobs: db.media_jobs(),
        screening: launch.screening.clone(),
        downloads: downloads.clone(),
        shutdown: shutdown.clone(),
    };
    let jobs = db.media_jobs();
    let console = media::images::console::routes(
        db.media_jobs(),
        generation.clone(),
        downloads.clone(),
        slots.clone(),
        move |user, grant, ip| images::authorize(jobs.clone(), waiting.clone(), user, grant, ip),
    );
    let realtime = realtime::Realtime {
        launch: launch.clone(),
        shutdown: shutdown.clone(),
    };
    let api = inference::routes(
        calls.clone(),
        bind(discovery, Discovery::discover),
        bind(usage, invoke::Usage::usage),
        bind(
            db.provider_objects(),
            storage::PgProviderObjects::list_caches,
        ),
        generation.clone(),
        launch.clone(),
    )
    .merge(inference::socket::routes(
        calls.clone(),
        tasks.clone(),
        shutdown.clone(),
    ))
    .merge(media::images::routes(
        gate.clone(),
        generation,
        db.media_jobs(),
        downloads,
        slots.clone(),
        inflating,
    ))
    .merge(media::video::routes(
        gate.clone(),
        artifacts::Files {
            jobs: db.media_jobs(),
            transport,
        },
        launch.clone(),
        slots.clone(),
    ))
    .merge(media::voices::routes(
        gate,
        voices::VoiceService {
            outbound: launch.outbound.clone(),
            tasks: tasks.clone(),
            voices: db.voices(),
        },
        slots.clone(),
    ))
    .merge(media::audio::routes(
        calls.clone(),
        audio::Audio {
            launch,
            voices: db.voices(),
        },
        slots,
    ))
    .merge(media::realtime::routes(
        calls,
        tasks,
        shutdown,
        move |i, meta, model, seconds, input| {
            realtime.clone().connect(i, meta, model, seconds, input)
        },
    ));
    (api, console)
}
