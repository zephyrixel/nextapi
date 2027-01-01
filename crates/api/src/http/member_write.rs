use application::{members::Change, write::AuthenticatedWrite};
use core_types::UserId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{
    dto::Reference,
    error::Error,
    write::{WriteRequest, id, text, typed_id},
};

type Result<T> = std::result::Result<T, Error>;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberBatch {
    members: Vec<Reference>,
    groups: Option<Vec<String>>,
    capacity: Option<i32>,
    rpm: Option<i32>,
}

impl MemberBatch {
    pub fn prepare(self, write: WriteRequest<'_>) -> Result<(AuthenticatedWrite, Change)> {
        self.prepare_with(write, |members| {
            members
                .into_iter()
                .map(|member| Ok((typed_id(&member.id)?, id(&member.revision)?)))
                .collect()
        })
    }

    fn prepare_with(
        self,
        write: WriteRequest<'_>,
        targets: impl FnOnce(Vec<Reference>) -> Result<Vec<(UserId, i64)>>,
    ) -> Result<(AuthenticatedWrite, Change)> {
        let write = write.authenticated(None, &self)?;
        let change = Change::checked(
            targets(self.members)?,
            self.groups
                .map(|groups| {
                    groups
                        .iter()
                        .map(|group| typed_id(group))
                        .collect::<Result<_>>()
                })
                .transpose()?,
            self.capacity,
            self.rpm,
        )?;
        Ok((write, change))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupEdit {
    groups: Option<Vec<String>>,
    capacity: Option<i32>,
    rpm: Option<i32>,
}

impl GroupEdit {
    pub fn prepare(
        self,
        write: WriteRequest<'_>,
        member: i64,
        revision: i64,
    ) -> Result<(AuthenticatedWrite, Change)> {
        // Delegated single-member edits have always used the batch fingerprint.
        MemberBatch {
            members: vec![Reference {
                id: member.to_string(),
                revision: revision.to_string(),
            }],
            groups: self.groups,
            capacity: self.capacity,
            rpm: self.rpm,
        }
        .prepare_with(write, |_| Ok(vec![(member.try_into()?, revision)]))
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UserStatus {
    enabled: bool,
}

impl UserStatus {
    pub fn prepare(
        self,
        write: WriteRequest<'_>,
        member: i64,
    ) -> Result<(AuthenticatedWrite, i64, bool)> {
        let expected = write.revision()?;
        let write = write.authenticated(Some(member), &self)?;
        Ok((write, expected, self.enabled))
    }
}

pub fn rename(
    write: WriteRequest<'_>,
    member: i64,
    name: String,
) -> Result<(AuthenticatedWrite, i64, String)> {
    if name.chars().any(char::is_control) {
        return Err(Error::InvalidInput);
    }
    let expected = write.revision()?;
    let write = write.authenticated(Some(member), &name)?;
    Ok((write, expected, text(name)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use access::{Actor, delegation::Binding};

    #[test]
    fn single_group_edit_keeps_the_batch_fingerprint() {
        let actor = Actor {
            avatar: None,
            id: 1,
            name: "admin".into(),
            display_name: None,
            password_generation: 1,
            revision: 1,
            admin: true,
            scopes: vec![],
            batch_groups: vec![],
            review_groups: vec![],
            order_instances: vec![],
            reconciliation_owners: vec![],
            setting_sections: vec![],
            groups: vec![],
        };
        let request = WriteRequest::delegated(
            &actor,
            Some("retry".into()),
            Some(2),
            Binding {
                delegation: 44,
                session: vec![],
                tool: "admin_update_user",
                access: vec![],
            },
        );
        let (write, change) = GroupEdit {
            groups: Some(vec![]),
            capacity: None,
            rpm: None,
        }
        .prepare(request, 42, 2)
        .ok()
        .unwrap();
        let historical = crate::http::session::digest(
            br#"[null,[34,50,34],{"members":[{"id":"42","revision":"2"}],"groups":[],"capacity":null,"rpm":null}]"#,
        );
        assert_eq!(write.fingerprint(), historical);
        assert_eq!(write.meta.key, "mcp/44/admin_update_user/retry");
        assert_eq!(change.targets(), &[(42.try_into().unwrap(), 2)]);
    }
}
