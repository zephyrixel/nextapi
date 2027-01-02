use super::*;
use gateway::chat::Invocation;
use gateway::media::jobs::Access;
use gateway::media::voices::Voice;
use sqlx::{Row as _, postgres::PgRow};

#[derive(Clone)]
pub struct PgVoices {
    pub(super) ordinary: PgPool,
    pub(super) settlement: PgPool,
}

fn read_voice(row: PgRow) -> sqlx::Result<Voice> {
    Ok(Voice {
        id: row.try_get("id")?,
        model: row.try_get("model")?,
        name: row.try_get("name")?,
        state: row.try_get("state")?,
        revision: row.try_get("revision")?,
        remote_id: row.try_get("remote_id")?,
        account_id: row.try_get("account_id")?,
        binding_id: row.try_get("binding_id")?,
    })
}

impl PgVoices {
    pub async fn voices(&self, i: &Invocation, id: Option<i64>) -> Result<Vec<Voice>> {
        Ok(sqlx::query("SELECT id,model,name,state,revision,remote_id,account_id,binding_id FROM voice_profiles
            WHERE owner_id=$1 AND grant_id=$2 AND group_id=$3 AND ($4::bigint IS NULL OR id=$4)
              AND state NOT IN ('deleted','failed') ORDER BY updated_at DESC LIMIT 100")
            .bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(id)
            .try_map(read_voice)
            .fetch_all(&self.ordinary).await?)
    }

    pub async fn create_voice(
        &self,
        meta: WriteMeta,
        i: &Invocation,
        model: &str,
        name: &str,
        provider: &str,
    ) -> Result<(i64, bool)> {
        let cmd = Command::invocation(meta, i, "create_voice", None);
        let mut w = command::begin(&self.ordinary, cmd).await?;
        let fresh = w.fresh;
        if fresh {
            production::lock_media_owner(&mut w.tx, i.user).await?;
            sqlx::query("INSERT INTO voice_profiles(id,owner_id,grant_id,group_id,account_id,binding_id,provider,model,name,state)
                SELECT $1,$2,$3,$4,r.account_id,r.binding_id,r.provider,$5,$6,'creating'
                FROM media_routes r WHERE r.group_id=$4 AND r.model=$5 AND r.provider=$7
                AND (SELECT count(*) FROM voice_profiles WHERE owner_id=$2 AND state NOT IN ('deleted','failed'))<100
                ORDER BY r.account_id LIMIT 1 RETURNING id")
                .bind(w.id).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(model).bind(name).bind(provider)
                .fetch_optional(&mut *w.tx).await?.ok_or(Error::Denied)?;
        }
        Ok((w.commit().await?, fresh))
    }
    pub async fn voice_access(&self, i: &Invocation, id: i64) -> Result<Access> {
        Ok(sqlx::query("SELECT r.owner_id,r.provider,r.sealed,r.proxy_name proxy,r.groups
            FROM voice_profiles v JOIN media_routes r USING(account_id,provider,group_id,model,binding_id)
            WHERE v.id=$1 AND v.owner_id=$2 AND v.grant_id=$3 AND v.group_id=$4
            AND v.state IN ('creating','ready','deleting','updating')")
            .bind(id).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).try_map(|row| production::access(&row)).fetch_one(&self.ordinary).await?)
    }

    pub async fn change_voice(
        &self,
        meta: WriteMeta,
        voice: i64,
        i: &Invocation,
        revision: i64,
        delete: bool,
    ) -> Result<bool> {
        let cmd = Command::invocation(
            meta,
            i,
            if delete {
                "delete_voice"
            } else {
                "rename_voice"
            },
            Some(voice),
        );
        let mut w = command::begin(&self.ordinary, cmd).await?;
        let fresh = w.fresh;
        if fresh {
            sqlx::query("UPDATE voice_profiles SET state=$6,revision=revision+1,updated_at=clock_timestamp()
                WHERE id=$1 AND owner_id=$2 AND grant_id=$3 AND group_id=$4 AND state='ready' AND revision=$5 RETURNING id")
                .bind(w.id).bind(i.user.get()).bind(i.grant.get()).bind(i.group.get()).bind(revision)
                .bind(if delete{"deleting"}else{"updating"}).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
        }
        w.commit().await?;
        Ok(fresh)
    }

    pub async fn voice_result(
        &self,
        id: i64,
        revision: i64,
        remote: Option<&str>,
        name: Option<&str>,
        outcome: &str,
    ) -> Result<()> {
        sqlx::query("UPDATE voice_profiles SET state=CASE WHEN $5='review' THEN 'review'
                WHEN $5='failed' THEN CASE WHEN state='creating' THEN 'failed' ELSE 'ready' END
                WHEN state='deleting' THEN 'deleted' ELSE 'ready' END,
            remote_id=coalesce($3,remote_id),name=CASE WHEN $5='ok' THEN coalesce($4,name) ELSE name END,
            updated_at=clock_timestamp() WHERE id=$1 AND revision=$2 AND state IN ('creating','updating','deleting') RETURNING id")
            .bind(id).bind(revision).bind(remote).bind(name).bind(outcome).fetch_one(&self.settlement).await?;
        Ok(())
    }
}
