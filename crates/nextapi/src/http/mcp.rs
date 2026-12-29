pub enum Entry {
    Discovery,
    Registration,
    Exchange,
    Revoke,
    Post,
    Get,
    Delete,
}

pub enum UserTool {
    Profile,
    PlatformQuota,
    Groups,
    Channels,
    ListIdentities,
    GetIdentity,
    CreateIdentity,
    UpdateIdentity,
    RevokeIdentity,
    Usage,
    UsageStats,
    Overview,
    Subscriptions,
    SubscriptionSummary,
}

pub enum AdminTool {
    Overview,
    Users,
    User,
    UpdateUser,
    AdjustBalance,
    Groups,
    Group,
    CreateGroup,
    UpdateGroup,
    DeleteGroup,
    Accounts,
    Account,
    UpdateAccount,
    ToggleScheduling,
    ClearError,
    Usage,
    UsageStats,
    Subscriptions,
    Subscription,
    AssignSubscription,
    ExtendSubscription,
    RevokeSubscription,
    Operations,
}

pub enum Tool {
    User(UserTool),
    Admin(AdminTool),
}

pub struct ToolSpec {
    pub name: String,
    pub tool: Tool,
    pub action: access::Action,
    pub requires_step_up: bool,
}

pub fn routes(_store: std::sync::Arc<storage::PgStore>) -> axum::Router {
    todo!()
}
