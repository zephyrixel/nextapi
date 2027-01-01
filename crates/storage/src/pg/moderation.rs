use super::*;
use gateway::ModerationDecision;
use gateway::chat::Invocation;
use gateway::moderation::{Event, Mode, Policy, ReviewAction};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(sqlx::FromRow, Serialize, Deserialize, ToSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ModerationPolicy {
    pub group_id: String,
    pub revision: String,
    pub mode: String,
    pub detector: Option<String>,
    pub model: Option<String>,
    pub threshold: i32,
    pub sample_bps: i32,
    pub recent_turns: i32,
    pub excluded: Vec<String>,
    pub strikes: i32,
    pub ban_minutes: i32,
    pub session_minutes: i32,
    pub retention_days: i32,
    pub scan_images: bool,
    pub notify: bool,
    pub keyword_count: i32,
}

impl ModerationPolicy {
    pub fn policy(&self) -> Result<Policy> {
        Ok(Policy {
            group: self
                .group_id
                .parse::<i64>()
                .map_err(|_| Error::Invalid)?
                .try_into()?,
            mode: match self.mode.as_str() {
                "off" => Mode::Off,
                "block" => Mode::Block,
                "observe" => Mode::Observe,
                _ => return Err(Error::Invalid),
            },
            threshold: self.threshold,
            sample_bps: self.sample_bps,
            excluded: self
                .excluded
                .iter()
                .map(|id| id.parse().map_err(|_| Error::Invalid))
                .collect::<Result<_>>()?,
            scan_images: self.scan_images,
        })
    }
}

#[derive(sqlx::FromRow)]
pub struct Guard {
    #[sqlx(flatten)]
    pub policy: ModerationPolicy,
    pub sealed: Option<Vec<u8>>,
    pub blocked: bool,
    pub exempt: bool,
}
#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct ModerationEvent {
    id: String,
    group_id: String,
    user_id: String,
    grant_id: String,
    revision: String,
    call_id: String,
    kind: String,
    outcome: String,
    score: Option<i32>,
    created_at: String,
    expires_at: String,
    reversed: bool,
    session: bool,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EventFilter {
    pub group_id: String,
    pub user_id: Option<String>,
    pub outcome: Option<String>,
    pub before: Option<String>,
    pub ids: Vec<String>,
}
pub struct EventSelection {
    pub group: i64,
    pub user: Option<i64>,
    pub outcome: Option<String>,
    pub before: Option<Time>,
    pub ids: Vec<i64>,
}
pub struct Review {
    pub group: i64,
    pub events: Vec<i64>,
    pub action: ReviewAction,
    pub reason: String,
}

#[derive(Clone)]
pub struct PgModeration {
    pub(super) ordinary: PgPool,
}

impl PgModeration {
    pub async fn guard(
        &self,
        group: i64,
        user: i64,
        session: Option<&[u8]>,
    ) -> Result<Option<Guard>> {
        Ok(sqlx::query_as("SELECT p.group_id::text,p.revision::text,p.mode,p.detector,p.model,p.threshold,p.sample_bps,
           p.recent_turns,p.excluded::text[] excluded,p.strikes,p.ban_minutes,p.session_minutes,p.retention_days,
           p.scan_images,p.notify,p.keyword_count,w.sealed,
           EXISTS(SELECT FROM moderation_blocks WHERE group_id=$1 AND user_id=$2 AND until_at>now() AND NOT exempt
             AND (octet_length(scope)=0 OR scope=$3)) blocked,
           EXISTS(SELECT FROM moderation_blocks WHERE group_id=$1 AND user_id=$2 AND until_at>now() AND exempt AND scope=$3) exempt
           FROM moderation_policies p LEFT JOIN moderation_words w USING(group_id)
           WHERE p.group_id=$1 ORDER BY p.revision DESC LIMIT 1")
          .bind(group).bind(user).bind(session).fetch_optional(&self.ordinary).await?)
    }
    pub async fn checked_detector(&self, actor: i64, name: &str, ok: bool) -> Result<()> {
        sqlx::query("INSERT INTO moderation_checks(actor,detector,ok) VALUES($1,$2,$3)")
            .bind(actor)
            .bind(name)
            .bind(ok)
            .execute(&self.ordinary)
            .await?;
        Ok(())
    }
    pub async fn publish_guard(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        p: ModerationPolicy,
        excluded: Vec<i64>,
        words: Option<Vec<u8>>,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, command::MODERATION, None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("SELECT id FROM groups WHERE id=$1 FOR UPDATE")
                .bind(group)
                .fetch_one(&mut *w.tx)
                .await?;
            let current: i64 = sqlx::query_scalar(
                "SELECT coalesce(max(revision),0) FROM moderation_policies WHERE group_id=$1",
            )
            .bind(group)
            .fetch_one(&mut *w.tx)
            .await?;
            if p.revision != current.to_string() {
                return Err(Error::Stale);
            }
            if let Some(bytes) = words {
                if bytes.is_empty() {
                    sqlx::query("DELETE FROM moderation_words WHERE group_id=$1")
                        .bind(group)
                        .execute(&mut *w.tx)
                        .await?;
                } else {
                    sqlx::query("INSERT INTO moderation_words VALUES($1,$2) ON CONFLICT(group_id) DO UPDATE SET sealed=$2")
                    .bind(group).bind(bytes).execute(&mut *w.tx).await?;
                }
            }
            sqlx::query("INSERT INTO moderation_policies SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16
              WHERE NOT EXISTS(SELECT FROM unnest($9::bigint[]) s(id) WHERE NOT EXISTS
              (SELECT FROM account_groups WHERE account_id=s.id AND group_id=$1)) RETURNING revision")
              .bind(group).bind(current+1).bind(p.mode).bind(p.detector).bind(p.model).bind(p.threshold).bind(p.sample_bps)
              .bind(p.recent_turns).bind(excluded).bind(p.strikes).bind(p.ban_minutes).bind(p.session_minutes)
              .bind(p.retention_days).bind(p.scan_images).bind(p.notify).bind(p.keyword_count)
              .fetch_optional(&mut *w.tx).await?.ok_or(Error::Invalid)?;
        }
        w.commit().await
    }
    pub async fn record_decision(
        &self,
        invocation: &Invocation,
        revision: i64,
        session: Option<&[u8]>,
        fact: Event,
    ) -> Result<()> {
        let group = invocation.group.get();
        let user = invocation.user.get();
        let mut tx = self.ordinary.begin().await?;
        let blocked = fact.decision == ModerationDecision::Block;
        if blocked {
            sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
                .bind(user)
                .fetch_one(&mut *tx)
                .await?;
        }
        let event:Option<i64>=sqlx::query_scalar("INSERT INTO moderation_events(group_id,user_id,grant_id,call_id,session_hash,revision,kind,outcome,score,expires_at)
          SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,clock_timestamp()+make_interval(days=>retention_days)
          FROM moderation_policies WHERE group_id=$1 AND revision=$6 ON CONFLICT DO NOTHING RETURNING id")
          .bind(group).bind(user).bind(invocation.grant.get()).bind(invocation.id.get()).bind(session).bind(revision).bind(fact.kind).bind(fact.decision.outcome()).bind(fact.score)
          .fetch_optional(&mut *tx).await?;
        let Some(event) = event else { return Ok(()) };
        if blocked {
            sqlx::query("WITH p AS (SELECT * FROM moderation_policies WHERE group_id=$1 AND revision=$2),
              affected AS (
                SELECT $4::bytea scope,session_minutes minutes FROM p WHERE $4 IS NOT NULL AND session_minutes>0
                UNION ALL SELECT ''::bytea,ban_minutes FROM p WHERE strikes>0 AND strikes<=(
                  SELECT count(DISTINCT call_id) FROM moderation_events WHERE group_id=$1 AND user_id=$3
                    AND outcome='blocked' AND reversed_at IS NULL AND expires_at>now() AND created_at>now()-interval '24 hours'))
              INSERT INTO moderation_blocks SELECT $1,$3,scope,false,clock_timestamp()+make_interval(mins=>minutes),$5 FROM affected
              ON CONFLICT(group_id,user_id,scope) DO UPDATE SET until_at=excluded.until_at,event_id=$5,exempt=false
              WHERE NOT moderation_blocks.exempt OR moderation_blocks.until_at<=now()")
                .bind(group).bind(revision).bind(user).bind(session).bind(event).execute(&mut *tx).await?;
        }
        if blocked || fact.decision == ModerationDecision::Observe {
            sqlx::query("SELECT notify_operators('moderation',$3,format('Moderation event %s',$3::bigint)) FROM moderation_policies
                WHERE group_id=$1 AND revision=$2 AND notify").bind(group).bind(revision).bind(event).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }
    pub async fn moderation_events(&self, q: EventSelection) -> Result<Vec<ModerationEvent>> {
        Ok(sqlx::query_as("SELECT id::text,group_id::text,user_id::text,grant_id::text,revision::text,call_id::text,
            kind,outcome,score,created_at::text,expires_at::text,reversed_at IS NOT NULL reversed,session_hash IS NOT NULL session
            FROM moderation_events e WHERE group_id=$1 AND ($2::bigint IS NULL OR user_id=$2)
            AND ($3::text IS NULL OR outcome=$3) AND ($4::timestamptz IS NULL OR created_at<$4)
            AND (cardinality($5::bigint[])=0 OR id=ANY($5)) AND expires_at>now() ORDER BY e.id DESC LIMIT 100")
          .bind(q.group).bind(q.user).bind(q.outcome).bind(q.before).bind(q.ids).fetch_all(&self.ordinary).await?)
    }
    pub async fn moderate_action(&self, write: AuthenticatedWrite, review: Review) -> Result<i64> {
        let cmd = Command::authenticated(write, command::MODERATION, None);
        let Review {
            group,
            events,
            action,
            reason,
        } = review;
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if action == ReviewAction::Purge {
            sqlx::query(
                "SELECT 1 FROM users WHERE id=$1 AND (admin OR 'purge_events'=ANY(scopes))",
            )
            .bind(w.command.actor)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Forbidden)?;
        }
        if w.fresh {
            sqlx::query("SELECT id FROM users WHERE id IN (SELECT user_id FROM moderation_events WHERE group_id=$1 AND id=ANY($2))
               ORDER BY id FOR UPDATE").bind(group).bind(&events).execute(&mut *w.tx).await?;
            let rows: Vec<(i64, i64, Option<Vec<u8>>)> = sqlx::query_as(
                "SELECT id,user_id,session_hash FROM moderation_events
               WHERE group_id=$1 AND id=ANY($2) AND expires_at>now() ORDER BY id FOR UPDATE",
            )
            .bind(group)
            .bind(&events)
            .fetch_all(&mut *w.tx)
            .await?;
            if rows.len() != events.len() || rows.is_empty() {
                return Err(Error::Stale);
            }
            match action {
                ReviewAction::Purge => {
                    sqlx::query(
                        "SELECT 1 FROM moderation_blocks WHERE event_id=ANY($1) AND until_at>now()",
                    )
                    .bind(&events)
                    .fetch_optional(&mut *w.tx)
                    .await?
                    .map_or(Ok(()), |_| Err(Error::Conflict))?;
                    sqlx::query("DELETE FROM moderation_events WHERE id=ANY($1)")
                        .bind(&events)
                        .execute(&mut *w.tx)
                        .await?;
                }
                ReviewAction::Reverse | ReviewAction::Unblock | ReviewAction::Exempt(_) => {
                    for (event, user, session) in rows {
                        if let ReviewAction::Exempt(minutes) = action {
                            sqlx::query("INSERT INTO moderation_blocks VALUES($1,$2,$3,true,now()+make_interval(mins=>$4),$5)
                              ON CONFLICT(group_id,user_id,scope) DO UPDATE SET exempt=true,until_at=excluded.until_at,event_id=$5")
                              .bind(group).bind(user).bind(session.ok_or(Error::Invalid)?).bind(minutes).bind(event).execute(&mut *w.tx).await?;
                        } else {
                            if action == ReviewAction::Reverse {
                                sqlx::query("UPDATE moderation_events SET reversed_at=now() WHERE id=$1 AND outcome='blocked' AND reversed_at IS NULL RETURNING id")
                                  .bind(event).fetch_optional(&mut *w.tx).await?.ok_or(Error::Conflict)?;
                            }
                            sqlx::query("DELETE FROM moderation_blocks WHERE group_id=$1 AND user_id=$2 AND NOT exempt
                               AND ($3 OR event_id=$4 OR (octet_length(scope)=0 AND NOT EXISTS(
                                 SELECT FROM moderation_events e JOIN moderation_policies p USING(group_id,revision)
                                 WHERE e.id=moderation_blocks.event_id AND p.strikes>0 AND p.strikes<=(
                                  SELECT count(DISTINCT call_id) FROM moderation_events WHERE group_id=$1 AND user_id=$2 AND outcome='blocked'
                                    AND reversed_at IS NULL AND created_at>now()-interval '24 hours' AND expires_at>now()))))")
                             .bind(group).bind(user).bind(action==ReviewAction::Unblock).bind(event).execute(&mut *w.tx).await?;
                        }
                    }
                }
            }
            sqlx::query("INSERT INTO moderation_actions VALUES($1,$2,$3,$4,$5,now())")
                .bind(w.id)
                .bind(w.command.actor)
                .bind(reason)
                .bind(action.name())
                .bind(&events)
                .execute(&mut *w.tx)
                .await?;
        }
        w.commit().await
    }
    pub async fn expire_moderation(&self) -> Result<()> {
        sqlx::query("WITH old_blocks AS (DELETE FROM moderation_blocks WHERE until_at<=now()),
           checks AS (DELETE FROM moderation_checks WHERE created_at<now()-interval '30 days')
           DELETE FROM moderation_events WHERE id IN (SELECT id FROM moderation_events WHERE expires_at<=now() ORDER BY expires_at LIMIT 1000)")
          .execute(&self.ordinary).await?;
        Ok(())
    }
}
