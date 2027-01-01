use access::{Actor, session::SessionRequest};
use application::{
    login::Outcome,
    passkeys::{Ceremony, Credential, Device, Flow, Passkeys, device_name},
    site::check_terms,
    write::Failure,
};
use rand::{Rng, rngs::OsRng};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use storage::{PgFactors, PgIdentity, PgMembers, PgPasskeys, RedisWaitRoom};
use webauthn_rs::prelude::*;

#[derive(Clone)]
pub struct Driver {
    pub devices: PgPasskeys,
    pub identity: PgIdentity,
    pub factors: PgFactors,
    pub members: PgMembers,
    pub waiting: Arc<RedisWaitRoom>,
    pub origin: String,
    pub terms_revision: Option<Option<String>>,
    pub admin_only: bool,
}

impl Driver {
    fn site(&self) -> Result<(Webauthn, String), Failure> {
        let origin = reqwest::Url::parse(&self.origin).map_err(|_| Failure::Unavailable)?;
        let rp = origin.domain().ok_or(Failure::Denied)?;
        if origin.scheme() != "https" && rp != "localhost" {
            return Err(Failure::Denied);
        }
        let auth = WebauthnBuilder::new(rp, &origin)
            .and_then(|builder| builder.build())
            .map_err(|_| Failure::Denied)?;
        Ok((auth, rp.into()))
    }

    fn terms(&self, expected: Option<&str>) -> Result<(), Failure> {
        if let Some(revision) = &self.terms_revision {
            check_terms(revision.as_deref(), expected)?;
        }
        Ok(())
    }

    async fn credentials(
        &self,
        user: i64,
        rp: &str,
    ) -> Result<Vec<(Credential, Passkey)>, Failure> {
        self.devices
            .devices(user)
            .await?
            .into_iter()
            .filter(|device| device.device.rp == rp)
            .map(|device| {
                let key = serde_json::from_value(device.data.clone())
                    .map_err(|_| Failure::Unavailable)?;
                Ok((device, key))
            })
            .collect()
    }

    async fn start(
        &self,
        session: Option<&[u8]>,
        ceremony: Ceremony,
        options: impl serde::Serialize + Send,
    ) -> Result<Flow, Failure> {
        let id = hex::encode(OsRng.r#gen::<[u8; 32]>());
        let options = serde_json::to_value(options).map_err(|_| Failure::Unavailable)?;
        self.devices
            .start_ceremony(&Sha256::digest(&id), &self.origin, session, ceremony)
            .await?;
        Ok(Flow { id, options })
    }
}

impl Passkeys for Driver {
    type Registration = RegisterPublicKeyCredential;
    type Assertion = PublicKeyCredential;

    async fn devices(&self, user: i64) -> Result<(String, Vec<Device>), Failure> {
        let (_, rp) = self.site()?;
        let devices = self
            .devices
            .devices(user)
            .await?
            .into_iter()
            .map(|credential| credential.device)
            .collect();
        Ok((rp, devices))
    }

    async fn register(&self, actor: &Actor, session: Vec<u8>) -> Result<Flow, Failure> {
        let (auth, rp) = self.site()?;
        let handle = self
            .devices
            .passkey_handle(actor.id, &rand::random::<[u8; 16]>())
            .await?;
        let exclude = self
            .credentials(actor.id, &rp)
            .await?
            .into_iter()
            .map(|(_, key)| key.cred_id().clone())
            .collect();
        let (options, state) = auth
            .start_passkey_registration(
                Uuid::from_slice(&handle).map_err(|_| Failure::Unavailable)?,
                &actor.name,
                &actor.name,
                Some(exclude),
            )
            .map_err(|_| Failure::Unavailable)?;
        self.start(
            Some(&session),
            Ceremony {
                user_id: actor.id,
                generation: actor.password_generation,
                revision: actor.revision,
                state: json!(state),
            },
            options,
        )
        .await
    }

    async fn enroll(
        &self,
        actor: &Actor,
        session: Vec<u8>,
        flow: Vec<u8>,
        name: String,
        credential: RegisterPublicKeyCredential,
    ) -> Result<(), Failure> {
        let ceremony = self
            .devices
            .take_ceremony(&flow, &self.origin, Some(&session))
            .await?;
        if ceremony.user_id != actor.id {
            return Err(Failure::Forbidden);
        }
        let (auth, rp) = self.site()?;
        let state = serde_json::from_value(ceremony.state).map_err(|_| Failure::Unavailable)?;
        let key = auth
            .finish_passkey_registration(&credential, &state)
            .map_err(|_| Failure::Forbidden)?;
        let name = device_name(name)?;
        self.devices
            .register_device(
                actor.id,
                &session,
                &rp,
                &name,
                key.cred_id().as_ref(),
                json!(key),
            )
            .await?;
        Ok(())
    }

    async fn login(&self, name: String, terms: Option<String>) -> Result<Flow, Failure> {
        self.terms(terms.as_deref())?;
        let user = self.identity.login(&name).await?;
        self.waiting
            .throttle_subject("passkey", user.id, 20)
            .await?;
        let (auth, rp) = self.site()?;
        let keys: Vec<_> = self
            .credentials(user.id, &rp)
            .await?
            .into_iter()
            .map(|(_, key)| key)
            .collect();
        if keys.is_empty() {
            return Err(Failure::Authentication);
        }
        let (options, state) = auth
            .start_passkey_authentication(&keys)
            .map_err(|_| Failure::Authentication)?;
        self.start(
            None,
            Ceremony {
                user_id: user.id,
                generation: user.password_generation,
                revision: user.revision,
                state: json!([state, terms]),
            },
            options,
        )
        .await
    }

    async fn authenticate(
        &self,
        flow: Vec<u8>,
        credential: PublicKeyCredential,
    ) -> Result<Outcome, Failure> {
        let ceremony = self
            .devices
            .take_ceremony(&flow, &self.origin, None)
            .await?;
        let (auth, rp) = self.site()?;
        let (state, terms): (PasskeyAuthentication, Option<String>) =
            serde_json::from_value(ceremony.state).map_err(|_| Failure::Unavailable)?;
        self.terms(terms.as_deref())?;
        let result = auth
            .finish_passkey_authentication(&credential, &state)
            .map_err(|_| Failure::Authentication)?;
        let (device, mut key) = self
            .credentials(ceremony.user_id, &rp)
            .await?
            .into_iter()
            .find(|(_, key)| key.cred_id() == result.cred_id())
            .ok_or(Failure::Authentication)?;
        if !result.user_verified() || key.update_credential(&result).is_none() {
            return Err(Failure::Authentication);
        }
        self.devices
            .used_device(
                ceremony.user_id,
                &device,
                credential.get_user_unique_id(),
                result.counter(),
                json!(key),
            )
            .await?;
        if let Some(terms) = terms {
            self.members.login_consent(ceremony.user_id, &terms).await?;
        }
        if let Some(flow_id) =
            super::password::start_factor(&self.factors, ceremony.user_id, ceremony.generation)
                .await?
        {
            return Ok(Outcome::Factor { flow_id });
        }
        let (actor, value) = super::password::issue(
            &self.identity,
            &self.members,
            self.admin_only,
            SessionRequest {
                user: ceremony.user_id,
                revision: ceremony.revision,
                generation: Some(ceremony.generation),
                replace: None,
            },
        )
        .await?;
        Ok(Outcome::Authenticated {
            actor: Box::new(actor),
            value,
        })
    }

    async fn edit(&self, user: i64, id: i64, name: Option<String>) -> Result<(), Failure> {
        Ok(self.devices.edit_device(user, id, name).await?)
    }
}
