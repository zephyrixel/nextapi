use crate::Services;
use axum::extract::FromRef;

macro_rules! states {
    ($($name:ident($ty:ty) => $field:ident;)+) => {$(
        pub struct $name(pub $ty);

        impl FromRef<Services> for $name {
            fn from_ref(app: &Services) -> Self {
                Self(app.$field.clone())
            }
        }
    )+};
}

states! {
    PersonalProfile(storage::PgPersonalProfile) => personal_profile;
    MailTemplates(storage::PgMailTemplates) => mail_templates;
    AffiliateRules(storage::PgAffiliateRules) => affiliate_rules;
    Payouts(storage::PgPayouts) => payouts;
    Announcements(storage::PgAnnouncements) => announcements;
    VoucherAdmin(storage::PgVoucherAdmin) => voucher_admin;
    Redemptions(storage::PgRedemptions) => redemptions;
    Subscriptions(storage::PgSubscriptions) => subscriptions;
    HardLimits(storage::PgHardLimits) => hard_limits;
    Delegations(storage::PgDelegations) => delegations;
    MemberAdmin(storage::PgMemberAdmin) => member_admin;
    ProfileFields(storage::PgProfileFields) => profile_fields;
    Promotions(storage::PgPromotions) => promotions;
    LoginBudget(std::sync::Arc<tokio::sync::Semaphore>) => login_budget;
    SiteOrigin(String) => origin;
}
