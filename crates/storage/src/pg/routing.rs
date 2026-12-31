use super::*;
use core_types::GroupId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub endpoint: String,
    pub pattern: String,
    pub prefix: bool,
    pub priority: u32,
    pub platforms: Vec<String>,
    pub rewrite: Option<String>,
}
pub fn matching<'a>(rules: &'a [Rule], model: &str, operation: &str) -> Option<&'a Rule> {
    rules
        .iter()
        .filter(|r| {
            (r.endpoint == "*" || r.endpoint == operation)
                && if r.prefix {
                    model.starts_with(&r.pattern)
                } else {
                    model == r.pattern
                }
        })
        .min_by_key(|r| {
            (
                r.prefix,
                r.endpoint == "*",
                std::cmp::Reverse(r.pattern.len()),
                r.priority,
            )
        })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    pub mixed: bool,
    pub sort_order: i32,
    pub rules: Vec<Rule>,
    /// Omission keeps the current presentation policy. An empty list restores public names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_upstream: Option<Vec<String>>,
}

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
        cmd: Command,
        revision: i64,
        group: Option<GroupId>,
        fallback: Option<String>,
    ) -> Result<i64> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE routing_defaults SET group_id=$2,fallback_model=$3,revision=revision+1 WHERE revision=$1 AND ($3::text IS NULL OR ($3<>'default' AND NOT EXISTS(SELECT FROM routes WHERE group_id=$2 AND model='default') AND EXISTS(
              SELECT FROM prices WHERE group_id=$2 AND model=$3 AND starts_at<=now() AND ends_at>now() AND dimension='total_tokens'))) RETURNING revision")
            .bind(revision).bind(group.map(GroupId::get)).bind(fallback).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
        }
        w.commit().await
    }

    pub async fn publish_routes(
        &self,
        cmd: Command,
        revision: i64,
        policy: Publication,
    ) -> Result<i64> {
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query(
                "UPDATE groups SET route_rules=$3,composite=$4,sort_order=$5,revision=revision+1
            WHERE id=$1 AND revision=$2 AND CASE WHEN $4 THEN
              NOT EXISTS(SELECT FROM routes WHERE group_id=$1 AND adapter IS NOT NULL)
            ELSE NOT EXISTS(SELECT FROM account_groups ag JOIN accounts a ON a.id=ag.account_id
              WHERE ag.group_id=$1 AND NOT channel_accepts($1,a.platform)) END RETURNING id",
            )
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
        cmd: Command,
        source: GroupId,
        revision: i64,
        name: &str,
    ) -> Result<GroupId> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_endpoint_breaks_ties_after_exact_match() {
        let make = |pat: &str, prefix, endpoint: &str, priority| Rule {
            pattern: pat.into(),
            prefix,
            endpoint: endpoint.into(),
            priority,
            platforms: vec![],
            rewrite: None,
        };
        let rules = [
            make("a", true, "chat", 1),
            make("ab", false, "*", 2),
            make("ab", false, "chat", 4),
            make("ab", false, "chat", 3),
        ];
        assert_eq!(matching(&rules, "ab", "chat").map(|v| v.priority), Some(3));
        assert_eq!(
            matching(&rules, "ab", "messages").map(|v| v.priority),
            Some(2)
        );
        assert!(matching(&rules, "abc", "messages").is_none());
    }
}
