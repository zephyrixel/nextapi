use super::*;
use gateway::chat::{Finish, Invocation, Proof, Usage};
use jobs::Image;
use runs::Admission;

pub struct Batch<'a> {
    pub alias: &'a str,
    pub provider: &'a str,
    pub protocol: &'a str,
    pub upstream: &'a str,
    pub count: u8,
    pub sealed: Vec<u8>,
}
#[derive(sqlx::FromRow)]
pub struct Pending {
    pub id: i64,
    pub batch_id: i64,
    pub account: i64,
    pub provider: String,
    pub alias: String,
    pub upstream: String,
    pub sealed: Vec<u8>,
    pub protocol: String,
}

impl PgStore {
    pub async fn enqueue_batch(
        &self,
        cmd: Command,
        mut inv: Invocation,
        batch: Batch<'_>,
    ) -> Result<i64> {
        let mut w = self.begin(cmd).await?;
        if !w.fresh {
            Image::load(&mut w.tx, &inv, w.id, false).await?;
            return w.commit().await;
        }
        let mut catalog = self
            .catalog_for(
                inv.group.get(),
                batch.alias,
                None,
                ::ledger::Dimension::ImageCount,
            )
            .await?;
        if catalog
            .basis_name
            .as_deref()
            .is_some_and(|name| name != batch.upstream)
        {
            return Err(Error::Denied);
        }
        catalog.require_provider(batch.provider);
        self.personalize(&mut catalog, &inv, None, None).await?;
        let mut plan = catalog.into_plan(inv.clone(), false, 1, None)?;
        for n in 0..batch.count {
            inv.id = if n == 0 {
                w.id
            } else {
                sqlx::query_scalar::<_, i64>("SELECT nextval('entity_id')")
                    .fetch_one(&mut *w.tx)
                    .await?
            }
            .try_into()?;
            if !plan.set_image_id(inv.id) {
                return Err(Error::Denied);
            }
            let Admission::Granted(lease, _) = Self::stage(&mut w.tx, &plan, None, None).await?
            else {
                return Err(Error::Rate);
            };
            let result=sqlx::query("WITH expiry AS (
                UPDATE calls SET expires_at=clock_timestamp()+interval '10 minutes' WHERE id=$1 RETURNING expires_at
            ) INSERT INTO image_jobs(call_id,batch_id,owner_id,grant_id,group_id,account_id,platform,expires_at,retain_until,provider,upstream,authorization_generation,sealed,storage_profile,binding_id,protocol)
              SELECT $1,$2,$3,$4,$5,$6,$11,e.expires_at,now()+make_interval(hours=>s.retention_hours),$7,$8,$9,$10,s.id,(SELECT binding_id FROM account_authorizations WHERE account_id=capacity_owner($6) AND generation=$9),$12
              FROM expiry e CROSS JOIN image_stores s WHERE s.active
              AND (SELECT count(*) FROM image_jobs WHERE owner_id=$3 AND state IN ('queued','sending'))<16
              AND (SELECT count(*) FROM image_jobs WHERE capacity_owner(account_id)=capacity_owner($6) AND state IN ('queued','sending'))<64")
              .bind(inv.id.get()).bind(w.id).bind(inv.user.get()).bind(inv.grant.get()).bind(inv.group.get()).bind(lease.account.get())
              .bind(batch.provider).bind(batch.upstream).bind(plan.authorization(lease.account)).bind(&batch.sealed).bind(plan.route().platform.as_str()).bind(batch.protocol).execute(&mut *w.tx).await?;
            if result.rows_affected() != 1 {
                return Err(Error::Rate);
            }
            slots::release(&mut w.tx, lease, false).await?;
        }
        w.commit().await
    }

    pub async fn claim_image(&self) -> Result<Option<Pending>> {
        let mut tx = self.ordinary.begin().await?;
        let Some(job)=sqlx::query_as::<_,Pending>("SELECT j.call_id id,j.batch_id,j.account_id account,j.provider,c.model alias,j.upstream,j.sealed,coalesce(j.protocol,'images') protocol
            FROM image_jobs j JOIN calls c ON c.id=j.call_id
            WHERE j.provider IS NOT NULL AND j.state='queued' AND c.state='running' AND j.expires_at>clock_timestamp()
            AND NOT EXISTS(SELECT FROM image_jobs s WHERE capacity_owner(s.account_id)=capacity_owner(j.account_id) AND s.state='sending')
            ORDER BY j.call_id LIMIT 1 FOR UPDATE OF c SKIP LOCKED")
            .fetch_optional(&mut *tx).await? else{return Ok(None)};
        sqlx::query("SELECT 1 FROM accounts WHERE id=capacity_owner($1) FOR NO KEY UPDATE")
            .bind(job.account)
            .fetch_one(&mut *tx)
            .await?;
        let sent=sqlx::query("WITH dispatch AS (
            UPDATE image_jobs SET state='sending',sealed=NULL,expires_at=clock_timestamp()+interval '150 seconds'
            WHERE call_id=$1 AND state='queued' AND expires_at>clock_timestamp()
              AND NOT EXISTS(SELECT FROM image_jobs WHERE capacity_owner(account_id)=capacity_owner($2) AND state='sending')
            RETURNING expires_at
        ) UPDATE calls SET expires_at=dispatch.expires_at FROM dispatch WHERE id=$1")
            .bind(job.id).bind(job.account).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok((sent.rows_affected() == 1).then_some(job))
    }

    pub async fn image_material(
        &self,
        job: &Pending,
    ) -> Result<(i64, Vec<u8>, monitor::Egress, serde_json::Value)> {
        let (root,sealed,proxy,groups,headers)=sqlx::query_as("SELECT h.account_id,h.sealed,owner.proxy_name,ARRAY(SELECT group_id FROM account_groups WHERE account_id=j.account_id),owner.header_overrides
            FROM image_jobs j JOIN calls c ON c.id=j.call_id JOIN quotes q ON q.id=c.id
            JOIN grants k ON k.id=j.grant_id AND k.user_id=j.owner_id AND k.group_id=j.group_id AND k.revision=q.grant_revision
            JOIN users u ON u.id=j.owner_id AND u.enabled
            JOIN groups g ON g.id=j.group_id AND g.revision=q.revision
            JOIN accounts owner ON owner.id=j.account_id
            JOIN inference_routes r ON r.id=j.account_id AND r.group_id=j.group_id AND r.model=c.model
            JOIN account_authorizations h ON h.account_id=coalesce(owner.parent_id,owner.id) AND h.binding_id=j.binding_id AND h.provider=j.provider
            JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
            WHERE j.call_id=$1 AND j.state='sending' AND j.expires_at>clock_timestamp()+interval '120 seconds'
                AND k.active AND (k.expires_at IS NULL OR k.expires_at>clock_timestamp()) AND c.state='running'
                AND owner.cost_multiplier*10000<=q.price_factor*(10000-g.min_margin_bps-g.buffer_bps)")
            .bind(job.id).fetch_one(&self.ordinary).await?;
        Ok((root, sealed, monitor::Egress { proxy, groups }, headers))
    }

    pub async fn publish_image(
        &self,
        id: i64,
        result: std::result::Result<Vec<u8>, Proof>,
    ) -> Result<()> {
        let mut tx = self.settlement.begin().await?;
        let root = finish::Root::lock(&mut tx, id).await?;
        let (state, output, proof, cause) = match result {
            Ok(bytes) => (
                "completed",
                Some(bytes),
                Proof::Complete(Usage {
                    total: 1,
                    input: None,
                    cache_written: None,
                    cached_input: None,
                    tier: None,
                }),
                "image_produced",
            ),
            Err(Proof::Unknown) => ("review", None, Proof::Unknown, "image_uncertain"),
            Err(proof @ (Proof::NotSent | Proof::Rejected)) => {
                ("failed", None, proof, "image_rejected")
            }
            _ => return Err(Error::Invalid),
        };
        sqlx::query("UPDATE image_jobs SET state=$2,output=$3,expires_at=now(),retain_until=CASE WHEN platform='gemini' THEN now()+make_interval(hours=>(SELECT retention_hours FROM image_stores WHERE id=storage_profile)) ELSE retain_until END WHERE call_id=$1 AND state='sending' AND expires_at>clock_timestamp() RETURNING call_id")
            .bind(id).bind(state).bind(output).fetch_optional(&mut *tx).await?.ok_or(Error::Stale)?;
        finish::apply(
            &mut tx,
            &root,
            Finish {
                lease: root.lease(id)?,
                proof,
                cause,
            },
            false,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
pub struct ImageEntry {
    pub call_id: i64,
    pub batch_id: i64,
    pub grant_id: i64,
    pub state: String,
    pub retain_until: Time,
    pub model: String,
}

#[derive(sqlx::FromRow)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub retention_hours: i32,
    pub active: bool,
    pub objects: i64,
}

impl PgStore {
    pub async fn batch(
        &self,
        inv: &Invocation,
        batch: i64,
        action: jobs::ImageAction,
    ) -> Result<Vec<Image>> {
        use jobs::ImageAction;
        let mut tx = self.ordinary.begin().await?;
        let ids:Vec<i64>=sqlx::query_scalar("SELECT j.call_id FROM image_jobs j JOIN calls c ON c.id=j.call_id
            WHERE j.batch_id=$1 AND j.owner_id=$2 AND j.grant_id=$3 AND j.group_id=$4 AND j.retain_until>clock_timestamp()
            ORDER BY j.call_id FOR UPDATE OF c")
            .bind(batch).bind(inv.user.get()).bind(inv.grant.get()).bind(inv.group.get()).fetch_all(&mut *tx).await?;
        if ids.is_empty() {
            return Err(Error::Missing);
        }
        let mut items = Vec::with_capacity(ids.len());
        for job in ids {
            let item =
                Image::load(&mut tx, inv, job, matches!(action, ImageAction::Content)).await?;
            if matches!(action, ImageAction::Cancel) && item.state == "queued"
                || matches!(action, ImageAction::Delete) && item.state == "completed"
            {
                items.push(Image::act(&mut tx, inv, job, action).await?)
            } else {
                items.push(item)
            }
        }
        tx.commit().await.map_err(|_| Error::CommitUnknown)?;
        Ok(items)
    }

    pub async fn owned_grant(
        &self,
        user: i64,
        grant: i64,
        ip: std::net::IpAddr,
    ) -> Result<Invocation> {
        let (id, group, revision): (i64, i64, i64) = sqlx::query_as(
            "SELECT nextval('entity_id'),k.group_id,k.revision
            FROM grants g JOIN LATERAL active_grant(g.digest,$3::text::inet) k ON g.id=k.id
            WHERE g.user_id=$1 AND g.id=$2",
        )
        .bind(user)
        .bind(grant)
        .bind(ip.to_canonical().to_string())
        .fetch_one(&self.ordinary)
        .await?;
        Ok(Invocation {
            id: id.try_into()?,
            user: user.try_into()?,
            group: group.try_into()?,
            grant: grant.try_into()?,
            dedicated: false,
            revision,
        })
    }

    pub async fn images(
        &self,
        user: i64,
        ip: std::net::IpAddr,
        batch: Option<i64>,
    ) -> Result<Vec<ImageEntry>> {
        Ok(sqlx::query_as("SELECT j.call_id,j.batch_id,j.grant_id,j.state,j.retain_until,c.model
            FROM image_jobs j JOIN grants g ON g.id=j.grant_id AND g.user_id=j.owner_id AND g.group_id=j.group_id
              JOIN LATERAL active_grant(g.digest,$2::text::inet) k ON g.id=k.id
              JOIN calls c ON c.id=j.call_id AND (c.user_id,c.grant_id,c.group_id)=(j.owner_id,j.grant_id,j.group_id)
              JOIN attempts t ON t.call_id=c.id AND t.ordinal=c.generation AND t.account_id=j.account_id
              JOIN account_groups ag ON ag.account_id=j.account_id AND ag.group_id=j.group_id
              JOIN accounts a ON a.id=ag.account_id AND a.platform=j.platform
              JOIN channels ch ON ch.group_id=ag.group_id AND ch.platform=j.platform
            WHERE j.owner_id=$1 AND j.retain_until>now() AND ($3::bigint IS NULL OR j.batch_id=$3)
            ORDER BY j.call_id DESC LIMIT 100")
            .bind(user).bind(ip.to_canonical().to_string()).bind(batch).fetch_all(&self.ordinary).await?)
    }

    pub async fn image_stores(&self) -> Result<Vec<Profile>> {
        Ok(sqlx::query_as("SELECT s.*,(SELECT count(*) FROM image_jobs j WHERE j.storage_profile=s.id AND j.state IN ('completed','sending','queued')) objects
            FROM image_stores s WHERE retired_at IS NULL ORDER BY id").fetch_all(&self.ordinary).await?)
    }

    pub async fn activate_store(
        &self,
        cmd: Command,
        revision: i64,
        name: &str,
        hours: i32,
    ) -> Result<i64> {
        let mut w = self.begin_admin(cmd, revision).await?;
        if w.fresh {
            sqlx::query("LOCK TABLE image_stores IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *w.tx)
                .await?;
            sqlx::query("UPDATE image_stores SET active=false WHERE active")
                .execute(&mut *w.tx)
                .await?;
            if w.command.target.is_some() {
                sqlx::query("UPDATE image_stores SET active=true WHERE id=$1 AND retired_at IS NULL RETURNING id")
                    .bind(w.id)
                    .fetch_one(&mut *w.tx)
                    .await?;
            } else {
                sqlx::query("INSERT INTO image_stores(id,name,retention_hours,active) VALUES($1,$2,$3,true)")
                    .bind(w.id).bind(name).bind(hours).execute(&mut *w.tx).await?;
            }
        }
        w.commit().await
    }

    pub async fn retire_store(&self, cmd: Command, revision: i64) -> Result<()> {
        let mut w = self.begin_admin(cmd, revision).await?;
        if w.fresh {
            sqlx::query("LOCK TABLE image_stores IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *w.tx)
                .await?;
            sqlx::query("UPDATE image_stores SET retired_at=clock_timestamp() WHERE id=$1 AND NOT active AND retired_at IS NULL
                AND NOT EXISTS(SELECT FROM image_jobs WHERE storage_profile=$1 AND state IN ('completed','queued','sending','review'))
                RETURNING id").bind(w.id).fetch_optional(&mut *w.tx).await?.ok_or(Error::Conflict)?;
        }
        w.commit().await?;
        Ok(())
    }

    pub async fn test_store(&self) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("CREATE TEMP TABLE image_probe(data bytea) ON COMMIT DROP")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO image_probe SELECT convert_to(name,'UTF8') FROM image_stores WHERE active",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("SELECT 1 FROM image_probe p JOIN image_stores s ON p.data=convert_to(s.name,'UTF8') WHERE s.active").fetch_one(&mut *tx).await?;
        tx.rollback().await?;
        Ok(())
    }
}
