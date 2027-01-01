use super::*;
use application::proxies::Quality;
use pool::resources::proxies::Route;

#[derive(sqlx::FromRow)]
struct RouteRow {
    pub id: i64,
    pub revision: i64,
    pub name: String,
    pub transport: String,
    pub fallback: Option<String>,
    pub expires_at: Option<Time>,
}
impl TryFrom<RouteRow> for Route {
    type Error = Error;

    fn try_from(row: RouteRow) -> Result<Self> {
        Ok(Self {
            id: row.id,
            revision: row.revision,
            name: row.name,
            transport: row.transport,
            fallback: row.fallback,
            expires_at: row.expires_at.map(|at| {
                core_types::InstantUtc::from_micros(at.timestamp_micros()).map_err(|_| Error::Invalid)
            }).transpose()?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct QualityRow {
    name: String,
    samples: i64,
    succeeded: i64,
    p95: Option<i32>,
    linked: Vec<i64>,
}

/// Outbound requests can resolve one named route without listing the inventory.
///
/// ```compile_fail,E0599
/// async fn list(routes: &storage::ProxyRoutes) {
///     routes.proxy_routes().await.unwrap();
/// }
/// ```
#[derive(Clone)]
pub struct ProxyRoutes {
    pub(super) ordinary: PgPool,
}

impl ProxyRoutes {
    pub async fn proxy_route(&self, name: &str) -> Result<Route> {
        sqlx::query_as::<_, RouteRow>("SELECT * FROM proxy_routes WHERE name=$1")
            .bind(name)
            .fetch_one(&self.ordinary)
            .await?.try_into()
    }
}

#[derive(Clone)]
pub struct PgResourceInventory {
    pub(super) ordinary: PgPool,
}

impl PgResourceInventory {
    pub async fn proxy_routes(&self) -> Result<Vec<Route>> {
        sqlx::query_as::<_, RouteRow>("SELECT * FROM proxy_routes ORDER BY id")
            .fetch_all(&self.ordinary)
            .await?.into_iter().map(Route::try_from).collect()
    }

    pub async fn proxy_groups(&self, accounts: &control::AccountSelection) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT group_id FROM account_groups WHERE account_id=ANY($1)",
        )
        .bind(&accounts.ids)
        .fetch_all(&self.ordinary)
        .await?)
    }

    pub async fn proxy_quality(&self, names: &[String]) -> Result<Vec<Quality>> {
        Ok(sqlx::query_as::<_, QualityRow>("SELECT p.name,count(s.id) samples,count(s.id) FILTER(WHERE s.status='healthy') succeeded,
            percentile_disc(0.95) WITHIN GROUP(ORDER BY duration_ms) p95,
            ARRAY(SELECT id FROM accounts WHERE proxy_name=p.name ORDER BY id) linked
            FROM unnest($1::text[]) p(name) LEFT JOIN probe_samples s ON s.proxy_name=p.name AND s.sampled_at>now()-interval '24 hours'
            GROUP BY p.name ORDER BY p.name").bind(names).fetch_all(&self.ordinary).await?
            .into_iter().map(|row| Quality {
                name: row.name, samples: row.samples, succeeded: row.succeeded, p95: row.p95, linked: row.linked,
            }).collect())
    }
}

#[derive(Clone)]
pub struct PgProxies {
    pub(super) ordinary: PgPool,
}

impl PgProxies {
    pub async fn save_proxy(
        &self,
        write: AuthenticatedWrite,
        route: Route,
        allowed: &[i64],
    ) -> Result<()> {
        let target = Some(route.id).filter(|id| *id != 0);
        let cmd = Command::authenticated(write, "save_proxy", target);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let expires_at = route.expires_at.map(|at| Time::from_timestamp_micros(at.as_micros()).ok_or(Error::Invalid)).transpose()?;
            sqlx::query("LOCK TABLE proxy_routes IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *w.tx)
                .await?;
            if target.is_none() {
                sqlx::query("INSERT INTO proxy_routes(id,name,transport,fallback,expires_at) VALUES($1,$2,$3,$4,$5)")
                 .bind(w.id).bind(route.name).bind(route.transport).bind(route.fallback).bind(expires_at).execute(&mut *w.tx).await?;
            } else {
                sqlx::query("UPDATE proxy_routes SET transport=$3,fallback=$4,expires_at=$5,revision=revision+1
                    WHERE id=$1 AND name=$2 AND revision=$6 AND NOT EXISTS(
                    SELECT FROM accounts a JOIN account_groups g ON g.account_id=a.id WHERE a.proxy_name=$2 AND g.group_id<>ALL($7)) RETURNING id")
                    .bind(w.id).bind(route.name).bind(route.transport).bind(route.fallback).bind(expires_at).bind(route.revision)
                    .bind(allowed).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            }
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn delete_proxy(
        &self,
        write: AuthenticatedWrite,
        proxy: i64,
        rev: i64,
    ) -> Result<()> {
        let cmd = Command::authenticated(write, "remove_proxy", Some(proxy));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("DELETE FROM proxy_routes p WHERE id=$1 AND revision=$2 AND NOT EXISTS(SELECT FROM accounts WHERE proxy_name=p.name) RETURNING id")
             .bind(w.id).bind(rev).fetch_optional(&mut *w.tx).await?.ok_or(Error::Conflict)?;
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn clear_limit(
        &self,
        write: AuthenticatedWrite,
        limit: i64,
        model: String,
    ) -> Result<()> {
        let cmd = Command::authenticated(write, "clear_limit", Some(limit));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("DELETE FROM model_pauses WHERE account_id=$1 AND model=$2 AND reason='limited' RETURNING account_id")
                .bind(w.id).bind(model).fetch_optional(&mut *w.tx).await?.ok_or(Error::Denied)?;
        }
        w.commit().await?;
        Ok(())
    }
}

impl application::proxies::Inventory for PgResourceInventory {
    async fn routes(&self) -> std::result::Result<Vec<Route>, application::write::Failure> {
        Ok(self.proxy_routes().await?)
    }

    async fn quality(&self, names: &[String]) -> std::result::Result<Vec<Quality>, application::write::Failure> {
        Ok(self.proxy_quality(names).await?)
    }
}

impl application::proxies::Commands for PgProxies {
    async fn save(&self, write: AuthenticatedWrite, route: Route, allowed: &[i64]) -> std::result::Result<(), application::write::Failure> {
        Ok(self.save_proxy(write, route, allowed).await?)
    }

    async fn delete(&self, write: AuthenticatedWrite, proxy: i64, revision: i64) -> std::result::Result<(), application::write::Failure> {
        Ok(self.delete_proxy(write, proxy, revision).await?)
    }
}

impl application::proxies::ModelLimits for PgProxies {
    async fn clear(&self, write: AuthenticatedWrite, account: i64, model: String) -> std::result::Result<(), application::write::Failure> {
        Ok(self.clear_limit(write, account, model).await?)
    }
}
