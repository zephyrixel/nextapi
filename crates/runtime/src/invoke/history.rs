use super::*;

pub(super) fn context(call: i64, operation: &str, upstream: &str) -> Vec<u8> {
    format!("history/{call}/{operation}/{upstream}").into_bytes()
}

impl Call {
    pub(super) fn capture(&self, account: core_types::AccountId, body: &[u8]) -> Result<()> {
        let Input::Conversation(chat, format) = &self.input else {
            return Ok(());
        };
        if !chat.native.retain {
            return Ok(());
        }
        let (items, upstream) = match self.target.for_account(account)? {
            Target::Remote { request, .. } => (
                request.history().ok_or(Error::Upstream)?,
                request.upstream(),
            ),
            #[cfg(feature = "fixtures")]
            Target::Fixture(_) => return Err(Error::Unsatisfied),
        };
        let raw =
            wire::history::append(*format, chat.native.compact, items, body).map_err(|error| {
                match error {
                    wire::history::Error::Unsupported => Error::Unsatisfied,
                    wire::history::Error::InvalidResponse => Error::Upstream,
                }
            })?;
        if raw.len() > gateway::invoke::HISTORY_LIMIT - crate::sealing::OVERHEAD {
            return Err(Error::Capacity);
        }
        let aad = context(
            self.plan.invocation().id.get(),
            self.input.operation(),
            upstream,
        );
        let sealed = self
            .execution
            .deployment
            .integrations()
            .ok_or(Error::Unsatisfied)?
            .sealing
            .seal(&aad, raw)?;
        self.history.set(sealed).map_err(|_| Error::Conflict)
    }
}
