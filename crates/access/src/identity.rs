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
    pub fn require(&self, action: &str) -> Result<(), Denial> {
        if self.admin || self.scopes.iter().any(|s| s == action) {
            Ok(())
        } else {
            Err(Denial::OutsideScope)
        }
    }
}
