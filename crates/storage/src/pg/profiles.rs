use super::*;

use application::{
    profiles::{Attribute, ProfileField, ScopedCandidate},
    write::{Failure, WriteMeta},
};

projection!(ScopedCandidateRow => ScopedCandidate {
    account_id: i64, platform: String, proxy: Option<String>, active: i64, ceiling: i32,
});

projection!(ProfileFieldRow => ProfileField {
    id: Option<i64>, name: String, kind: String, position: i32, from_display_name: bool,
    revision: i64,
});

projection!(AttributeRow => Attribute {
    user_id: i64, field_id: i64, value: Option<String>, revision: i64,
});

#[derive(Clone)]
pub struct PgCandidates {
    pub(super) ordinary: PgPool,
}

impl PgCandidates {
    pub async fn scoped(
        self,
        (actor, group, model): (access::Actor, core_types::GroupId, String),
    ) -> Result<Vec<ScopedCandidate>> {
        actor.require("batch").map_err(|_| Error::Forbidden)?;
        Ok(sqlx::query_as::<_, ScopedCandidateRow>(
            "SELECT account_id::bigint,platform,proxy,active,ceiling FROM scoped_candidates($1,$2,$3,$4)",
        )
        .bind(actor.id)
        .bind(actor.revision)
        .bind(group.get())
        .bind(model)
        .fetch_all(&self.ordinary)
        .await.map(project_rows)?)
    }
}

#[derive(Clone)]
pub struct PgProfileFields {
    pub(super) ordinary: PgPool,
}

impl PgProfileFields {
    async fn save_profiles(
        &self,
        cmd: Command,
        fields: Vec<ProfileField>,
        values: Vec<Attribute>,
    ) -> Result<i64> {
        if !ProfileField::valid_batch(&fields, &values) {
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
                if !ProfileField::accepts(&kind, &value) {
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

impl application::profiles::Profiles for PgProfileFields {
    async fn fields(&self) -> std::result::Result<Vec<ProfileField>, Failure> {
        Ok(sqlx::query_as::<_, ProfileFieldRow>(
            "SELECT id,name,kind,position,from_display_name,revision FROM profile_fields f ORDER BY position,f.id",
        )
        .fetch_all(&self.ordinary)
        .await.map(project_rows).map_err(Error::from)?)
    }

    async fn attributes(&self, users: &[i64]) -> std::result::Result<Vec<Attribute>, Failure> {
        if !(1..=100).contains(&users.len()) {
            return Err(Failure::Invalid);
        }
        Ok(sqlx::query_as::<_, AttributeRow>(
            "SELECT user_id,field_id,value,revision FROM profile_values WHERE user_id=ANY($1) ORDER BY user_id,field_id",
        )
        .bind(users)
        .fetch_all(&self.ordinary)
        .await.map(project_rows).map_err(Error::from)?)
    }
    async fn save(
        &self,
        actor: &access::Actor,
        write: WriteMeta,
        fields: Vec<ProfileField>,
        values: Vec<Attribute>,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::by(write, actor, "profiles", None);
        Ok(self.save_profiles(cmd, fields, values).await?)
    }
}
