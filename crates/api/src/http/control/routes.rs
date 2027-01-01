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
    Billing {
        admin_groups_id_tariff => "/admin/groups/{id}/tariff",
        admin_accounts_id_limits => "/admin/accounts/{id}/limits",
        admin_limits => "/admin/limits",
        admin_accounts_id_limits_limit_reset => "/admin/accounts/{id}/limits/{limit}/reset",
        admin_prices => "/admin/prices",
        admin_prices_preview => "/admin/prices/preview",
        admin_wallets_id_rebuild => "/admin/wallets/{id}/rebuild",
        wallet => "/wallet",
        usage => "/usage",
        calls_id => "/calls/{id}",
        admin_reconciliation => "/admin/reconciliation",
        admin_reconciliation_windows => "/admin/reconciliation/windows",
        admin_windows_id_rebuild => "/admin/windows/{id}/rebuild",
        admin_adjustments => "/admin/adjustments",
        admin_calls_id => "/admin/calls/{id}",
        admin_reviews => "/admin/reviews",
        admin_reviews_id_resolve => "/admin/reviews/{id}/resolve",
    }
    Commerce {
        me_referrals => "/me/referrals",
        admin_affiliates => "/admin/affiliates",
        admin_affiliates_payout => "/admin/affiliates/payout",
        admin_promotions => "/admin/promotions",
        admin_promotions_id => "/admin/promotions/{id}",
        admin_promotions_id_uses => "/admin/promotions/{id}/uses",
        admin_vouchers => "/admin/vouchers",
        me_redemptions => "/me/redemptions",
        admin_vouchers_batch => "/admin/vouchers/batch",
        admin_vouchers_stats => "/admin/vouchers/stats",
        admin_vouchers_export => "/admin/vouchers/export",
        admin_vouchers_id => "/admin/vouchers/{id}",
        vouchers_redeem => "/vouchers/redeem",
        admin_products => "/admin/products",
        admin_orders => "/admin/orders",
        admin_orders_id_fulfill => "/admin/orders/{id}/fulfill",
        orders_id_refund_requests => "/orders/{id}/refund-requests",
        admin_orders_id_refunds => "/admin/orders/{id}/refunds",
        admin_refunds => "/admin/refunds",
        orders => "/orders",
        orders_id_wechat => "/orders/{id}/wechat",
        wechat_payment_callback => "/wechat/payment/callback",
        orders_id => "/orders/{id}",
        orders_id_cancel => "/orders/{id}/cancel",
        orders_id_confirm => "/orders/{id}/confirm",
        admin_subscriptions => "/admin/subscriptions",
        subscriptions => "/subscriptions",
        admin_subscriptions_id => "/admin/subscriptions/{id}",
    }
    Identity {
        admin_email_domains_domain => "/admin/email-domains/{domain}",
        email_promotions_check => "/email/promotions/check",
        me_authenticator => "/me/authenticator",
        me_email => "/me/email",
        admin_users_id_identities => "/admin/users/{id}/identities",
        oauth_provider_start => "/oauth/{provider}/start",
        oauth_provider_callback => "/oauth/{provider}/callback",
        public_site => "/public/site",
        me => "/me",
        me_password => "/me/password",
        me_identities_provider => "/me/identities/{provider}",
        email_invitations_check => "/email/invitations/check",
        email_requests => "/email/requests",
        email_confirm => "/email/confirm",
        sessions_verify => "/sessions/verify",
        me_identities => "/me/identities",
        sessions => "/sessions",
        sessions_refresh => "/sessions/refresh",
        sessions_current => "/sessions/current",
        keys => "/keys",
        keys_id => "/keys/{id}",
    }
    Operations {
        announcements => "/announcements",
        announcements_id_read => "/announcements/{id}/read",
        admin_announcements => "/admin/announcements",
        admin_announcements_id => "/admin/announcements/{id}",
        me_errors_id => "/me/errors/{id}",
        admin_metrics => "/admin/metrics",
        admin_metrics_live => "/admin/metrics/live",
        admin_error_visibility => "/admin/error-visibility",
        admin_system_events => "/admin/system-events",
        me_errors => "/me/errors",
        admin_mail_probe => "/admin/mail/probe",
        public_integrations => "/public/integrations",
        auth_callback_provider => "/auth/callback/{provider}",
        admin_audit => "/admin/audit",
        admin_audit_retention => "/admin/audit/retention",
        admin_audit_id => "/admin/audit/{id}",
        admin_compliance => "/admin/compliance",
        images => "/images",
        images_grant_id => "/images/{grant}/{id}",
        images_grant_id_kind => "/images/{grant}/{id}/{kind}",
        admin_image_stores => "/admin/image-stores",
        admin_image_stores_check => "/admin/image-stores/check",
        admin_templates_event_locale => "/admin/templates/{event}/{locale}",
        admin_templates => "/admin/templates",
        admin_templates_preview => "/admin/templates/preview",
        admin_templates_event_locale_restore => "/admin/templates/{event}/{locale}/restore",
        inbox => "/inbox",
        availability => "/availability",
        admin_traffic => "/admin/traffic",
        admin_alerts => "/admin/alerts",
        admin_alerts_id => "/admin/alerts/{id}",
        admin_routes_preview => "/admin/routes/preview",
        admin_operations_archive => "/admin/operations/archive",
        operations_id => "/operations/{id}",
        notices => "/notices",
    }
    Routing {
        admin_proxies => "/admin/proxies",
        admin_proxies_id => "/admin/proxies/{id}",
        admin_accounts_id_clear_limit => "/admin/accounts/{id}/clear-limit",
        admin_accounts_id_grok => "/admin/accounts/{id}/grok",
        admin_search_provider_group => "/admin/search/{provider}/{group}",
        admin_accounts_id_health => "/admin/accounts/{id}/health",
        admin_accounts_id_monitor => "/admin/accounts/{id}/monitor",
        admin_accounts_id_models => "/admin/accounts/{id}/models",
        admin_accounts_policy => "/admin/accounts/policy",
        admin_groups_id_dispatch => "/admin/groups/{id}/dispatch",
        admin_groups_id_factors => "/admin/groups/{id}/factors",
        admin_candidates_rebuild => "/admin/candidates/rebuild",
        admin_accounts_refresh => "/admin/accounts/refresh",
        admin_accounts_id_refresh => "/admin/accounts/{id}/refresh",
        admin_accounts_id_authorization => "/admin/accounts/{id}/authorization",
        admin_accounts_id_reset_credit => "/admin/accounts/{id}/reset-credit",
        capabilities => "/capabilities",
        admin_groups => "/admin/groups",
        admin_accounts => "/admin/accounts",
        admin_accounts_id => "/admin/accounts/{id}",
        admin_accounts_batch_preview => "/admin/accounts/batch-preview",
        admin_accounts_batches => "/admin/accounts/batches",
    }
    Members {
        admin_users => "/admin/users",
        admin_users_batch => "/admin/users/batch",
        admin_users_id => "/admin/users/{id}",
        admin_users_id_status => "/admin/users/{id}/status",
        admin_users_id_groups_group_rpm => "/admin/users/{id}/groups/{group}/rpm",
        admin_users_id_permissions => "/admin/users/{id}/permissions",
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
    Moderation {
        admin_moderation_id => "/admin/moderation/{id}",
        admin_moderation => "/admin/moderation",
        admin_moderation_test => "/admin/moderation/test",
        admin_moderation_preview => "/admin/moderation/preview",
        admin_moderation_events => "/admin/moderation/events",
        admin_moderation_actions => "/admin/moderation/actions",
    }
    Notifications {
        me_organizations => "/me/organizations",
        me_notifications => "/me/notifications",
        me_notifications_id => "/me/notifications/{id}",
        notifications_unsubscribe => "/notifications/unsubscribe",
    }
    OperationsSettings {
        traffic_minutes => "/traffic/minutes",
        admin_traffic_rebuild => "/admin/traffic/rebuild",
        admin_ops_policy => "/admin/ops/policy",
        admin_ops_log => "/admin/ops/log",
        admin_ops_reports => "/admin/ops/reports",
        admin_ops_backup => "/admin/ops/backup",
        admin_ops_cleanup => "/admin/ops/cleanup",
        admin_ops_cleanup_preview => "/admin/ops/cleanup/preview",
        admin_ops_cleanup_id => "/admin/ops/cleanup/{id}",
        admin_probe_templates => "/admin/probe-templates",
        admin_probe_templates_impact => "/admin/probe-templates/impact",
        admin_probe_templates_apply => "/admin/probe-templates/apply",
    }
    Passkeys {
        me_passkeys => "/me/passkeys",
        me_passkeys_register => "/me/passkeys/register",
        me_passkeys_finish => "/me/passkeys/finish",
        me_passkeys_id => "/me/passkeys/{id}",
        passkeys_login => "/passkeys/login",
        passkeys_finish => "/passkeys/finish",
    }
}
