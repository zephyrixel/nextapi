//! Durable image jobs are produced independently of either HTTP client.
use crate::Services;
use gateway::chat::Proof;
use storage::pg::media::Pending;
use tokio::time::{Duration, sleep};

async fn produce(app: &Services, mut job: Pending) -> Result<Option<Vec<u8>>, Proof> {
    use providers::images::ImageFailure;
    let config = app.integrations().ok_or(Proof::NotSent)?;
    let provider = config.oauth.get(&job.provider).ok_or(Proof::NotSent)?;
    let (_, model) = provider
        .route(&job.alias, &job.protocol)
        .filter(|(_, m)| m.upstream == job.upstream)
        .ok_or(Proof::NotSent)?;
    let context = format!("image/{}/{}", job.batch_id, job.provider);
    let (root, sealed, policy, headers) = app
        .store
        .image_material(&job)
        .await
        .map_err(|_| Proof::NotSent)?;
    let prompt = config
        .open(context.as_bytes(), &mut job.sealed)
        .map_err(|_| Proof::NotSent)?;
    let (prompt, source) = match prompt.iter().position(|&b| b == 0) {
        Some(end) => (&prompt[..end], Some(prompt[end + 1..].to_vec())),
        None => (prompt, None),
    };
    let prompt = std::str::from_utf8(prompt).map_err(|_| Proof::NotSent)?;
    let (client, _) = config
        .routed(&app.store, provider, &policy)
        .await
        .map_err(|_| Proof::NotSent)?;
    let tokens = config
        .tokens(root, &client, sealed)
        .map_err(|_| Proof::NotSent)?;
    let client = client
        .with_overrides(&headers, job.account, job.id)
        .map_err(|_| Proof::NotSent)?;
    if job.protocol != "images" {
        let client = providers::media::Client::new(client, tokens);
        let batch = client
            .batch(&job.protocol, job.id)
            .map_err(|_| Proof::NotSent)?;
        let input = batch
            .upload(prompt, source)
            .await
            .map_err(|_| Proof::NotSent)?;
        if app.store.index_batch_input(job.id, &input).await.is_err() {
            let _ = batch.delete(&input).await;
            return Err(Proof::NotSent);
        }
        let remote = batch
            .submit(&job.upstream, &input)
            .await
            .map_err(|e| match e {
                providers::media::Failure::NotSent => Proof::NotSent,
                providers::media::Failure::Rejected => Proof::Rejected,
                providers::media::Failure::Unknown => Proof::Unknown,
            })?;
        app.store
            .submitted_batch(job.id, &remote)
            .await
            .map_err(|_| Proof::Unknown)?;
        return Ok(None);
    }
    let bytes = client
        .generate_png(&tokens, &model.upstream, prompt, source)
        .await
        .map_err(|err| match err {
            ImageFailure::NotSent => Proof::NotSent,
            ImageFailure::Rejected => Proof::Rejected,
            ImageFailure::Uncertain => Proof::Unknown,
        })?;
    let grok = client.upstream() == Some("grok");
    tokio::task::spawn_blocking(move || providers::images::clean_output(bytes, grok))
        .await
        .map_err(|_| Proof::Unknown)?
        .map(Some)
        .ok_or(Proof::Unknown)
}

pub async fn worker(app: Services) {
    while !app.shutdown.is_cancelled() {
        match app.store.claim_image().await {
            Ok(Some(job)) => {
                let id = job.id;
                let Some(outcome) = produce(&app, job).await.transpose() else {
                    continue;
                };
                if app.store.publish_image(id, outcome).await.is_err() {
                    eprintln!("image awaiting recovery")
                }
            }
            _ => {
                tokio::select! {_=app.shutdown.cancelled()=>break,_=sleep(Duration::from_millis(500))=>{}}
            }
        }
    }
}

async fn poll(app: &Services, remote: storage::pg::batch::Remote) -> Result<(), ()> {
    let config = app.integrations().ok_or(())?;
    let access = remote.access;
    let provider = config.oauth.get(&access.provider).ok_or(())?;
    provider.route(&remote.model, &remote.protocol).ok_or(())?;
    let tokens = config
        .tokens(access.owner_id, provider, access.sealed)
        .map_err(|_| ())?;
    let (origin, _) = config
        .routed(&app.store, provider, &access.egress)
        .await
        .map_err(|_| ())?;
    let client = providers::media::Client::new(origin, tokens);
    let batch = client.batch(&remote.protocol, remote.id).map_err(|_| ())?;
    if remote.cleanup {
        batch.delete(&remote.input_name).await.map_err(|_| ())?;
        if let Some(output) = remote.output_name {
            batch.delete(&output).await.map_err(|_| ())?
        }
        return app.store.cleaned_batch(remote.id).await.map_err(|_| ());
    }
    use providers::batch::State;
    let result = match batch
        .status(remote.remote_name.as_deref().ok_or(())?)
        .await
        .map_err(|_| ())?
    {
        State::Pending => return Ok(()),
        State::Failed => Err(Proof::Rejected),
        State::Done(output) => {
            app.store
                .batch_output(remote.id, &output)
                .await
                .map_err(|_| ())?;
            let data = batch.result(&output).await.map_err(|_| ())?;
            tokio::task::spawn_blocking(move || providers::images::clean_png(data))
                .await
                .map_err(|_| ())?
                .ok_or(Proof::Unknown)
        }
    };
    app.store
        .publish_image(remote.id, result)
        .await
        .map_err(|_| ())
}

pub async fn batch_worker(app: Services) {
    while !app.shutdown.is_cancelled() {
        if let Ok(Some(remote)) = app.store.remote_batch().await {
            if poll(&app, remote).await.is_err() {
                eprintln!("batch file awaiting reconciliation")
            }
        } else {
            tokio::select! {_=app.shutdown.cancelled()=>break,_=sleep(Duration::from_secs(5))=>{}}
        }
    }
}
