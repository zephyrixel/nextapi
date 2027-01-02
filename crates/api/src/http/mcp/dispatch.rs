use super::tools::{self, Arguments, Operation};
use super::{Dispatch, Error, Result, Value, json};
use crate::http::{
    shared::{adjustments, catalog, keys, overview, profile, subscriptions, usage},
    write::{WriteRequest, text, typed_id},
};
use access::{Actor, delegation::Binding};
use application::{
    catalog::{Availability, Edit, Management, Read, WakeAccount},
    keys::Keys,
    members::Manage,
    overview::{MemberReports, Reports, UsageReports},
    subscriptions::{Read as SubscriptionRead, Write as SubscriptionWrite},
};
use serde::de::DeserializeOwned;
use std::sync::Arc;

fn input<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args).map_err(|_| Error::InvalidInput)
}

fn output(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|_| Error::Unavailable)
}

fn id_field<T: TryFrom<i64, Error = core_types::IdError>>(
    args: &Value,
    name: &str,
) -> Result<Option<T>> {
    args.get(name)
        .map(|v| typed_id(v.as_str().ok_or(Error::InvalidInput)?))
        .transpose()
}

async fn update_member(
    members: &impl Manage,
    write: WriteRequest<'_>,
    target: Option<i64>,
    args: Value,
) -> Result<()> {
    use crate::http::member_write::{self, GroupEdit, UserStatus};

    let fields = args.as_object().ok_or(Error::InvalidInput)?;
    let name = fields.get("name");
    let status = fields.contains_key("enabled");
    if (name.is_some() || status) && fields.len() != 1 {
        return Err(Error::InvalidInput);
    }
    let member = target.ok_or(Error::InvalidInput)?;
    if let Some(name) = name {
        let (write, revision, name) = member_write::rename(write, member, input(name.clone())?)?;
        members
            .maintain_member(write, member, revision, Some(name))
            .await?;
    } else if status {
        let (write, revision, enabled) = input::<UserStatus>(args)?.prepare(write, member)?;
        members
            .set_enabled(write, member, revision, enabled)
            .await?;
    } else {
        let revision = write.revision()?;
        let (write, change) = input::<GroupEdit>(args)?.prepare(write, member, revision)?;
        members.change_members(write, change).await?;
    }
    Ok(())
}

struct Call<'a> {
    actor: &'a Actor,
    binding: Binding,
    args: Arguments,
}

impl<'a> Call<'a> {
    fn write(self) -> (WriteRequest<'a>, Option<i64>, Value) {
        let Arguments {
            key,
            revision,
            target,
            body,
        } = self.args;
        (
            WriteRequest::delegated(self.actor, key, revision, self.binding),
            target,
            body,
        )
    }
}

fn required(target: Option<i64>) -> Result<i64> {
    target.ok_or(Error::InvalidInput)
}

pub struct MemberTools<M> {
    pub manage: M,
    pub channels:
        crate::http::Operation<core_types::UserId, Vec<application::members::MemberChannel>>,
}

impl<M: Manage> MemberTools<M> {
    async fn run(&self, operation: tools::MembersOp, call: Call<'_>) -> Result<Value> {
        let (member_admin, members) = (&self.manage, &self.channels);
        let user = call.actor.id;
        let (write, target, args) = call.write();
        use tools::MembersOp::*;
        match operation {
            Channels => output(
                members(user.try_into()?)
                    .await?
                    .into_iter()
                    .map(crate::http::mcp::views::member_channel)
                    .collect::<Vec<_>>(),
            ),
            Update => {
                update_member(member_admin, write, target, args).await?;
                Ok(json!({}))
            }
        }
    }
}

pub struct KeyTools<K> {
    pub keys: K,
}

impl<K> KeyTools<K>
where
    K: Keys,
{
    async fn run(&self, operation: tools::KeysOp, call: Call<'_>) -> Result<Value> {
        let keys = &self.keys;
        let user = call.actor.id;
        let (write, target, args) = call.write();
        let resource = || required(target);
        use tools::KeysOp::*;
        match operation {
            List => output(keys::key_page(keys, user).await?),
            Read => output(keys::read(keys, user, resource()?).await?),
            Create => output(keys::issue_key(keys, write, input(args)?).await?),
            Update => output(keys::edit_key(keys, write, resource()?, input(args)?).await?),
            Delete => {
                keys::remove_key(keys, write, resource()?).await?;
                Ok(json!({}))
            }
        }
    }
}

pub struct CatalogTools<C, E, M, A> {
    pub catalog: C,
    pub edit: E,
    pub management: M,
    pub availability: A,
    pub wake: WakeAccount,
}

impl<C, E, M, A> CatalogTools<C, E, M, A>
where
    C: Read,
    E: Edit,
    M: Management,
    A: Availability,
{
    async fn run(&self, operation: tools::CatalogOp, call: Call<'_>) -> Result<Value> {
        let (catalog, catalog_admin, management, model_routes, waiting) = (
            &self.catalog,
            &self.edit,
            &self.management,
            &self.availability,
            &self.wake,
        );
        let actor = call.actor;
        let (write, target, args) = call.write();
        let resource = || required(target);
        use tools::CatalogOp::*;
        match operation {
            ListGroups => output(catalog::group_page(catalog, actor, input(args)?).await?),
            GetGroup => output(catalog::group_view(catalog, resource()?.try_into()?).await?),
            CreateGroup => output(
                catalog::add_group(catalog, catalog_admin, model_routes, write, input(args)?)
                    .await?,
            ),
            UpdateGroup => {
                let name = args
                    .get("name")
                    .map(|v| text(input(v.clone())?))
                    .transpose()?;
                let sort = args.get("sort_order").cloned().map(input).transpose()?;
                let expected = write.revision()?;
                let cmd = write.authenticated(target, &args)?;
                management
                    .edit_group(cmd, resource()?, expected, name, sort)
                    .await?;
                Ok(json!({"id":resource()?.to_string()}))
            }
            DeleteGroup => {
                let expected = write.revision()?;
                let cmd = write.authenticated(target, &())?;
                management.delete_group(cmd, resource()?, expected).await?;
                Ok(json!({}))
            }
            ListAccounts => output(catalog::account_page(catalog, actor, input(args)?).await?),
            GetAccount => output(catalog::account_view(catalog, resource()?.try_into()?).await?),
            UpdateAccount | SetAccountSchedulable => output(
                catalog::edit_account(
                    catalog,
                    catalog_admin,
                    waiting,
                    write,
                    resource()?,
                    input(args)?,
                )
                .await?,
            ),
            ClearAccountError => {
                let expected = write.revision()?;
                let cmd = write.authenticated(target, &())?;
                management
                    .clear_transient(cmd, resource()?, expected)
                    .await?;
                Ok(json!({}))
            }
        }
    }
}

pub struct ReportsTools<R, U> {
    pub overview: R,
    pub usage: U,
}

impl<R, U> ReportsTools<R, U>
where
    R: Reports + MemberReports + UsageReports,
    U: application::usage::Read,
{
    async fn run(&self, operation: tools::ReportsOp, call: Call<'_>) -> Result<Value> {
        let (overview, usage) = (&self.overview, &self.usage);
        let actor = call.actor;
        let user = actor.id;
        let Arguments {
            target, body: args, ..
        } = call.args;
        let resource = || required(target);
        use tools::ReportsOp::*;
        match operation {
            UserGetPlatformQuotas => output(
                overview
                    .platform_quotas(user.try_into()?, crate::http::page::watermark())
                    .await?,
            ),
            UserListGroups => {
                let groups = overview.user_groups(user).await?;
                output(
                    groups
                        .into_iter()
                        .map(|group| {
                            json!({
                                "id": group.id.to_string(),
                                "name": group.name,
                                "platform": group.platform,
                                "rpm": group.rpm,
                                "price_factor": group.price_factor,
                            })
                        })
                        .collect::<Vec<_>>(),
                )
            }
            UserListUsage => output(usage::usage_page(usage, actor, input(args)?).await?),
            UserGetUsageStats | AdminGetUsageStats => {
                let scope = if operation == AdminGetUsageStats {
                    application::overview::UsageScope::Operations
                } else {
                    application::overview::UsageScope::Member(user.try_into()?)
                };
                output(
                    overview
                        .usage_buckets(scope, crate::http::page::watermark())
                        .await?
                        .into_iter()
                        .map(overview::Bucket::from)
                        .collect::<Vec<_>>(),
                )
            }
            UserGetDashboard => output(overview::workspace_view(overview, user.try_into()?).await?),
            AdminGetDashboard => output(overview::operations_view(overview).await?),
            AdminListUsers => output(overview::user_page(overview, input(args)?).await?),
            AdminGetUser => output(overview::UserRow::from(
                overview.member_details(resource()?.try_into()?).await?,
            )),
            AdminListUsage => output(
                overview
                    .management_usage(id_field(&args, "user_id")?, id_field(&args, "before")?)
                    .await?
                    .into_iter()
                    .map(|row| {
                        json!({
                            "id": row.id.to_string(),
                            "user_id": row.user_id.to_string(),
                            "model": row.model,
                            "state": row.state,
                            "amount": row.amount,
                            "dimension": row.dimension,
                            "units": row.units,
                            "created_at": row.created_at.to_rfc3339(),
                        })
                    })
                    .collect::<Vec<_>>(),
            ),
            AdminGetOpsOverview => {
                let activity = overview
                    .activity(crate::http::page::watermark(), &[])
                    .await?;
                output(
                    activity
                        .into_iter()
                        .map(|account| {
                            json!({
                                "id": account.id.to_string(),
                                "health": account.health,
                                "active": account.active,
                                "capacity": account.capacity,
                                "attempts": account.attempts,
                                "rejected": account.rejected,
                                "p95_ms": account.p95_ms,
                            })
                        })
                        .collect::<Vec<_>>(),
                )
            }
        }
    }
}

pub struct CommerceTools<R, W> {
    pub entitlements: R,
    pub subscriptions: W,
    pub adjustments: adjustments::Adjustments,
}

impl<R, W> CommerceTools<R, W>
where
    R: SubscriptionRead,
    W: SubscriptionWrite,
{
    async fn run(&self, operation: tools::CommerceOp, call: Call<'_>) -> Result<Value> {
        let (entitlements, subscriptions, adjustments) =
            (&self.entitlements, &self.subscriptions, &self.adjustments);
        let user = call.actor.id;
        let (write, target, args) = call.write();
        let resource = || required(target);
        use tools::CommerceOp::*;
        match operation {
            MySubscriptions => output(
                subscriptions::read(
                    entitlements,
                    Some(user.try_into()?),
                    None,
                    input::<subscriptions::Cursor>(args)?.cursor,
                )
                .await?,
            ),
            MySummary => output(
                entitlements
                    .subscription_summary(user.try_into()?)
                    .await?
                    .into_iter()
                    .map(crate::http::mcp::views::subscription_summary)
                    .collect::<Vec<_>>(),
            ),
            AdjustBalance => output(adjustments::adjust(adjustments, write, input(args)?).await?),
            List => output(subscriptions::admin_page(entitlements, input(args)?).await?),
            Read => Ok(crate::http::mcp::views::subscription_detail(
                entitlements
                    .subscription_detail(resource()?.try_into()?)
                    .await?,
            )),
            Assign => output(
                subscriptions::assign_subscription(subscriptions, write, input(args)?).await?,
            ),
            Extend => {
                let days = input(args["days"].clone())?;
                let expected = write.revision()?;
                let cmd = write.authenticated(target, &days)?;
                subscriptions
                    .extend_subscription(cmd, resource()?, expected, days)
                    .await?;
                Ok(json!({}))
            }
            Revoke => {
                let expected = write.revision()?;
                let cmd = write.authenticated(target, &true)?;
                subscriptions
                    .set_subscription(cmd, resource()?, expected, true)
                    .await?;
                Ok(json!({}))
            }
        }
    }
}

pub fn dispatcher(
    member: MemberTools<impl Manage>,
    keys: KeyTools<impl Keys>,
    catalog: CatalogTools<impl Read, impl Edit, impl Management, impl Availability>,
    reports: ReportsTools<
        impl Reports + MemberReports + UsageReports,
        impl application::usage::Read,
    >,
    commerce: CommerceTools<impl SubscriptionRead, impl SubscriptionWrite>,
) -> Dispatch {
    let operations = Arc::new((member, keys, catalog, reports, commerce));
    Arc::new(move |actor, binding, operation, args| {
        let operations = operations.clone();
        Box::pin(async move {
            let (member, keys, catalog, reports, commerce) = operations.as_ref();
            let call = Call {
                actor: &actor,
                binding,
                args,
            };
            match operation {
                Operation::Profile => output(profile::me(actor)),
                Operation::Members(op) => member.run(op, call).await,
                Operation::Keys(op) => keys.run(op, call).await,
                Operation::Catalog(op) => catalog.run(op, call).await,
                Operation::Reports(op) => reports.run(op, call).await,
                Operation::Commerce(op) => commerce.run(op, call).await,
            }
            .map_err(|error| json!(error))
        })
    })
}
