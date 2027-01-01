use super::*;
use core_types::CallId;
use gateway::chat::Invocation;
use gateway::{
    MediaJobs,
    media::{Failure, ImageAction, ImageBatch, ImageClaim, ImageQueue, ImageSource, InvalidBatch},
};
use jobs::Image;
use runs::{Staged, stage};

impl From<InvalidBatch> for Error {
    fn from(_: InvalidBatch) -> Self {
        Self::Denied
    }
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

impl PgMediaJobs {
    pub async fn image_material(
        &self,
        job: &Pending,
    ) -> Result<(i64, Vec<u8>, monitor::Egress, serde_json::Value)> {
        let (root, sealed, proxy, groups, headers, cost, factor, margin): (_, _, _, _, _, String, Option<String>, i32)=sqlx::query_as("SELECT h.account_id,h.sealed,owner.proxy_name,ARRAY(SELECT group_id FROM account_groups WHERE account_id=j.account_id),owner.header_overrides,owner.cost_multiplier::text,q.price_factor::text,g.min_margin_bps+g.buffer_bps
            FROM image_jobs j JOIN calls c ON c.id=j.call_id JOIN quotes q ON q.id=c.id
            JOIN grants k ON k.id=j.grant_id AND k.user_id=j.owner_id AND k.group_id=j.group_id AND k.revision=q.grant_revision
            JOIN users u ON u.id=j.owner_id AND u.enabled
            JOIN groups g ON g.id=j.group_id AND g.revision=q.revision
            JOIN accounts owner ON owner.id=j.account_id
            JOIN inference_routes r ON r.id=j.account_id AND r.group_id=j.group_id AND r.model=c.model
            JOIN account_authorizations h ON h.account_id=coalesce(owner.parent_id,owner.id) AND h.binding_id=j.binding_id AND h.provider=j.provider
            JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
            WHERE j.call_id=$1 AND j.state='sending' AND j.expires_at>clock_timestamp()+interval '120 seconds'
                AND k.active AND (k.expires_at IS NULL OR k.expires_at>clock_timestamp()) AND c.state='running'")
            .bind(job.id).fetch_one(&self.ordinary).await?;
        if !catalog::supports_margin(&cost, factor.as_deref(), margin)? {
            return Err(Error::Stale);
        }
        Ok((root, sealed, monitor::Egress { proxy, groups }, headers))
    }
    pub async fn enqueue(
        &self,
        meta: application::write::WriteMeta,
        mut inv: Invocation,
        batch: ImageBatch<'_>,
    ) -> Result<i64> {
        MediaJobs::validate_batch(&batch)?;
        let target = batch.external().then_some(inv.id.get());
        let cmd = Command::invocation(meta, &inv, "generate_image", target);
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if !w.fresh {
            Image::load(&mut w.tx, &inv, w.id, false).await?;
            return Ok(w.commit_intent(&self.ordinary).await?.0);
        }
        let mut catalog = catalog::catalog_for(
            &mut *w.tx,
            inv.group,
            batch.alias,
            None,
            gateway::meter::spec(gateway::meter::CallOperation::Image),
        )
        .await?;
        match &batch.source {
            ImageSource::Provider {
                provider, upstream, ..
            } => {
                catalog
                    .require_model_provider(provider, upstream)
                    .map_err(|_| Error::Denied)?;
                let context =
                    catalog::selection_context(&mut *w.tx, &catalog.route.model, &inv, None, None)
                        .await?;
                catalog
                    .personalize(context, false)
                    .map_err(|_| Error::Denied)?;
            }
            ImageSource::Local
                if !matches!(
                    catalog.route.platform,
                    gateway::chat::Platform::Simulated | gateway::chat::Platform::Compatible
                ) =>
            {
                return Err(Error::Denied);
            }
            ImageSource::Local => {}
        }
        let mut plan = catalog
            .into_plan(inv.clone(), false, 1, None)
            .map_err(|_| Error::Denied)?;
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
            let Staged::Ready(lease, _) = stage(&mut w.tx, plan.attempt(None), None).await? else {
                return Err(Error::Rate);
            };
            let result=match &batch.source {
                ImageSource::Local=>sqlx::query("INSERT INTO image_jobs(call_id,batch_id,owner_id,grant_id,group_id,account_id,platform,expires_at,retain_until)
                SELECT $1,$1,$2,$3,$4,$5,$6,clock_timestamp()+interval '2 seconds',clock_timestamp()+interval '1 day'
                WHERE (SELECT count(*) FROM image_jobs WHERE owner_id=$2 AND state='queued')
                    < (SELECT ceiling FROM capacity WHERE kind='user' AND resource_id=$2)
                AND (SELECT count(*) FROM image_jobs WHERE capacity_owner(account_id)=capacity_owner($5) AND state='queued')
                    < (SELECT ceiling FROM capacity WHERE kind='account' AND resource_id=capacity_owner($5))")
                .bind(w.id).bind(inv.user.get()).bind(inv.grant.get()).bind(inv.group.get()).bind(lease.account.get()).bind(plan.route().platform.as_str())
                .execute(&mut *w.tx).await?,
                ImageSource::Provider{provider,protocol,upstream,sealed}=>sqlx::query("WITH expiry AS (
                UPDATE calls SET expires_at=clock_timestamp()+interval '10 minutes' WHERE id=$1 RETURNING expires_at
            ) INSERT INTO image_jobs(call_id,batch_id,owner_id,grant_id,group_id,account_id,platform,expires_at,retain_until,provider,upstream,authorization_generation,sealed,storage_profile,binding_id,protocol)
              SELECT $1,$2,$3,$4,$5,$6,$11,e.expires_at,now()+make_interval(hours=>s.retention_hours),$7,$8,$9,$10,s.id,(SELECT binding_id FROM account_authorizations WHERE account_id=capacity_owner($6) AND generation=$9),$12
              FROM expiry e CROSS JOIN image_stores s WHERE s.active
              AND (SELECT count(*) FROM image_jobs WHERE owner_id=$3 AND state IN ('queued','sending'))<16
              AND (SELECT count(*) FROM image_jobs WHERE capacity_owner(account_id)=capacity_owner($6) AND state IN ('queued','sending'))<64")
              .bind(inv.id.get()).bind(w.id).bind(inv.user.get()).bind(inv.grant.get()).bind(inv.group.get()).bind(lease.account.get())
              .bind(provider).bind(upstream).bind(plan.authorization(lease.account)).bind(sealed).bind(plan.route().platform.as_str()).bind(protocol).execute(&mut *w.tx).await?,
            };
            if result.rows_affected() != 1 {
                return Err(Error::Rate);
            }
            slots::release(&mut w.tx, lease, false).await?;
        }
        Ok(w.commit_intent(&self.ordinary).await?.0)
    }
}

impl ImageQueue for PgMediaJobs {
    type Error = Error;
    type Image = Pending;

    async fn claim_image(&self) -> Result<Option<(CallId, Pending)>> {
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
        tx.commit().await.map_err(|_| Error::CommitUnknown)?;
        Ok((sent.rows_affected() == 1).then_some((job.id.try_into()?, job)))
    }

    async fn submitted_batch(&self, call: CallId, remote: &str) -> Result<()> {
        batch::bind(&self.ordinary, call, remote).await
    }

    async fn publish_image(
        &self,
        claim: ImageClaim,
        result: std::result::Result<Vec<u8>, Failure>,
    ) -> Result<()> {
        let mut tx = self.settlement.begin().await?;
        let id = match claim {
            ImageClaim::Sending(call) | ImageClaim::Poll { call, .. } => call.get(),
        };
        let root = finish::Root::lock(&mut tx, id).await?;
        let until = match claim {
            ImageClaim::Sending(_) => None,
            ImageClaim::Poll { until, .. } => Some(batch::time(until)?),
        };
        let poll: Option<Time> = sqlx::query_scalar(
            "SELECT next_poll FROM batch_files WHERE call_id=$1 AND next_poll IS NOT NULL FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        if poll != until {
            return Err(Error::Stale);
        }
        let plan = MediaJobs::image_result(root.lease, result);
        sqlx::query("UPDATE image_jobs SET state=$2,output=$3,expires_at=now(),retain_until=CASE WHEN platform='gemini' THEN now()+make_interval(hours=>(SELECT retention_hours FROM image_stores WHERE id=storage_profile)) ELSE retain_until END WHERE call_id=$1 AND state='sending' AND expires_at>clock_timestamp() AND ($4::timestamptz IS NULL OR $4>clock_timestamp()) RETURNING call_id")
            .bind(id).bind(plan.state.name()).bind(plan.output).bind(until).fetch_optional(&mut *tx).await?.ok_or(Error::Stale)?;
        self.commit_media(tx, &root, plan.finish).await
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

impl PgMediaJobs {
    pub async fn batch(
        &self,
        inv: &Invocation,
        batch: i64,
        action: ImageAction,
    ) -> Result<Vec<Image>> {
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
            items.push(Image::act(&mut tx, inv, job, action, true).await?);
        }
        tx.commit().await.map_err(|_| Error::CommitUnknown)?;
        Ok(items)
    }
}

impl PgMediaJobs {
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

    pub async fn activate_store(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        target: Option<i64>,
        name: &str,
        hours: i32,
    ) -> Result<i64> {
        let cmd = Command::by(meta, actor, "image_store", target);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("LOCK TABLE image_stores IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *w.tx)
                .await?;
            sqlx::query("UPDATE image_stores SET active=false WHERE active")
                .execute(&mut *w.tx)
                .await?;
            if target.is_some() {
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

    pub async fn retire_store(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        store: i64,
    ) -> Result<()> {
        let cmd = Command::by(meta, actor, "retire_store", Some(store));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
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
