use crate::Denial;

pub struct Actor {
    pub avatar: Option<String>,
    pub id: i64,
    pub name: String,
    pub display_name: Option<String>,
    pub password_generation: i64,
    pub revision: i64,
    pub admin: bool,
    pub scopes: Vec<String>,
    pub batch_groups: Vec<i64>,
    pub review_groups: Vec<i64>,
    pub order_instances: Vec<i64>,
    pub reconciliation_owners: Vec<i64>,
    pub setting_sections: Vec<String>,
    pub groups: Vec<i64>,
}

impl Actor {
    pub fn require_group(&self, group: i64) -> Result<i64, Denial> {
        self.groups
            .contains(&group)
            .then_some(group)
            .ok_or(Denial::OutsideScope)
    }

    pub fn same_admin(&self, previous: &Self) -> bool {
        self.admin && self.id == previous.id && self.revision == previous.revision
    }

    pub fn require(&self, action: &str) -> Result<(), Denial> {
        if self.admin || self.scopes.iter().any(|s| s == action) {
            Ok(())
        } else {
            Err(Denial::OutsideScope)
        }
    }
}

pub enum GrantInvalidation {
    Deactivate,
    Revoke,
}

impl GrantInvalidation {
    pub fn for_status(enabled: bool) -> Option<Self> {
        (!enabled).then_some(Self::Deactivate)
    }
}
