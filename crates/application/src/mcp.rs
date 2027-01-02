use crate::write::Failure;
use access::Actor;
use serde_json::Value;
use std::future::Future;

pub struct Client {
    pub name: String,
    pub redirects: Vec<String>,
}
pub struct Approval<'a> {
    pub client: &'a str,
    pub redirect: &'a str,
    pub challenge: &'a str,
    pub code: &'a [u8],
    pub scopes: &'a [String],
}
pub enum Exchange<'a> {
    Code {
        redirect: &'a str,
        challenge: &'a str,
    },
    Refresh,
}
pub struct Access {
    pub actor: Actor,
    pub delegation: i64,
    pub tools: Vec<String>,
}
/// Persistence operations shared by OAuth and the MCP HTTP transport.
pub trait Grants: Clone + Send + Sync + 'static {
    fn register_mcp(
        &self,
        id: &str,
        name: &str,
        uris: &[String],
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn mcp_client(&self, id: &str) -> impl Future<Output = Result<Client, Failure>> + Send;

    fn approve_mcp(
        &self,
        actor: &Actor,
        a: Approval<'_>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn exchange_mcp(
        &self,
        client: &str,
        exchange: Exchange<'_>,
        presented: &[u8],
        access: &[u8],
        refresh: &[u8],
    ) -> impl Future<Output = Result<Vec<String>, Failure>> + Send;

    fn connections(&self, user: i64) -> impl Future<Output = Result<Vec<Value>, Failure>> + Send;

    fn purge_mcp(&self, owner: i64) -> impl Future<Output = Result<i64, Failure>> + Send;

    fn revoke_mcp(
        &self,
        owner: Option<(i64, i64)>,
        client: Option<&str>,
        hash: Option<&[u8]>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub trait Sessions: Clone + Send + Sync + 'static {
    fn mcp_access(&self, hash: &[u8]) -> impl Future<Output = Result<Access, Failure>> + Send;

    fn open_mcp(
        &self,
        grant: i64,
        access: &[u8],
        digest: &[u8],
        protocol: &str,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn resume_mcp(
        &self,
        grant: i64,
        digest: &[u8],
        access: &[u8],
        protocol: Option<&str>,
        ready: bool,
        stream: bool,
    ) -> impl Future<Output = Result<(bool, i64), Failure>> + Send;

    fn stream_active(
        &self,
        digest: &[u8],
        access: &[u8],
        revision: i64,
    ) -> impl Future<Output = Result<bool, Failure>> + Send;

    fn close_mcp(
        &self,
        grant: i64,
        digest: &[u8],
        access: &[u8],
        protocol: Option<&str>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn audit_tool(
        &self,
        actor: i64,
        grant: i64,
        tool: &str,
        allowed: bool,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
