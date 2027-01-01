#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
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

#[derive(Debug)]
pub enum Denial {
    OutsideScope,
}

pub struct Permissions {
    pub scopes: Vec<String>,
    pub batch_groups: Vec<i64>,
    pub review_groups: Vec<i64>,
    pub order_instances: Vec<i64>,
    pub reconciliation_owners: Vec<i64>,
    pub setting_sections: Vec<String>,
}

impl Permissions {
    pub fn checked(self) -> Option<Self> {
        let Permissions {
            mut scopes,
            mut batch_groups,
            mut review_groups,
            mut order_instances,
            mut reconciliation_owners,
            mut setting_sections,
        } = self;
        let has = |action| scopes.iter().any(|scope| scope == action);
        let reads_settings = has("read_settings");
        let reads_orders = has("read_orders");
        if has("reconcile") == reconciliation_owners.is_empty()
            || reads_settings == setting_sections.is_empty()
            || (!reads_settings && has("settings"))
            || reads_orders == order_instances.is_empty()
            || (!reads_orders && has("approve_refund"))
            || has("batch") == batch_groups.is_empty()
            || has("read_reviews") == review_groups.is_empty()
        {
            return None;
        }
        for ids in [
            &mut batch_groups,
            &mut review_groups,
            &mut order_instances,
            &mut reconciliation_owners,
        ] {
            ids.sort_unstable();
            ids.dedup();
        }
        setting_sections.sort_unstable();
        setting_sections.dedup();
        scopes.sort();
        scopes.dedup();
        Some(Self {
            scopes,
            batch_groups,
            review_groups,
            order_instances,
            reconciliation_owners,
            setting_sections,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delegated_actions_require_matching_scope_and_deduplicate() {
        let policy = |scopes: &[&str], instances: Vec<i64>, sections: Vec<String>| Permissions {
            scopes: scopes.iter().map(|&scope| scope.into()).collect(),
            batch_groups: vec![],
            review_groups: vec![],
            order_instances: instances,
            reconciliation_owners: vec![],
            setting_sections: sections,
        };
        assert!(
            policy(&["approve_refund"], vec![], vec![])
                .checked()
                .is_none()
        );
        assert!(policy(&["read_orders"], vec![], vec![]).checked().is_none());
        assert!(
            policy(&["settings"], vec![], vec!["site".into()])
                .checked()
                .is_none()
        );
        let checked = policy(
            &["read_orders", "approve_refund", "read_orders"],
            vec![8, 2, 8],
            vec![],
        )
        .checked()
        .unwrap();
        assert_eq!(checked.scopes, ["approve_refund", "read_orders"]);
        assert_eq!(checked.order_instances, [2, 8]);
    }
}
