use super::*;

#[derive(Clone)]
pub struct PgSearch {
    pub(super) ordinary: PgPool,
}

impl PgSearch {
    pub async fn search_start(
        &self,
        i: &gateway::chat::Invocation,
        provider: &str,
        registration: gateway::invoke::registration::Search,
    ) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        let group = i.group.get();
        let call = i.id.get();
        let generation = if let Some(limit) = registration.quota {
            let generation:i64=sqlx::query_scalar("INSERT INTO search_limits(provider,group_id) VALUES($1,$2)
                ON CONFLICT(provider,group_id) DO UPDATE SET provider=excluded.provider RETURNING generation")
                .bind(provider).bind(group).fetch_one(&mut *tx).await?;
            let held:i64=sqlx::query_scalar("SELECT count(*) FROM search_calls s JOIN calls c ON c.id=s.call_id
                WHERE s.provider=$1 AND s.group_id=$2 AND s.connector_generation=$3 AND c.id<>$4 AND c.state<>'released'")
                .bind(provider).bind(group).bind(generation).bind(call).fetch_one(&mut *tx).await?;
            if held >= i64::from(limit) {
                return Err(Error::Rate);
            }
            Some(generation)
        } else {
            None
        };
        sqlx::query("INSERT INTO search_calls(call_id,provider,group_id,kind,native_tool,connector_generation)
            VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(call_id) DO UPDATE SET provider=excluded.provider,connector_generation=excluded.connector_generation")
            .bind(call).bind(provider).bind(group).bind(registration.kind).bind(registration.native).bind(generation).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn search_used(&self, provider: &str, group: i64) -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT count(*) FROM search_calls s JOIN calls c ON c.id=s.call_id
            JOIN search_limits l ON l.group_id=s.group_id AND l.provider=s.provider AND l.generation=s.connector_generation
            WHERE s.provider=$1 AND s.group_id=$2 AND c.state='settled'")
            .bind(provider).bind(group).fetch_one(&self.ordinary).await?)
    }
    pub async fn reset_search(
        &self,
        write: AuthenticatedWrite,
        provider: &str,
        group: i64,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "reset_search", Some(group));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE search_limits SET generation=generation+1 WHERE provider=$1 AND group_id=$2")
                .bind(provider).bind(group).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }
}
