use crate::integrations::Integrations;
use api::http::federation::options::{Configured, LoginOption, Signup};
use application::registration::{email_restricts_external, provider_registration};

pub fn public(config: &Integrations) -> Configured {
    let mail = config.email.as_ref();
    let email_restricted = mail.is_some_and(|mail| {
        email_restricts_external(
            mail.config.registration_open,
            mail.config.require_invitation,
            mail.challenge_required(),
            mail.config.registration_terms.is_some(),
        )
    });
    let signup = mail
        .filter(|mail| {
            application::site::registration_open(
                config.publication.admin_only,
                mail.config.registration_open,
            )
        })
        .map(|mail| Signup {
            invitation_required: mail.config.require_invitation,
            terms: mail.config.registration_terms.clone(),
            terms_revision: mail.terms_revision(),
            turnstile_site_key: mail.config.turnstile.as_ref().map(|t| t.site_key.clone()),
            captcha: mail.captcha.as_ref().map(|c| c.widget()),
        });
    let providers = config
        .connections
        .oauth
        .iter()
        .filter(|(_, provider)| {
            !provider.direct() && (!config.publication.admin_only || provider.upstream().is_some())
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
        offers: config
            .rails
            .iter()
            .filter_map(commerce::products::Offer::from_rail)
            .collect(),
        has_rails: !config.rails.is_empty(),
    }
}
