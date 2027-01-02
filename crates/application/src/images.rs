use crate::write::{Failure, WriteMeta};
use gateway::{
    chat::Invocation,
    media::{
        ImageAction,
        images::{Entry, Input, Task},
    },
};
use std::net::IpAddr;

pub trait Generate: Clone + Send + Sync + 'static {
    fn configured(&self) -> bool;
    fn screen(
        &self,
        inv: &Invocation,
        prompt: &str,
        source: Option<&[u8]>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
    fn submit(
        &self,
        meta: WriteMeta,
        inv: Invocation,
        alias: String,
        count: u8,
        input: Input,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn wait(
        &self,
        inv: &Invocation,
        batch: i64,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, Failure>> + Send;
    fn clean_edit(&self, data: Vec<u8>) -> impl Future<Output = Result<Vec<u8>, Failure>> + Send;
}

pub trait Jobs: Clone + Send + Sync + 'static {
    fn owner(
        &self,
        user: i64,
        grant: i64,
        ip: IpAddr,
    ) -> impl Future<Output = Result<Invocation, Failure>> + Send;
    fn list(
        &self,
        user: i64,
        ip: IpAddr,
        batch: Option<i64>,
    ) -> impl Future<Output = Result<Vec<Entry>, Failure>> + Send;
    fn task(
        &self,
        inv: &Invocation,
        id: i64,
        action: ImageAction,
    ) -> impl Future<Output = Result<Task, Failure>> + Send;
    fn batch(
        &self,
        inv: &Invocation,
        id: i64,
        action: ImageAction,
    ) -> impl Future<Output = Result<Vec<Task>, Failure>> + Send;
}

pub trait Download: Clone + Send + Sync + 'static {
    fn content(
        &self,
        inv: &Invocation,
        id: i64,
    ) -> impl Future<Output = Result<(&'static str, Vec<u8>), Failure>> + Send;
    fn archive(
        &self,
        inv: &Invocation,
        id: i64,
    ) -> impl Future<Output = Result<Vec<(String, Vec<u8>)>, Failure>> + Send;
}
