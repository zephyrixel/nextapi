use crate::Action;
pub fn actions(admin: bool) -> Vec<Action> {
    use Action::*;
    let mut actions = vec![
        Read,
        List,
        Create,
        Update,
        Revoke,
        Consume,
        Retrieve,
        Cancel,
        RequestRefund,
    ];
    if admin {
        actions.extend([
            PreviewRoute,
            SetPrice,
            Publish,
            Diagnose,
            ViewCost,
            ResolveReview,
            Adjust,
            ApproveRefund,
            Audit,
        ]);
    }
    actions
}
