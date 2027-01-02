use application::write::Failure;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rand::rngs::OsRng;

pub fn hash(input: &str) -> Option<String> {
    Argon2::default()
        .hash_password(input.as_bytes(), &SaltString::generate(&mut OsRng))
        .ok()
        .map(|v| v.to_string())
}

fn verify(input: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(input.as_bytes(), &hash)
            .is_ok()
    })
}

pub(crate) async fn verify_with_permit(
    permit: tokio::sync::OwnedSemaphorePermit,
    password: String,
    verifier: String,
) -> Result<(), Failure> {
    let verified = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        verify(&password, &verifier)
    })
    .await
    .map_err(|_| Failure::Unavailable)?;
    if verified {
        Ok(())
    } else {
        Err(Failure::Authentication)
    }
}

pub(crate) async fn password_hash(
    budget: std::sync::Arc<tokio::sync::Semaphore>,
    password: String,
    previous: Option<(String, String)>,
) -> Result<String, Failure> {
    if !access::session::valid_new_password(&password) {
        return Err(Failure::Invalid);
    }
    let permit = budget.try_acquire_owned().map_err(|_| Failure::Rate)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if let Some((current, stored)) = previous
            && (!access::session::valid_presented_password(&current) || !verify(&current, &stored))
        {
            return Err(Failure::Authentication);
        }
        hash(&password).ok_or(Failure::Unavailable)
    })
    .await
    .map_err(|_| Failure::Unavailable)?
}

use crate::{
    sealing::{self, Sealer},
    upstream::{Bridge, Connections},
};
use providers::{
    adaptation::AttemptFacts,
    oauth::{self, Provider},
};
use ring::hmac;
use std::sync::Arc;

pub struct InferenceCredentials {
    connections: Arc<Connections>,
    pub(crate) sealing: Arc<Sealer>,
    openai_bridge: Option<Bridge>,
    namespaces: hmac::Key,
}

impl InferenceCredentials {
    pub fn new(
        key: &[u8],
        connections: Arc<Connections>,
        sealing: Arc<Sealer>,
        openai_bridge: Option<Bridge>,
    ) -> Self {
        let derived = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, key),
            b"nextapi/client-adaptation",
        );
        Self {
            connections,
            sealing,
            openai_bridge,
            namespaces: hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref()),
        }
    }

    pub async fn credentials(
        &self,
        access: &storage::PgInferenceAccess,
        routes: &storage::ProxyRoutes,
        plan: &gateway::chat::Plan,
        account: core_types::AccountId,
        provider: &str,
    ) -> Result<(Provider, oauth::Tokens, AttemptFacts), oauth::Error> {
        let client = self
            .connections
            .oauth
            .get(provider)
            .ok_or(oauth::Error::Unavailable)?;
        let generation = plan.authorization(account).ok_or(oauth::Error::Denied)?;
        let (root, sealed, mut egress, headers) = access
            .inference_material(account, plan, generation, provider)
            .await
            .map_err(|_| oauth::Error::Unavailable)?;
        if let Some(bridge) = &self.openai_bridge
            && let Some(transport) = pool::resources::bridge_transport(
                egress.proxy.as_deref(),
                client.upstream(),
                client.direct(),
                root,
                &bridge.transport,
                bridge.percent,
            )
        {
            egress.proxy = Some(transport.to_owned());
        }
        let tokens = self.sealing.tokens(root, client, sealed)?;
        if tokens.expires_at.is_none_or(|at| at <= chrono::Utc::now()) {
            return Err(oauth::Error::Denied);
        }
        // Fixed-width components prevent ambiguous concatenations. The physical
        // authorization owner and the selected local account are both bound.
        let i = plan.invocation();
        let route = plan.route();
        let mut scope = hmac::Context::with_key(&self.namespaces);
        for component in [
            i.user.get(),
            i.grant.get(),
            i.revision,
            i.group.get(),
            route.route_id.get(),
            route.revision,
            account.get(),
            root,
            generation,
        ] {
            scope.update(&component.to_be_bytes());
        }
        scope.update(provider.as_bytes());
        let scope = scope
            .sign()
            .as_ref()
            .try_into()
            .map_err(|_| oauth::Error::Invalid)?;
        Ok((
            self.connections
                .routed(routes, client, &egress)
                .await?
                .0
                .with_overrides(&headers, account.get(), plan.invocation().id.get())?,
            tokens,
            AttemptFacts { call: i.id, scope },
        ))
    }
}

impl Sealer {
    pub fn tokens(
        &self,
        account: i64,
        provider: &Provider,
        mut sealed: Vec<u8>,
    ) -> Result<oauth::Tokens, oauth::Error> {
        let context = format!("{account}/{}", provider.namespace());
        serde_json::from_slice(self.open(context.as_bytes(), &mut sealed)?)
            .map_err(|_| oauth::Error::Invalid)
    }
}

impl From<sealing::Error> for oauth::Error {
    fn from(error: sealing::Error) -> Self {
        match error {
            sealing::Error::Invalid => Self::Invalid,
            sealing::Error::Unavailable => Self::Unavailable,
        }
    }
}
