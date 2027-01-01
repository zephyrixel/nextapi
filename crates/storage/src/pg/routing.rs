use super::*;
use application::write::WriteMeta;
use core_types::GroupId;
use pool::routes::{CheckedPublication, Compatibility};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    pub group_id: Option<String>,
    pub fallback_model: Option<String>,
}

impl PgRouting {
    pub async fn default_group(&self, user: i64) -> Result<i64> {
        sqlx::query_scalar("SELECT group_id FROM routing_defaults JOIN memberships USING(group_id) WHERE user_id=$1")
          .bind(user).fetch_optional(&self.ordinary).await?.ok_or(Error::Forbidden)
    }
}

impl PgCatalog {
    /// Only an undeclared alias may use a second, independently authorized group.
    /// Missing prices, pauses, policy denials and provider failures stay terminal.
    pub async fn declares_model(&self, group: GroupId, model: &str) -> Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT declared_model($1,$2,'total_tokens') IS NOT NULL")
                .bind(group.get())
                .bind(model)
                .fetch_one(&self.ordinary)
                .await?,
        )
    }
}

/// Routing policy is scoped to a group, even when a member has the same numeric ID.
///
/// ```compile_fail,E0308
/// async fn policy(routing: &storage::PgRouting, user: core_types::UserId) {
///     routing.group_policy(user).await.unwrap();
/// }
/// ```
#[derive(Clone)]
pub struct PgRouting {
    pub(super) ordinary: PgPool,
}

impl PgRouting {
    pub async fn routing_defaults(&self) -> Result<Value> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('revision',revision::text,'group_id',group_id::text,'fallback_model',fallback_model) FROM routing_defaults")
            .fetch_one(&self.ordinary).await?)
    }

    pub async fn group_policy(&self, group: GroupId) -> Result<Value> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('mixed',composite,'rules',route_rules,'sort_order',sort_order,'revision',revision::text,
            'display_upstream',ARRAY(SELECT model FROM routes WHERE group_id=$1 AND display_upstream ORDER BY model),
            'grants',ARRAY(SELECT jsonb_build_object('id',id::text,'label',label,'owner',user_id::text,'active',active)
             FROM grants WHERE group_id=$1 AND NOT revoked ORDER BY id)) FROM groups WHERE id=$1")
            .bind(group.get()).fetch_one(&self.ordinary).await?)
    }
}

#[derive(Clone)]
pub struct PgRoutingAdmin {
    pub(super) ordinary: PgPool,
}

impl PgRoutingAdmin {
    pub async fn set_defaults(
        &self,
        write: AuthenticatedWrite,
        revision: i64,
        group: Option<GroupId>,
        fallback: Option<String>,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "routing_defaults", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT revision FROM routing_defaults WHERE revision=$1 FOR UPDATE")
                .bind(revision)
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Stale)?;
            if let Some(model) = fallback.as_deref() {
                let (has_default, priced): (bool, bool) = sqlx::query_as(
                    "SELECT EXISTS(SELECT FROM routes WHERE group_id=$1 AND model='default'),
                            EXISTS(SELECT FROM prices WHERE group_id=$1 AND model=$2
                                   AND starts_at<=now() AND ends_at>now() AND dimension='total_tokens')",
                ).bind(group.map(GroupId::get)).bind(model).fetch_one(&mut *w.tx).await?;
                if !pool::resources::valid_fallback(model, has_default, priced) {
                    return Err(Error::Stale);
                }
            }
            sqlx::query("UPDATE routing_defaults SET group_id=$2,fallback_model=$3,revision=revision+1 WHERE revision=$1")
                .bind(revision).bind(group.map(GroupId::get)).bind(fallback).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }

    pub async fn publish_routes(
        &self,
        actor: &access::Actor,
        write: WriteMeta,
        group: i64,
        revision: i64,
        policy: CheckedPublication,
    ) -> Result<i64> {
        let cmd = Command::by(write, actor, "publish_routes", Some(group));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            // The domain chooses the compatibility rule. PostgreSQL checks it
            // against the same snapshot as the versioned update.
            let compatible = match policy.compatibility() {
                Compatibility::NoExplicitAdapters => {
                    "NOT EXISTS(SELECT FROM routes WHERE group_id=$1 AND adapter IS NOT NULL)"
                }
                Compatibility::AllAccountsSupported => {
                    "NOT EXISTS(SELECT FROM account_groups ag JOIN accounts a ON a.id=ag.account_id
                      WHERE ag.group_id=$1 AND NOT channel_accepts($1,a.platform))"
                }
            };
            let policy = policy.into_policy();
            let update = format!(
                "UPDATE groups SET route_rules=$3,composite=$4,sort_order=$5,revision=revision+1
                 WHERE id=$1 AND revision=$2 AND {compatible} RETURNING id"
            );
            sqlx::query(&update)
                .bind(w.id)
                .bind(revision)
                .bind(sqlx::types::Json(policy.rules))
                .bind(policy.mixed)
                .bind(policy.sort_order)
                .fetch_optional(&mut *w.tx)
                .await?
                .ok_or(Error::Stale)?;
            if let Some(names) = policy.display_upstream {
                sqlx::query("UPDATE routes SET display_upstream=(model=ANY($2))
                    WHERE group_id=$1 AND $2::text[] <@ ARRAY(SELECT model FROM routes WHERE group_id=$1)
                    RETURNING id")
                    .bind(w.id).bind(names).fetch_optional(&mut *w.tx).await?.ok_or(Error::Invalid)?;
            }
        }
        w.commit().await
    }

    pub async fn copy_group(
        &self,
        write: AuthenticatedWrite,
        source: GroupId,
        revision: i64,
        name: &str,
    ) -> Result<GroupId> {
        let cmd = Command::authenticated(write, "copy_group", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            // No memberships, grants, prices or upstream accounts follow a copy.
            sqlx::query("INSERT INTO groups(id,name,sort_order,min_margin_bps,buffer_bps,composite,route_rules,oauth_only,privacy_providers,antigravity_only)
                SELECT $1,$2,sort_order,min_margin_bps,buffer_bps,composite,route_rules,oauth_only,privacy_providers,antigravity_only FROM groups WHERE id=$3 AND revision=$4 FOR SHARE RETURNING id")
              .bind(w.id).bind(name).bind(source.get()).bind(revision).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            sqlx::query("INSERT INTO channels SELECT $1,platform FROM channels WHERE group_id=$2")
                .bind(w.id)
                .bind(source.get())
                .execute(&mut *w.tx)
                .await?;
            sqlx::query(
                "INSERT INTO routes(group_id,model,adapter,display_upstream) SELECT $1,model,adapter,display_upstream FROM routes WHERE group_id=$2",
            )
            .bind(w.id)
            .bind(source.get())
            .execute(&mut *w.tx)
            .await?;
        }
        Ok(w.commit().await?.try_into()?)
    }
}
