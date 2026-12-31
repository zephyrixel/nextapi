use crate::chat::{Runtime, execution};

/// The application-level invocation boundary.  Adapters build a runtime with
/// already parsed input and explicit dependencies, then hand orchestration to
/// this type.  Retry, settlement and post-commit delivery stay in one chain.
pub struct Invoke<'a, R: Runtime> {
    runtime: &'a R,
    candidates: usize,
}

impl<'a, R: Runtime> Invoke<'a, R> {
    pub fn new(runtime: &'a R, candidates: usize) -> Self {
        Self {
            runtime,
            candidates,
        }
    }

    pub async fn run(self) -> Result<(), R::Error> {
        execution::execute(self.runtime, self.candidates).await
    }
}
