pub mod credentials;
pub mod refunds;

mod error;
pub mod invoke;
pub mod moderation;
pub mod routing;
pub mod upstream;
use application::write::Failure as Error;
pub mod checkout;
pub mod checks;
pub mod identity;
pub mod maintenance;
pub mod media;
pub mod releases;

pub mod mail;
pub mod sealing;

/// After dispatch, dropping the request only abandons the reply. The driver keeps
/// the resources needed to record the original outcome, including during drain.
async fn run_tracked<T: Send + 'static>(
    tasks: &tokio_util::task::TaskTracker,
    action: impl Future<Output = Result<T, Error>> + Send + 'static,
) -> Result<T, Error> {
    tasks.spawn(action).await.map_err(|_| Error::Unavailable)?
}
