//! Share the login budget, session issuer and configured mail policy across entry points.
use crate::integrations::Integrations;
use api::http::{bind, control, federation, mcp};
use application::registration::ExternalPolicy;
use axum::Router;
use runtime::{
    checks::Authorization,
    identity::{self, accounts, factors, registration, sessions},
    mail,
};
use std::sync::Arc;
use storage::{PgPools, RedisWaitRoom};
use tokio::sync::Semaphore;

pub(super) fn bind_identity(
    db: &PgPools,
    config: Option<&Integrations>,
    origin: &str,
    waiting: Arc<RedisWaitRoom>,
    verification: factors::Verification,
    authorization: Authorization,
) -> Router {
    let budget = Arc::new(Semaphore::new(4));
    let admin_only = config.is_some_and(|cfg| cfg.publication.admin_only);
    let terms = config
        .map(|cfg| application::login::Terms::Published(cfg.publication.revision()))
        .unwrap_or_default();
    let sealing = config.map(|cfg| cfg.sealing.clone());
    let email = config.and_then(|cfg| {
        cfg.email.as_ref().map(|mail| registration::Email {
            policy: mail.policy.clone(),
            challenges: mail::Challenges {
                accounts: db.accounts(),
                mail_templates: db.mail_templates(),
                sealing: cfg.sealing.clone(),
                sender: mail.delivery.sender.clone(),
                origin: origin.into(),
            },
        })
    });
    let federation = config.map(|cfg| {
        Arc::new(identity::Federation {
            connections: cfg.connections.clone(),
            sealing: cfg.sealing.clone(),
            policy: ExternalPolicy {
                admin_only,
                terms_revision: cfg.publication.revision(),
                external_group: cfg.external_groups.registration,
                first_binding_group: cfg.external_groups.first_binding,
                email_registration_restricted: email
                    .as_ref()
                    .is_some_and(|mail| mail.policy.restricts_external()),
            },
            origin: origin.into(),
        })
    });
    let issuers = federation.as_ref().map(|f| f.issuers());
    let issuer = sessions::Issuer {
        identity: db.identity(),
        members: db.members(),
        factors: db.factors(),
        admin_only,
    };
    let confirmation = factors::Confirmation {
        identity: db.identity(),
        budget: budget.clone(),
        waiting: waiting.clone(),
    };
    let login = sessions::Login {
        issuer: issuer.clone(),
        waiting: waiting.clone(),
        budget: budget.clone(),
        terms: terms.clone(),
        email: email.clone(),
    };
    let security = accounts::Security {
        verification: verification.clone(),
        issuer: issuer.clone(),
        accounts: db.accounts(),
        budget: budget.clone(),
    };
    let binding = accounts::BindingDriver {
        email: email.clone(),
        presence: db.presence(),
        confirmation: confirmation.clone(),
        verification: verification.clone(),
    };
    let registration = registration::RegistrationDriver {
        email: email.clone(),
        challenge: config
            .and_then(|cfg| cfg.email.as_ref())
            .map(|mail| mail.challenge.clone()),
        admin_only,
        promotions: db.promotions(),
        community: db.community(),
        budget: budget.clone(),
    };
    let passkeys = identity::passkeys::Driver {
        devices: db.passkeys(),
        issuer: issuer.clone(),
        waiting: waiting.clone(),
        origin: origin.into(),
        terms,
    };
    let start = identity::Start {
        identity: db.identity(),
        catalog: db.catalog(),
        oauth: db.oauth(),
        federation: federation.clone(),
    };
    let finish = identity::Callback {
        issuer,
        oauth: db.oauth(),
        federation,
        authorization,
    };
    let mailboxes = mail::mailboxes::Mailboxes {
        email,
        presence: db.presence(),
        waiting,
    };
    control::sessions::routes(login, origin.into())
        .merge(control::registration::routes(registration))
        .merge(control::accounts::routes(
            security,
            bind(db.personal_profile(), storage::PgPersonalProfile::rename),
            bind(binding, accounts::BindingDriver::bind),
            origin.into(),
            issuers.clone().unwrap_or_default(),
        ))
        .merge(control::factors::routes(
            verification.clone(),
            bind(
                confirmation.clone(),
                |confirm, (user, name, password): (i64, String, String)| async move {
                    confirm.verify(user, &name, password).await
                },
            ),
        ))
        .merge(control::passkeys::routes(
            passkeys,
            origin.into(),
            verification.clone(),
        ))
        .merge(federation::routes(
            origin.into(),
            bind(db.oauth(), storage::PgOAuth::identity_issuers),
            issuers,
            bind(start, identity::Start::run),
            bind(finish, identity::Callback::run),
        ))
        .merge(control::notifications::routes(
            db.presence(),
            bind(mailboxes, mail::mailboxes::Mailboxes::verify),
            bind((sealing, db.presence()), mail::mailboxes::unsubscribe),
        ))
        .merge(mcp::oauth::control_routes(
            origin.into(),
            db.mcp(),
            bind((confirmation, verification), factors::reauthenticate),
        ))
        .merge(control::members::routes(
            bind((db.member_admin(), budget), registration::create_member),
            db.member_admin(),
            bind(db.oauth(), storage::PgOAuth::identity_issuers),
        ))
        .merge(control::permissions::routes(bind(
            db.delegations(),
            storage::PgDelegations::delegate,
        )))
        .merge(control::keys::routes(db.keys()))
}
