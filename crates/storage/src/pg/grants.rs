//! Lookup uses a statement snapshot. A result never replaces the locked
//! revision and generation checks in admission, commands or media access.
use super::*;
use access::keys::Subject;
use core_types::{CallId, GrantId, GroupId, UserId};
use gateway::chat::Invocation;
use pool::routes::required_channel;
use sqlx::Row;
use std::net::IpAddr;

impl PgAdmission {
    pub async fn authenticate(
        &self,
        digest: &[u8],
        source: IpAddr,
        dedicated: bool,
    ) -> Result<Invocation> {
        let scope = Subject::Presented { dedicated }.scope(source);
        let row = sqlx::query(
            "SELECT nextval('entity_id') call_id,k.*,c.platform
             FROM active_grant($1,$2::text::inet,$3) k
             LEFT JOIN channels c ON c.group_id=k.group_id",
        )
        .bind(digest)
        .bind(scope.address.to_string())
        .bind(required_channel(scope.dedicated))
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Authentication)?;
        invocation(row, scope.dedicated)
    }
}

pub(super) fn check_channel(supported: bool) -> Result<()> {
    supported.then_some(()).ok_or(Error::Denied)
}

pub(super) fn invocation(row: sqlx::postgres::PgRow, dedicated: bool) -> Result<Invocation> {
    check_channel(row.try_get("channel_supported")?)?;
    let platform: Option<&str> = row.try_get("platform")?;
    Ok(Invocation {
        id: CallId::try_from(row.try_get::<i64, _>("call_id")?)?,
        user: UserId::try_from(row.try_get::<i64, _>("user_id")?)?,
        grant: GrantId::try_from(row.try_get::<i64, _>("id")?)?,
        group: GroupId::try_from(row.try_get::<i64, _>("group_id")?)?,
        channel: platform.and_then(|name| name.parse().ok()),
        revision: row.try_get("revision")?,
        dedicated,
    })
}
