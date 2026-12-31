use crate::chat::Usage;
use inference::chat::Part;

/// A live provider stream. Only the adapter handles clocks, transport and encoding.
pub trait Stream {
    type Error;
    fn next(&mut self, bound: bool) -> impl Future<Output = Result<Part, Self::Error>> + Send;
    fn bind(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn write(&mut self, bytes: Vec<u8>) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn extend(
        &mut self,
        next: u32,
        units: Usage,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    fn resume(&mut self, next: u32) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn capture(
        &mut self,
        body: &mut Vec<u8>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn incomplete(cause: &'static str) -> Self::Error;
}

/// The supervisor retains the binding across cancellation of a pending read or write.
pub async fn forward<S: Stream>(
    source: &mut S,
    bound: &mut bool,
    limit: Option<u32>,
) -> Result<(Vec<u8>, Usage), S::Error> {
    let (mut body, units) = loop {
        match source.next(*bound).await? {
            Part::Data(bytes) => {
                if !*bound {
                    source.bind().await?;
                    *bound = true;
                }
                source.write(bytes).await?;
            }
            Part::Checkpoint { body, units, next } => {
                if !*bound {
                    return Err(S::incomplete("missing_source"));
                }
                // The complete prefix is authoritative until funding for a pull is confirmed.
                if !source.extend(next, units).await? {
                    break (body, units);
                }
                source.resume(next).await?;
            }
            Part::Final { body, units } => {
                if limit.is_some_and(|limit| units.total > limit) {
                    return Err(S::incomplete("meter_over_limit"));
                }
                break (body, units);
            }
        }
    };
    source.capture(&mut body).await?;
    Ok((body, units))
}
