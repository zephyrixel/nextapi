//! Control route groups assembled from their already-bound HTTP methods.
use axum::{Router, routing::MethodRouter};

macro_rules! route_groups {
    ($($group:ident { $($method:ident => $path:literal,)* })*) => {
        $(
            pub struct $group {
                $(pub $method: MethodRouter,)*
            }

            impl $group {
                pub fn bind(self) -> Router {
                    Router::new()$(.route($path, self.$method))*
                }
            }
        )*
    };
}

route_groups! {
    Identity {
        admin_email_domains_domain => "/admin/email-domains/{domain}",
        email_promotions_check => "/email/promotions/check",
        me_email => "/me/email",
        me => "/me",
        me_password => "/me/password",
        me_identities_provider => "/me/identities/{provider}",
        email_invitations_check => "/email/invitations/check",
        email_requests => "/email/requests",
        email_confirm => "/email/confirm",
        sessions_verify => "/sessions/verify",
        sessions => "/sessions",
    }
    Operations {
        images => "/images",
        images_grant_id => "/images/{grant}/{id}",
        images_grant_id_kind => "/images/{grant}/{id}/{kind}",
    }
    Routing {
        admin_accounts_id_grok => "/admin/accounts/{id}/grok",
        admin_search_provider_group => "/admin/search/{provider}/{group}",
        admin_accounts_id_health => "/admin/accounts/{id}/health",
        admin_accounts_id_monitor => "/admin/accounts/{id}/monitor",
        admin_accounts_id_models => "/admin/accounts/{id}/models",
        admin_accounts_policy => "/admin/accounts/policy",
        admin_accounts_refresh => "/admin/accounts/refresh",
        admin_accounts_id_refresh => "/admin/accounts/{id}/refresh",
        admin_accounts_id_authorization => "/admin/accounts/{id}/authorization",
    }
    Governance {
        admin_resources_authorizations => "/admin/resources/authorizations",
        admin_resources => "/admin/resources",
        admin_resources_preview => "/admin/resources/preview",
        admin_accounts_id_shadow => "/admin/accounts/{id}/shadow",
        admin_accounts_id_policy => "/admin/accounts/{id}/policy",
        admin_accounts_id_costs => "/admin/accounts/{id}/costs",
        admin_groups_id_costs => "/admin/groups/{id}/costs",
        admin_groups_id_copy => "/admin/groups/{id}/copy",
        admin_routing_defaults => "/admin/routing/defaults",
    }
    Notifications {
        me_organizations => "/me/organizations",
        me_notifications => "/me/notifications",
        me_notifications_id => "/me/notifications/{id}",
        notifications_unsubscribe => "/notifications/unsubscribe",
    }
}
