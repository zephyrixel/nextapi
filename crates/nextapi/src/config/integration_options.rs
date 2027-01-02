use crate::integrations::Integrations;
use api::http::federation::options::{Configured, LoginOption, Signup};
use application::registration::{BrowserProvider, provider_registration};

pub fn public(config: &Integrations) -> Configured {
    let mail = config.email.as_ref();
    let email_restricted = mail.is_some_and(|m| m.policy.restricts_external());
    let signup = mail
        .filter(|mail| {
            application::site::registration_open(
                config.publication.admin_only,
                mail.policy.registration_open,
            )
        })
        .map(|mail| Signup {
            invitation_required: mail.policy.require_invitation,
            terms: mail.registration_terms.clone(),
            terms_revision: mail.policy.terms_revision.clone(),
            turnstile_site_key: mail.challenge.site_key(),
            captcha: mail.challenge.presentation(),
        });
    let providers = config
        .connections
        .oauth
        .iter()
        .filter(|(_, provider)| {
            BrowserProvider::select(provider.direct(), provider.upstream().is_some())
                .is_ok_and(|kind| kind.visible(config.publication.admin_only))
        })
        .map(|(name, provider)| LoginOption {
            setup_only: provider.setup_only(),
            name: name.clone(),
            platform: provider.upstream().map(str::to_owned),
            registration: provider_registration(
                provider.registration(),
                provider.social(),
                email_restricted,
            ),
        })
        .collect();
    Configured {
        signup,
        email_recovery: mail.is_some(),
        providers,
        products: commerce::products::Catalog::from_rails(&config.rails).into(),
    }
}
