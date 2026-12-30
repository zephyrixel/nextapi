//! Durable image jobs are produced independently of either HTTP client.
use crate::Services;
use gateway::chat::Proof;
use storage::pg::media::Pending;
use tokio::time::{Duration, sleep};

async fn produce(app: &Services, mut job: Pending) -> Result<Vec<u8>, Proof> {
    use providers::images::ImageFailure;
    let config = app.integrations().ok_or(Proof::NotSent)?;
    let provider = config.oauth.get(&job.provider).ok_or(Proof::NotSent)?;
    let (_, model) = provider
        .route(&job.alias, "images")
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
        .ok_or(Proof::Unknown)
}

pub async fn worker(app: Services) {
    while !app.shutdown.is_cancelled() {
        match app.store.claim_image().await {
            Ok(Some(job)) => {
                let id = job.id;
                let outcome = produce(&app, job).await;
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
