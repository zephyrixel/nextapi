use crate::write::{Failure, WriteMeta};
use gateway::{chat::Invocation, media::voices::Voice};

pub trait Voices: Clone + Send + Sync + 'static {
    fn list(&self, i: &Invocation) -> impl Future<Output = Result<Vec<Voice>, Failure>> + Send;
    fn detail(
        &self,
        i: &Invocation,
        key: i64,
    ) -> impl Future<Output = Result<Voice, Failure>> + Send;
    fn preview(
        &self,
        i: &Invocation,
        key: i64,
    ) -> impl Future<Output = Result<(&'static str, Vec<u8>), Failure>> + Send;
    fn create(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        model: &str,
        name: &str,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<Voice, Failure>> + Send;
    fn rename(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        key: i64,
        name: &str,
    ) -> impl Future<Output = Result<Voice, Failure>> + Send;
    fn delete(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        key: i64,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub struct Speech {
    pub model: String,
    pub text: String,
    pub voice_id: String,
    pub language: Option<String>,
    pub units: u32,
}

pub trait Audio: Clone + Send + Sync + 'static {
    fn synthesize(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        speech: Speech,
    ) -> impl Future<Output = Result<(String, Vec<u8>), Failure>> + Send;
    fn transcribe(
        &self,
        i: &Invocation,
        meta: WriteMeta,
        model: &str,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn transcript(
        &self,
        i: &Invocation,
        id: i64,
    ) -> impl Future<Output = Result<(String, Vec<u8>), Failure>> + Send;
}
