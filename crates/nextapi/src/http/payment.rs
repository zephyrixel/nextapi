use payments::Rail;

pub fn rails(integrations: &crate::integrations::Configured) -> Option<&[Rail]> {
    integrations.as_ref().map(|c| c.rails.as_ref())
}

pub fn seal(
    integrations: &crate::integrations::Configured,
    id: core_types::OrderId,
    action: commerce::CheckoutAction,
) -> Option<Vec<u8>> {
    runtime::checkout::seal(&integrations.as_ref()?.sealing, id, action)
}
