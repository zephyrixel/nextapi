/// Deployment-wide publication mode applies to anonymous readers and non-admin sessions.
pub fn visible(admin_only: bool, administrator: bool) -> bool {
    !admin_only || administrator
}
