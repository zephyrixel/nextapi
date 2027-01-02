use access::Actor;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

// Keep HTTP names in the adapter. The exhaustive conversion makes new policy
// actions a compile-time decision for the control API.
macro_rules! actions {
    ($($action:ident),+ $(,)?) => {
        #[derive(Serialize, Deserialize, ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum Action { $($action),+ }

        impl From<access::Action> for Action {
            fn from(action: access::Action) -> Self {
                match action {
                    $(access::Action::$action => Self::$action),+
                }
            }
        }
    };
}

actions! {
    Read,
    List,
    Create,
    Update,
    Revoke,
    Delete,
    Export,
    SelfCheck,
    Consume,
    Retrieve,
    Cancel,
    PreviewRoute,
    SetPrice,
    Publish,
    Diagnose,
    ViewCost,
    Adjust,
    RequestRefund,
    ApproveRefund,
    Fulfill,
    ResolveReview,
    Delegate,
    Audit,
    Install,
    Backup,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Me {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    pub id: String,
    pub display_name: String,
    pub groups: Vec<String>,
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delegated_actions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batch_group_ids: Vec<String>,
    /// Required for delegated review access, independently of scheduling groups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_group_ids: Vec<String>,
    /// Merchant instances for delegated order reads and refund approvals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_instance_ids: Vec<String>,
    /// Wallet owners for reconciliation, including personal quota windows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reconciliation_owner_ids: Vec<String>,
    /// Delegated settings access requires explicit site, billing or gateway sections.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setting_sections: Vec<String>,
    pub authority_revision: String,
}

pub fn me(actor: Actor) -> Me {
    Me {
        avatar: actor.avatar,
        id: actor.id.to_string(),
        display_name: actor.display_name.unwrap_or(actor.name),
        groups: actor.groups.iter().map(i64::to_string).collect(),
        delegated_actions: actor.scopes,
        setting_sections: actor.setting_sections,
        reconciliation_owner_ids: actor
            .reconciliation_owners
            .iter()
            .map(i64::to_string)
            .collect(),
        order_instance_ids: actor.order_instances.iter().map(i64::to_string).collect(),
        review_group_ids: actor.review_groups.iter().map(i64::to_string).collect(),
        batch_group_ids: actor.batch_groups.iter().map(i64::to_string).collect(),
        actions: access::console::actions(actor.admin)
            .into_iter()
            .map(Action::from)
            .collect(),
        authority_revision: actor.revision.to_string(),
    }
}
