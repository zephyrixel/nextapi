//! Public clients have no shared secret. All bearer material is persisted as digests.
use super::*;
use access::Actor;
pub use application::mcp::{Access, Approval, Client, Exchange};
use application::write::Failure;
use serde_json::Value;
use sqlx::Row;

#[derive(Clone)]
pub struct PgMcp {
    pub(super) ordinary: PgPool,
}
impl PgMcp {
    pub async fn register_mcp(&self, id: &str, name: &str, uris: &[String]) -> Result<()> {
        // Bound each sweep. A client that still owns a grant is never removed.
        sqlx::query("WITH expired AS (DELETE FROM mcp_grants WHERE id IN
        (SELECT id FROM mcp_grants WHERE expires_at<=now() OR (access_hash IS NULL AND code_until<=now())
         LIMIT 128 FOR UPDATE SKIP LOCKED))
        DELETE FROM mcp_clients WHERE id IN (SELECT c.id FROM mcp_clients c
          WHERE registered_at<now()-interval '30 days' AND NOT EXISTS(SELECT FROM mcp_grants WHERE client_id=c.id)
          LIMIT 128 FOR UPDATE SKIP LOCKED)").execute(&self.ordinary).await?;
        sqlx::query("INSERT INTO mcp_clients(id,name,redirects) VALUES($1,$2,$3)")
            .bind(id)
            .bind(name)
            .bind(uris)
            .execute(&self.ordinary)
            .await?;
        Ok(())
    }
    pub async fn mcp_client(&self, id: &str) -> Result<Client> {
        let (name, redirects) =
            sqlx::query_as("SELECT name,redirects FROM mcp_clients WHERE id=$1")
                .bind(id)
                .fetch_one(&self.ordinary)
                .await?;
        Ok(Client { name, redirects })
    }
    pub async fn approve_mcp(&self, actor: &Actor, a: Approval<'_>) -> Result<()> {
        sqlx::query("WITH approved AS (INSERT INTO mcp_grants(user_id,revision,generation,client_id,scopes,redirect,challenge,code_hash)
        SELECT u.id,u.revision,u.password_generation,c.id,$4,$5,$6,$7 FROM users u CROSS JOIN mcp_clients c
        WHERE u.id=$1 AND u.enabled AND u.revision=$2 AND c.id=$3 AND $5=ANY(c.redirects)
        AND u.password_generation=$8 FOR SHARE OF u RETURNING id)
        INSERT INTO audit(actor,action,subject) SELECT $1,'mcp_approve',id FROM approved RETURNING id")
      .bind(actor.id).bind(actor.revision).bind(a.client).bind(a.scopes).bind(a.redirect).bind(a.challenge).bind(a.code).bind(actor.password_generation)
      .fetch_optional(&self.ordinary).await?.ok_or(Error::Forbidden)?;
        Ok(())
    }
    pub async fn exchange_mcp(
        &self,
        client: &str,
        exchange: Exchange<'_>,
        presented: &[u8],
        access: &[u8],
        refresh: &[u8],
    ) -> Result<Vec<String>> {
        let mut tx = self.ordinary.begin().await?;
        let (redirect, challenge) = match exchange {
            Exchange::Code {
                redirect,
                challenge,
            } => (Some(redirect), Some(challenge)),
            Exchange::Refresh => (None, None),
        };
        let scopes=sqlx::query_scalar("UPDATE mcp_grants g SET code_hash=NULL,access_hash=$5,access_until=now()+interval '1 hour',refresh_hash=$6
        FROM users u WHERE g.client_id=$1 AND u.id=g.user_id AND u.enabled AND u.revision=g.revision AND u.password_generation=g.generation
        AND g.expires_at>clock_timestamp() AND g.revoked_at IS NULL AND
        (($3::text IS NOT NULL AND g.code_hash=$2 AND g.code_until>clock_timestamp() AND g.redirect=$3 AND g.challenge=$4)
         OR ($3 IS NULL AND g.refresh_hash=$2)) RETURNING g.scopes")
      .bind(client).bind(presented).bind(redirect).bind(challenge).bind(access).bind(refresh).fetch_optional(&mut *tx).await?;
        if redirect.is_none() {
            if scopes.is_some() {
                sqlx::query(
                    "INSERT INTO mcp_rotations SELECT $1,id FROM mcp_grants WHERE refresh_hash=$2",
                )
                .bind(presented)
                .bind(refresh)
                .execute(&mut *tx)
                .await?;
            } else {
                // Reuse of a rotated refresh token invalidates the complete family.
                sqlx::query("UPDATE mcp_grants SET revoked_at=now() WHERE client_id=$1 AND revoked_at IS NULL AND id=(SELECT delegation FROM mcp_rotations WHERE digest=$2)")
               .bind(client).bind(presented).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
        scopes.ok_or(Error::Authentication)
    }
    pub async fn connections(&self, user: i64) -> Result<Vec<Value>> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',g.id::text,'name',c.name,'redirect_uri',g.redirect,'scopes',g.scopes,'issued_at',g.issued_at,'expires_at',g.expires_at)
        FROM mcp_grants g JOIN mcp_clients c ON c.id=g.client_id JOIN users u ON u.id=g.user_id
        WHERE g.user_id=$1 AND g.revision=u.revision AND g.generation=u.password_generation AND g.revoked_at IS NULL AND g.expires_at>now()
          AND (access_hash IS NOT NULL OR code_until>now()) ORDER BY g.id DESC").bind(user).fetch_all(&self.ordinary).await?)
    }
    // Revocation and audit are permanent. Remove only expired display material
    // and the associated rotation/session data, scoped to this principal.
    pub async fn purge_mcp(&self, owner: i64) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "WITH removed AS (
              DELETE FROM mcp_grants WHERE user_id=$1 AND revoked_at <
              now()-(SELECT make_interval(days=>retention_days) FROM ops_policy)
              RETURNING id
            ), logged AS (
              INSERT INTO audit(actor,action,subject) SELECT $1,'mcp_purge',id FROM removed
            ) SELECT count(*) FROM removed",
        )
        .bind(owner)
        .fetch_one(&self.ordinary)
        .await?)
    }

    pub async fn revoke_mcp(
        &self,
        owner: Option<(i64, i64)>,
        client: Option<&str>,
        hash: Option<&[u8]>,
    ) -> Result<()> {
        let (user, id) = owner.unzip();
        sqlx::query("WITH revoked AS (UPDATE mcp_grants SET revoked_at=now() WHERE revoked_at IS NULL AND
        ((user_id=$1 AND id=$2) OR (($3::text IS NULL OR client_id=$3) AND (access_hash=$4 OR refresh_hash=$4)))
        RETURNING id,user_id), closed AS (DELETE FROM mcp_sessions s USING revoked r WHERE s.delegation=r.id)
        INSERT INTO audit(actor,action,subject) SELECT user_id,'mcp_revoke',id FROM revoked")
       .bind(user).bind(id).bind(client).bind(hash).execute(&self.ordinary).await?;
        Ok(())
    }
    pub async fn mcp_access(&self, hash: &[u8]) -> Result<Access> {
        sqlx::query(&format!("{}, g.id delegation,g.scopes tools FROM active_mcp_grants g JOIN users u ON u.id=g.user_id WHERE g.access_hash=$1",identity::ACTOR_COLUMNS))
            .bind(hash)
            .try_map(|row| Ok(Access {
                actor: identity::actor(&row)?,
                delegation: row.try_get("delegation")?,
                tools: row.try_get("tools")?,
            }))
            .fetch_optional(&self.ordinary).await?.ok_or(Error::Authentication)
    }
    pub async fn open_mcp(
        &self,
        grant: i64,
        access: &[u8],
        digest: &[u8],
        protocol: &str,
    ) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        // Serialize admission by grant, then count in a fresh statement.
        sqlx::query("SELECT 1 FROM active_mcp_grants WHERE id=$1 AND access_hash=$2 FOR UPDATE")
            .bind(grant)
            .bind(access)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::Authentication)?;
        sqlx::query("WITH expired AS (DELETE FROM mcp_sessions WHERE digest IN
       (SELECT digest FROM mcp_sessions WHERE expires_at<=now() LIMIT 128 FOR UPDATE SKIP LOCKED))
       INSERT INTO mcp_sessions(digest,delegation,protocol) SELECT $1,$2,$3 WHERE
       (SELECT count(*) FROM mcp_sessions WHERE delegation=$2 AND expires_at>now())<32 RETURNING digest")
      .bind(digest).bind(grant).bind(protocol).fetch_optional(&mut *tx).await?.ok_or(Error::Rate)?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn resume_mcp(
        &self,
        grant: i64,
        digest: &[u8],
        access: &[u8],
        protocol: Option<&str>,
        ready: bool,
        stream: bool,
    ) -> Result<(bool, i64)> {
        sqlx::query_as("UPDATE mcp_sessions s SET expires_at=now()+interval '30 minutes',ready=s.ready OR $4,
        stream_revision=s.stream_revision+CASE WHEN $6 THEN 1 ELSE 0 END FROM active_mcp_grants g
        WHERE s.digest=$1 AND s.delegation=$2 AND g.id=$2 AND g.access_hash=$5 AND s.expires_at>clock_timestamp()
        AND ($3::text IS NULL OR s.protocol=$3) RETURNING s.ready,s.stream_revision")
       .bind(digest).bind(grant).bind(protocol).bind(ready).bind(access).bind(stream)
       .fetch_optional(&self.ordinary).await?.ok_or(Error::Missing)
    }
    pub async fn stream_active(&self, digest: &[u8], access: &[u8], revision: i64) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT FROM mcp_sessions s JOIN active_mcp_grants g ON g.id=s.delegation
        WHERE s.digest=$1 AND g.access_hash=$2 AND s.stream_revision=$3 AND s.expires_at>clock_timestamp())")
       .bind(digest).bind(access).bind(revision).fetch_one(&self.ordinary).await?)
    }
    pub async fn close_mcp(
        &self,
        grant: i64,
        digest: &[u8],
        access: &[u8],
        protocol: Option<&str>,
    ) -> Result<()> {
        sqlx::query("DELETE FROM mcp_sessions s USING active_mcp_grants g WHERE s.digest=$1 AND s.delegation=$2
        AND g.id=$2 AND g.access_hash=$3 AND ($4::text IS NULL OR s.protocol=$4) RETURNING s.digest")
      .bind(digest).bind(grant).bind(access).bind(protocol).fetch_one(&self.ordinary).await?;
        Ok(())
    }
    pub async fn audit_tool(
        &self,
        actor: i64,
        grant: i64,
        tool: &str,
        allowed: bool,
    ) -> Result<()> {
        sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,$2,$3)")
            .bind(actor)
            .bind(format!(
                "mcp.{}.{tool}",
                if allowed { "invoke" } else { "denied" }
            ))
            .bind(grant)
            .execute(&self.ordinary)
            .await?;
        Ok(())
    }
}

impl application::mcp::Store for PgMcp {
    async fn register_mcp(
        &self,
        id: &str,
        name: &str,
        uris: &[String],
    ) -> std::result::Result<(), Failure> {
        Ok(PgMcp::register_mcp(self, id, name, uris).await?)
    }

    async fn mcp_client(&self, id: &str) -> std::result::Result<Client, Failure> {
        Ok(PgMcp::mcp_client(self, id).await?)
    }

    async fn approve_mcp(
        &self,
        actor: &Actor,
        a: Approval<'_>,
    ) -> std::result::Result<(), Failure> {
        Ok(PgMcp::approve_mcp(self, actor, a).await?)
    }

    async fn exchange_mcp(
        &self,
        client: &str,
        exchange: Exchange<'_>,
        presented: &[u8],
        access: &[u8],
        refresh: &[u8],
    ) -> std::result::Result<Vec<String>, Failure> {
        Ok(PgMcp::exchange_mcp(self, client, exchange, presented, access, refresh).await?)
    }

    async fn connections(&self, user: i64) -> std::result::Result<Vec<Value>, Failure> {
        Ok(PgMcp::connections(self, user).await?)
    }

    async fn purge_mcp(&self, owner: i64) -> std::result::Result<i64, Failure> {
        Ok(PgMcp::purge_mcp(self, owner).await?)
    }

    async fn revoke_mcp(
        &self,
        owner: Option<(i64, i64)>,
        client: Option<&str>,
        hash: Option<&[u8]>,
    ) -> std::result::Result<(), Failure> {
        Ok(PgMcp::revoke_mcp(self, owner, client, hash).await?)
    }

    async fn mcp_access(&self, hash: &[u8]) -> std::result::Result<Access, Failure> {
        Ok(PgMcp::mcp_access(self, hash).await?)
    }

    async fn open_mcp(
        &self,
        grant: i64,
        access: &[u8],
        digest: &[u8],
        protocol: &str,
    ) -> std::result::Result<(), Failure> {
        Ok(PgMcp::open_mcp(self, grant, access, digest, protocol).await?)
    }

    async fn resume_mcp(
        &self,
        grant: i64,
        digest: &[u8],
        access: &[u8],
        protocol: Option<&str>,
        ready: bool,
        stream: bool,
    ) -> std::result::Result<(bool, i64), Failure> {
        Ok(PgMcp::resume_mcp(self, grant, digest, access, protocol, ready, stream).await?)
    }

    async fn stream_active(
        &self,
        digest: &[u8],
        access: &[u8],
        revision: i64,
    ) -> std::result::Result<bool, Failure> {
        Ok(PgMcp::stream_active(self, digest, access, revision).await?)
    }

    async fn close_mcp(
        &self,
        grant: i64,
        digest: &[u8],
        access: &[u8],
        protocol: Option<&str>,
    ) -> std::result::Result<(), Failure> {
        Ok(PgMcp::close_mcp(self, grant, digest, access, protocol).await?)
    }

    async fn audit_tool(
        &self,
        actor: i64,
        grant: i64,
        tool: &str,
        allowed: bool,
    ) -> std::result::Result<(), Failure> {
        Ok(PgMcp::audit_tool(self, actor, grant, tool, allowed).await?)
    }
}
