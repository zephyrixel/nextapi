//! Management projections. Keep authorization material out of every projection.
use super::*;
use serde_json::Value;

impl PgStore {
    pub async fn member_details(&self, user: i64) -> Result<Value> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',u.id::text,'display_name',coalesce(u.display_name,u.name),
        'enabled',u.enabled,'revision',u.revision::text,'capacity',c.ceiling,'rpm',c.rpm,
        'groups',ARRAY(SELECT group_id::text FROM memberships WHERE user_id=u.id ORDER BY group_id))
        FROM users u JOIN capacity c ON c.kind='user' AND c.resource_id=u.id
        WHERE u.id=$1 AND u.deleted_at IS NULL").bind(user).fetch_one(&self.ordinary).await?)
    }
    pub async fn member_channels(&self, user: i64) -> Result<Vec<Value>> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('group_id',g.id::text,'name',g.name,'platform',c.platform,
        'models',ARRAY(SELECT model FROM routes WHERE group_id=g.id ORDER BY model))
        FROM memberships m JOIN groups g ON g.id=m.group_id JOIN channels c ON c.group_id=g.id
        WHERE m.user_id=$1 ORDER BY g.sort_order,g.id",
        )
        .bind(user)
        .fetch_all(&self.ordinary)
        .await?)
    }
    pub async fn platform_quotas(&self, user: i64) -> Result<Vec<Value>> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('platform',p.name,'period',l.dimension,
        'ceiling',l.ceiling::text,'used',coalesce(w.used,0)::text,'held',coalesce(w.held,0)::text,'ends_at',w.ends_at)
        FROM platforms p JOIN hard_limits l ON l.scope_kind='platform' AND l.scope_id=p.id
        LEFT JOIN quota_windows w ON w.generation=l.id AND w.scope_kind=l.scope_kind AND w.scope_id=p.id
           AND w.starts_at<=now() AND now()<w.ends_at
        WHERE EXISTS(SELECT FROM memberships m JOIN channels c USING(group_id) WHERE m.user_id=$1 AND c.platform=p.name)
        ORDER BY p.name,l.dimension").bind(user).fetch_all(&self.ordinary).await?)
    }
    pub async fn subscription_summary(&self, user: i64) -> Result<Vec<Value>> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('dimension',w.dimension,'plans',count(*),
        'ceiling',sum(w.ceiling)::text,'used',sum(w.used)::text,'held',sum(w.held)::text)
        FROM subscriptions s JOIN quota_windows w ON w.scope_kind='subscription' AND w.scope_id=s.id
        WHERE s.user_id=$1 AND s.revoked_at IS NULL AND s.valid_until>now() AND w.starts_at<=now() AND w.ends_at>now()
        GROUP BY w.dimension ORDER BY w.dimension").bind(user).fetch_all(&self.ordinary).await?)
    }
    pub async fn subscription_detail(&self, plan: i64) -> Result<Value> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',s.id::text,'user_id',s.user_id::text,'group_id',s.group_id::text,
        'revision',s.revision::text,'valid_until',s.valid_until,'revoked',s.revoked_at IS NOT NULL,'timezone',s.timezone,
        'windows',ARRAY(SELECT jsonb_build_object('dimension',dimension,'from',starts_at,'to',ends_at,'limit',ceiling::text,
            'used',used::text,'held',held::text) FROM quota_windows
            WHERE scope_kind='subscription' AND scope_id=s.id AND starts_at<=now() AND ends_at>now() ORDER BY dimension))
        FROM subscriptions s WHERE id=$1").bind(plan).fetch_one(&self.ordinary).await?)
    }
    pub async fn management_usage(
        &self,
        user: Option<i64>,
        before: Option<i64>,
    ) -> Result<Vec<Value>> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',id::text,'user_id',user_id::text,'model',model,'state',state,
        'amount',amount::text,'dimension',dimension,'units',units,'created_at',created_at)
        FROM calls WHERE ($1::bigint IS NULL OR user_id=$1) AND ($2::bigint IS NULL OR id<$2)
        ORDER BY id DESC LIMIT 50").bind(user).bind(before).fetch_all(&self.ordinary).await?)
    }
    pub async fn edit_group(
        &self,
        cmd: Command,
        actor: i64,
        expected: i64,
        name: Option<String>,
        sort: Option<i32>,
    ) -> Result<()> {
        let mut w = self.begin_admin(cmd, actor).await?;
        if w.fresh {
            sqlx::query("UPDATE groups SET name=coalesce($3,name),sort_order=coalesce($4,sort_order),revision=revision+1
            WHERE id=$1 AND revision=$2 RETURNING id")
          .bind(w.id).bind(expected).bind(name).bind(sort).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(())
    }
    pub async fn delete_group(&self, cmd: Command, actor: i64, expected: i64) -> Result<()> {
        let mut w = self.begin_admin(cmd, actor).await?;
        if w.fresh {
            sqlx::query("SELECT 1 FROM groups WHERE id=$1 AND revision=$2 FOR UPDATE")
                .bind(w.id)
                .bind(expected)
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Stale)?;
            // Foreign keys reject groups with dependencies. Never cascade historical grants or prices.
            for stmt in [
                "DELETE FROM routes WHERE group_id=$1",
                "DELETE FROM channels WHERE group_id=$1",
                "DELETE FROM memberships WHERE group_id=$1",
                "DELETE FROM groups WHERE id=$1",
            ] {
                sqlx::query(stmt).bind(w.id).execute(&mut *w.tx).await?;
            }
        }
        w.commit().await?;
        Ok(())
    }
    pub async fn clear_transient(&self, cmd: Command, actor: i64, expected: i64) -> Result<()> {
        let mut w = self.begin_admin(cmd, actor).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE accounts SET revision=revision+1 WHERE id=$1 AND revision=$2 RETURNING id",
            )
            .bind(w.id)
            .bind(expected)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Stale)?;
            sqlx::query("DELETE FROM model_pauses WHERE account_id=$1 AND reason='unavailable'")
                .bind(w.id)
                .execute(&mut *w.tx)
                .await?;
            // The health worker must still establish identity. Never fabricate a successful check.
            sqlx::query(
                "UPDATE account_authorizations SET next_check=now()
            WHERE account_id=$1 AND health<>'healthy' AND leased_until IS NULL",
            )
            .bind(w.id)
            .execute(&mut *w.tx)
            .await?;
        }
        w.commit().await?;
        Ok(())
    }
}
