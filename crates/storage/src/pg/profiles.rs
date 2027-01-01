use super::*;

#[derive(sqlx::FromRow)]
pub struct ProfileField {
    pub id: Option<i64>,
    pub name: String,
    pub kind: String,
    pub position: i32,
    pub from_display_name: bool,
    pub revision: i64,
}
#[derive(sqlx::FromRow)]
pub struct Attribute {
    pub user_id: i64,
    pub field_id: i64,
    pub value: Option<String>,
    pub revision: i64,
}
#[derive(sqlx::FromRow)]
pub struct ScopedCandidate {
    pub account_id: i64,
    pub platform: String,
    pub proxy: Option<String>,
    pub active: i64,
    pub ceiling: i32,
}

#[derive(Clone)]
pub struct PgCandidates {
    pub(super) ordinary: PgPool,
}

impl PgCandidates {
    pub async fn scoped_candidates(
        &self,
        actor: &access::Actor,
        group: core_types::GroupId,
        model: String,
    ) -> Result<Vec<ScopedCandidate>> {
        actor.require("batch").map_err(|_| Error::Forbidden)?;
        Ok(
            sqlx::query_as("SELECT account_id::bigint,platform,proxy,active,ceiling FROM scoped_candidates($1,$2,$3,$4)")
                .bind(actor.id)
                .bind(actor.revision)
                .bind(group.get())
                .bind(model)
                .fetch_all(&self.ordinary)
                .await?,
        )
    }
}

impl PgProfileFields {
    pub async fn fields(&self) -> Result<Vec<ProfileField>> {
        Ok(sqlx::query_as("SELECT id,name,kind,position,from_display_name,revision FROM profile_fields f ORDER BY position,f.id")
            .fetch_all(&self.ordinary).await?)
    }
    pub async fn attributes(&self, users: &[i64]) -> Result<Vec<Attribute>> {
        if !(1..=100).contains(&users.len()) {
            return Err(Error::Invalid);
        }
        Ok(sqlx::query_as("SELECT user_id,field_id,value,revision FROM profile_values WHERE user_id=ANY($1) ORDER BY user_id,field_id")
            .bind(users).fetch_all(&self.ordinary).await?)
    }
}

#[derive(Clone)]
pub struct PgProfileFields {
    pub(super) ordinary: PgPool,
}

impl PgProfileFields {
    pub async fn save_profiles(
        &self,
        cmd: Command,
        fields: Vec<ProfileField>,
        values: Vec<Attribute>,
    ) -> Result<i64> {
        if !(1..=200).contains(&(fields.len() + values.len())) {
            return Err(Error::Invalid);
        }
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            for f in fields {
                let rev = f.revision;
                if let Some(field) = f.id {
                    sqlx::query("UPDATE profile_fields SET name=$2,position=$3,from_display_name=$4,revision=revision+1
                        WHERE id=$1 AND kind=$5 AND revision=$6 RETURNING id")
                        .bind(field).bind(f.name.trim()).bind(f.position).bind(f.from_display_name).bind(f.kind).bind(rev)
                        .fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
                } else if rev == 0 {
                    sqlx::query("INSERT INTO profile_fields(name,position,from_display_name,kind) VALUES($1,$2,$3,$4)")
                        .bind(f.name.trim()).bind(f.position).bind(f.from_display_name).bind(f.kind).execute(&mut *w.tx).await?;
                } else {
                    return Err(Error::Invalid);
                }
            }
            for v in values {
                let field = v.field_id;
                let user = v.user_id;
                let rev = v.revision;
                let kind: String =
                    sqlx::query_scalar("SELECT kind FROM profile_fields WHERE id=$1 FOR SHARE")
                        .bind(field)
                        .fetch_one(&mut *w.tx)
                        .await?;
                let Some(value) = v.value else {
                    sqlx::query("DELETE FROM profile_values WHERE field_id=$1 AND user_id=$2 AND revision=$3 RETURNING field_id")
                        .bind(field).bind(user).bind(rev).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
                    continue;
                };
                let valid = match kind.as_str() {
                    "boolean" => value.parse::<bool>().is_ok(),
                    "integer" => value.parse::<i64>().is_ok(),
                    "text" => !value.trim().is_empty(),
                    _ => false,
                };
                if !valid {
                    return Err(Error::Invalid);
                }
                sqlx::query("WITH changed AS (UPDATE profile_values SET value=$3,revision=revision+1
                  WHERE field_id=$1 AND user_id=$2 AND revision=$4 RETURNING 1),
                  added AS (INSERT INTO profile_values(field_id,user_id,value) SELECT $1,$2,$3 WHERE $4=0
                  ON CONFLICT DO NOTHING RETURNING 1) SELECT * FROM changed UNION ALL SELECT * FROM added")
                  .bind(field).bind(user).bind(value).bind(rev).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
            }
        }
        w.commit().await
    }
}
