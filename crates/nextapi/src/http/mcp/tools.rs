//! Bind the shared control operations to the MCP catalog.
use crate::http::control::{catalog, identity, usage};
use crate::http::{common::*, dto::ErrorCode};
use api::http::control::{overview, subscriptions};
use api::http::mcp::tools::{Arguments, Operation};
use application::subscriptions::{Read as _, Write as _};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn input<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args).map_err(|_| ErrorCode::InvalidInput)
}

fn output(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|_| ErrorCode::Unavailable)
}

fn id_field<T: TryFrom<i64, Error = core_types::IdError>>(
    args: &Value,
    name: &str,
) -> Result<Option<T>> {
    args.get(name)
        .map(|v| typed_id(v.as_str().ok_or(ErrorCode::InvalidInput)?))
        .transpose()
}

async fn update_member(
    members: &storage::PgMemberAdmin,
    write: WriteRequest<'_>,
    target: Option<i64>,
    args: Value,
) -> Result<()> {
    use crate::http::member_write::{self, GroupEdit, UserStatus};

    let fields = args.as_object().ok_or(ErrorCode::InvalidInput)?;
    let name = fields.get("name");
    let status = fields.contains_key("enabled");
    if (name.is_some() || status) && fields.len() != 1 {
        return Err(ErrorCode::InvalidInput);
    }
    let member = target.ok_or(ErrorCode::InvalidInput)?;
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

struct MemberTools {
    member_admin: storage::PgMemberAdmin,
    members: storage::PgMembers,
    identity: storage::PgIdentity,
    routing: storage::PgRouting,
}

struct CatalogTools {
    catalog: storage::PgCatalog,
    catalog_admin: storage::PgCatalogAdmin,
    management: storage::PgManagement,
}

struct ReadingTools {
    overview: storage::PgOverview,
    usage: storage::PgUsage,
}

struct CommerceTools {
    entitlements: storage::PgEntitlements,
    subscriptions: storage::PgSubscriptions,
    adjustments: storage::PgAdjustments,
}

struct Tools {
    member: MemberTools,
    catalog: CatalogTools,
    reports: ReadingTools,
    commerce: CommerceTools,
    model_routes: crate::routing::ModelRoutes,
    waiting: std::sync::Arc<storage::RedisWaitRoom>,
}

pub(super) fn dispatcher(
    db: &storage::PgPools,
    model_routes: crate::routing::ModelRoutes,
    waiting: std::sync::Arc<storage::RedisWaitRoom>,
) -> api::http::mcp::Dispatch {
    let tools = std::sync::Arc::new(Tools {
        member: MemberTools {
            member_admin: db.member_admin(),
            members: db.members(),
            identity: db.identity(),
            routing: db.routing(),
        },
        catalog: CatalogTools {
            catalog: db.catalog(),
            catalog_admin: db.catalog_admin(),
            management: db.management(),
        },
        reports: ReadingTools {
            overview: db.overview(),
            usage: db.usage(),
        },
        commerce: CommerceTools {
            entitlements: db.entitlements(),
            subscriptions: db.subscriptions(),
            adjustments: db.adjustments(),
        },
        model_routes,
        waiting,
    });
    std::sync::Arc::new(move |actor, binding, operation, arguments| {
        let tools = tools.clone();
        Box::pin(async move {
            let result: Result<Value> = async move {
                let MemberTools {
                    member_admin,
                    members,
                    identity,
                    routing,
                } = &tools.member;
                let CatalogTools {
                    catalog,
                    catalog_admin,
                    management,
                } = &tools.catalog;
                let ReadingTools { overview, usage } = &tools.reports;
                let CommerceTools {
                    subscriptions,
                    entitlements,
                    adjustments,
                } = &tools.commerce;
                let Tools {
                    model_routes,
                    waiting,
                    ..
                } = &*tools;

                let user = actor.id;
                let Arguments {
                    key,
                    revision,
                    target,
                    body: args,
                } = arguments;
                let expected = || revision.ok_or(ErrorCode::PreconditionRequired);
                let write = WriteRequest::delegated(&actor, key, revision, binding);
                let resource = || target.ok_or(ErrorCode::InvalidInput);
                use Operation::*;
                match operation {
                    UserGetProfile => output(api::http::control::sessions::me(actor)),
                    UserGetPlatformQuotas => {
                        output(overview.platform_quotas(user.try_into()?).await?)
                    }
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
                    UserListChannels => output(
                        members
                            .member_channels(user.try_into()?)
                            .await?
                            .into_iter()
                            .map(api::http::mcp::views::member_channel)
                            .collect::<Vec<_>>(),
                    ),
                    UserListApiKeys => output(identity::key_page(identity, user).await?),
                    UserGetApiKey => output(identity::read(identity, user, resource()?).await?),
                    UserCreateApiKey => {
                        output(identity::issue_key(identity, routing, write, input(args)?).await?)
                    }
                    UserUpdateApiKey => output(
                        identity::edit_key(identity, write, resource()?, input(args)?).await?,
                    ),
                    UserDeleteApiKey => {
                        identity::remove_key(identity, write, resource()?).await?;
                        Ok(json!({}))
                    }
                    UserListUsage => output(usage::usage_page(usage, &actor, input(args)?).await?),
                    UserGetUsageStats | AdminGetUsageStats => {
                        let scope = if operation == AdminGetUsageStats {
                            application::overview::UsageScope::Operations
                        } else {
                            application::overview::UsageScope::Member(user.try_into()?)
                        };
                        output(
                            overview
                                .usage_buckets(scope, chrono::Utc::now())
                                .await?
                                .into_iter()
                                .map(overview::Bucket::from)
                                .collect::<Vec<_>>(),
                        )
                    }
                    UserGetDashboard => {
                        output(overview::workspace_view(overview, user.try_into()?).await?)
                    }
                    UserListSubscriptions => output(
                        subscriptions::read(
                            entitlements,
                            Some(user.try_into()?),
                            None,
                            input::<subscriptions::Cursor>(args)?.cursor,
                        )
                        .await?,
                    ),
                    UserGetSubscriptionSummary => output(
                        entitlements
                            .subscription_summary(user.try_into()?)
                            .await?
                            .into_iter()
                            .map(api::http::mcp::views::subscription_summary)
                            .collect::<Vec<_>>(),
                    ),
                    AdminGetDashboard => output(overview::operations_view(overview).await?),
                    AdminListUsers => output(overview::user_page(overview, input(args)?).await?),
                    AdminGetUser => output(overview::UserRow::from(
                        overview.member_details(resource()?.try_into()?).await?,
                    )),
                    AdminUpdateUser => {
                        update_member(member_admin, write, target, args).await?;
                        Ok(json!({}))
                    }
                    AdminUpdateUserBalance => output(
                        api::http::control::adjustments::adjust(adjustments, write, input(args)?)
                            .await?,
                    ),
                    AdminListGroups => output(catalog::group_page(catalog).await?),
                    AdminGetGroup => {
                        output(catalog::group_view(catalog, resource()?.try_into()?).await?)
                    }
                    AdminCreateGroup => output(
                        catalog::add_group(
                            catalog,
                            catalog_admin,
                            model_routes,
                            write,
                            input(args)?,
                        )
                        .await?,
                    ),
                    AdminUpdateGroup => {
                        let name = args
                            .get("name")
                            .map(|v| text(input(v.clone())?))
                            .transpose()?;
                        let sort = args.get("sort_order").cloned().map(input).transpose()?;
                        let cmd = write.authenticated(target, &args)?;
                        management
                            .edit_group(cmd, resource()?, expected()?, name, sort)
                            .await?;
                        Ok(json!({"id":resource()?.to_string()}))
                    }
                    AdminDeleteGroup => {
                        let cmd = write.authenticated(target, &())?;
                        management
                            .delete_group(cmd, resource()?, expected()?)
                            .await?;
                        Ok(json!({}))
                    }
                    AdminListAccounts => output(catalog::account_page(catalog).await?),
                    AdminGetAccount => {
                        output(catalog::account_view(catalog, resource()?.try_into()?).await?)
                    }
                    AdminUpdateAccount | AdminSetAccountSchedulable => output(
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
                    AdminClearAccountError => {
                        let cmd = write.authenticated(target, &())?;
                        management
                            .clear_transient(cmd, resource()?, expected()?)
                            .await?;
                        Ok(json!({}))
                    }
                    AdminListUsage => output(
                        overview
                            .management_usage(
                                id_field(&args, "user_id")?,
                                id_field(&args, "before")?,
                            )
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
                    AdminListSubscriptions => {
                        output(subscriptions::admin_page(entitlements, input(args)?).await?)
                    }
                    AdminGetSubscription => Ok(api::http::mcp::views::subscription_detail(
                        entitlements
                            .subscription_detail(resource()?.try_into()?)
                            .await?,
                    )),
                    AdminAssignSubscription => output(
                        subscriptions::assign_subscription(subscriptions, write, input(args)?)
                            .await?,
                    ),
                    AdminExtendSubscription => {
                        let days = input(args["days"].clone())?;
                        let cmd = write.authenticated(target, &days)?;
                        subscriptions
                            .extend_subscription(cmd, resource()?, expected()?, days)
                            .await?;
                        Ok(json!({}))
                    }
                    AdminRevokeSubscription => {
                        let cmd = write.authenticated(target, &true)?;
                        subscriptions
                            .set_subscription(cmd, resource()?, expected()?, true)
                            .await?;
                        Ok(json!({}))
                    }
                    AdminGetOpsOverview => {
                        let activity = overview.activity(chrono::Utc::now(), &[]).await?;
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
            .await;
            result.map_err(|error| json!(error))
        })
    })
}
