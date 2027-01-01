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
