use crate::write::{Failure, WriteMeta};
use gateway::{
    chat::Invocation,
    media::video::{Plan, Status},
};

pub trait Files: Clone + Send + Sync + 'static {
    fn upload(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn delete(&self, i: &Invocation, id: i64) -> impl Future<Output = Result<(), Failure>> + Send;
    fn file(
        &self,
        i: &Invocation,
        id: i64,
    ) -> impl Future<Output = Result<Vec<u8>, Failure>> + Send;
    fn get(
        &self,
        i: &Invocation,
        id: i64,
        operation: &str,
    ) -> impl Future<Output = Result<(String, Vec<u8>), Failure>> + Send;
}

pub struct Read {
    pub file: i64,
    pub model: String,
    pub prompt: String,
    pub max_output_tokens: Option<u32>,
}

pub enum Generated {
    Accepted(i64, Status),
    Content(String, Vec<u8>),
}

pub trait Generate: Clone + Send + Sync + 'static {
    /// Check access to the staged file before reporting an invalid write intent.
    fn understand(
        &self,
        i: &Invocation,
        meta: Result<WriteMeta, Failure>,
        input: Read,
    ) -> impl Future<Output = Result<(String, Vec<u8>), Failure>> + Send;
    fn generate(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        model: String,
        plan: Plan,
        wait: bool,
    ) -> impl Future<Output = Result<Generated, Failure>> + Send;
    fn status(
        &self,
        i: &Invocation,
        id: i64,
        operation: &str,
    ) -> impl Future<Output = Result<Status, Failure>> + Send;
    fn cancel(&self, i: &Invocation, id: i64) -> impl Future<Output = Result<u16, Failure>> + Send;
}
