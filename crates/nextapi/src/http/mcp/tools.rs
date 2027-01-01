//! The scope, discoverable schema and execution policy share one closed catalog.
//! Arguments are data only. No paths, HTTP headers or methods come from the client.
use super::*;
use crate::http::control::{catalog, commerce, identity, overview, subscriptions, usage};
use serde::de::DeserializeOwned;

use axum::extract::FromRef;

pub(super) struct Tool {
    op: Operation,
    pub name: &'static str,
    description: &'static str,
    pub write: bool,
    required: &'static [&'static str],
    optional: &'static [&'static str],
}
macro_rules! catalog {
 ($( $op:ident, $name:literal, $desc:literal, $write:literal, [$($req:literal),*], [$($opt:literal),*]; )*) => {
 #[derive(Clone, Copy, Eq, PartialEq)]
 enum Operation { $($op),* }
 const CATALOG:&[Tool]=&[$(Tool{op:Operation::$op,name:$name,description:$desc,write:$write,required:&[$($req),*],optional:&[$($opt),*]}),*];
 }
}
catalog! {
 UserGetProfile, "user_get_profile","Read your profile.",false,[],[];
 UserGetPlatformQuotas, "user_get_platform_quotas","Read effective platform spending limits for your groups.",false,[],[];
 UserListGroups, "user_list_groups","List your groups, rate factors and request limits.",false,[],[];
 UserListChannels, "user_list_channels","List public models in your channels.",false,[],[];
 UserListApiKeys, "user_list_api_keys","List your key metadata.",false,[],[];
 UserGetApiKey, "user_get_api_key","Read one of your keys without its secret.",false,["id"],[];
 UserCreateApiKey, "user_create_api_key","Create a key. The result includes its value once. Use an empty group_ids array for the default group.",true,["label","group_ids","address_policy"],["expires_at","quota"];
 UserUpdateApiKey, "user_update_api_key","Change the selected key's settings.",true,["id","revision"],["label","group_ids","address_policy","active","quota","expires_at"];
 UserDeleteApiKey, "user_delete_api_key","Permanently revoke your key.",true,["id","revision"],[];
 UserListUsage, "user_list_usage","Page through your usage.",false,[],["cursor","limit","from","to","group_id","status","model"];
 UserGetUsageStats, "user_get_usage_stats","Read your seven-day usage by day and model.",false,[],[];
 UserGetDashboard, "user_get_dashboard","Read your workspace overview.",false,[],[];
 UserListSubscriptions, "user_list_subscriptions","Page through your subscriptions.",false,[],["cursor"];
 UserGetSubscriptionSummary, "user_get_subscription_summary","Read totals for your current subscription windows by period.",false,[],[];
 AdminGetDashboard, "admin_get_dashboard","Read administrative traffic, accounts and cash flow.",false,[],[];
 AdminListUsers, "admin_list_users","Search members.",false,[],["group_id","name","before"];
 AdminGetUser, "admin_get_user","Read member status, groups and capacity.",false,["id"],[];
 AdminUpdateUser, "admin_update_user","Change status, display name or group and capacity settings in separate requests.",true,["id","revision"],["enabled","name","capacity","rpm","groups"];
 AdminUpdateUserBalance, "admin_update_user_balance","Post a signed USD adjustment, with reason.",true,["owner_id","change","reason"],["original_id"];
 AdminListGroups, "admin_list_groups","List groups and published model names.",false,[],[];
 AdminGetGroup, "admin_get_group","Read group metadata and published models.",false,["id"],[];
 AdminCreateGroup, "admin_create_group","Create a group with explicit members and models.",true,["name","platform","member_ids","models","mixed"],[];
 AdminUpdateGroup, "admin_update_group","Rename or reorder a group.",true,["id","revision"],["name","sort_order"];
 AdminDeleteGroup, "admin_delete_group","Delete an unused group. Configured dependencies prevent deletion.",true,["id","revision"],[];
 AdminListAccounts, "admin_list_accounts","List upstream account metadata.",false,[],[];
 AdminGetAccount, "admin_get_account","Read upstream account metadata.",false,["id"],[];
 AdminUpdateAccount, "admin_update_account","Edit upstream metadata, capacity, groups or cost.",true,["id","revision"],["name","capacity","group_ids","cost_multiplier"];
 AdminSetAccountSchedulable, "admin_set_account_schedulable","Enable or disable scheduling for this resource.",true,["id","revision","enabled"],[];
 AdminClearAccountError, "admin_clear_account_error","Clear transient upstream errors. Permission blocks and quota cooldowns remain in force.",true,["id","revision"],[];
 AdminListUsage, "admin_list_usage","Page through platform usage, optionally filtered by user.",false,[],["user_id","before"];
 AdminGetUsageStats, "admin_get_usage_stats","Read platform usage for the last seven UTC days.",false,[],[];
 AdminListSubscriptions, "admin_list_subscriptions","Page through subscriptions.",false,[],["cursor","group_id","user_id"];
 AdminGetSubscription, "admin_get_subscription","Read one subscription and current windows.",false,["id"],[];
 AdminAssignSubscription, "admin_assign_subscription","Grant a subscription in the specified time zone with USD limits.",true,["user_id","group_id","days","timezone","daily"],["weekly","monthly"];
 AdminExtendSubscription, "admin_extend_subscription","Extend an active subscription with its latest limits.",true,["id","revision","days"],[];
 AdminRevokeSubscription, "admin_revoke_subscription","Revoke a subscription immediately.",true,["id","revision"],[];
 AdminGetOpsOverview, "admin_get_ops_overview","Read account health, load and latency.",false,[],[];
}
pub(super) fn names() -> Vec<&'static str> {
    CATALOG.iter().map(|t| t.name).collect()
}
pub(super) fn lookup(name: &str) -> Option<&'static Tool> {
    CATALOG.iter().find(|t| t.name == name)
}
fn money_schema() -> Value {
    json!({"type":"object","properties":{"amount":{"type":"string"},"currency":{"const":"USD"}},"required":["amount","currency"],"additionalProperties":false})
}
impl Tool {
    pub fn admin(&self) -> bool {
        access::delegation::admin_tool(self.name)
    }
    pub fn allowed(&self, admin: bool, scopes: &[String]) -> bool {
        access::delegation::allows(self.name, admin, scopes)
    }
    fn requires_edit(&self) -> bool {
        matches!(
            self.op,
            Operation::UserUpdateApiKey
                | Operation::AdminUpdateGroup
                | Operation::AdminUpdateUser
                | Operation::AdminUpdateAccount
        )
    }
    fn schema(&self) -> Value {
        let mut required = self.required.to_vec();
        if self.write {
            required.push("idempotency_key")
        }
        let mut properties = json!({});
        for &field in required.iter().chain(self.optional) {
            properties[field] = match field {
                "enabled" | "active" | "mixed" => json!({"type":"boolean"}),
                "quota" | "expires_at" if self.op == Operation::UserUpdateApiKey => {
                    let value = if field == "quota" {
                        money_schema()
                    } else {
                        json!({"type":"string","format":"date-time"})
                    };
                    json!({"oneOf":[
                        {"type":"object","properties":{"mode":{"const":"clear"}},"required":["mode"],"additionalProperties":false},
                        {"type":"object","properties":{"mode":{"const":"set"},"value":value},"required":["mode","value"],"additionalProperties":false}
                    ]})
                }
                "sort_order" | "capacity" | "rpm" | "days" | "limit" => json!({"type":"integer"}),
                "address_policy" | "groups" | "group_ids" | "member_ids" | "models" => {
                    json!({"type":"array","items":{"type":"string"}})
                }
                "daily" | "weekly" | "monthly" | "quota" | "change" => money_schema(),
                "idempotency_key" => {
                    json!({"type":"string","minLength":1,"maxLength":128,"description":"Reuse for retries of the same operation only."})
                }
                _ => json!({"type":"string"}),
            }
        }
        let minimum = required.len() + usize::from(self.requires_edit());
        json!({"name":self.name,"description":self.description,"inputSchema":{"type":"object","additionalProperties":false,"properties":properties,"required":required,"minProperties":minimum},
       "annotations":{"readOnlyHint":!self.write,"destructiveHint":self.write&&!matches!(self.name,"user_create_api_key"|"admin_create_group"),"idempotentHint":true,"openWorldHint":false}})
    }
    fn parse(&self, mut args: Value) -> Result<Arguments> {
        let fields = args.as_object_mut().ok_or(ErrorCode::InvalidInput)?;
        let key = if self.write {
            let key = fields
                .remove("idempotency_key")
                .ok_or(ErrorCode::InvalidInput)?;
            let key = key
                .as_str()
                .filter(|s| s.trim() == *s && (1..=128).contains(&s.len()))
                .ok_or(ErrorCode::InvalidInput)?;
            // Preserve the original transport's accepted byte range.
            axum::http::HeaderValue::from_str(key).map_err(|_| ErrorCode::InvalidInput)?;
            Some(key.to_owned())
        } else {
            None
        };
        if self.required.iter().any(|k| !fields.contains_key(*k))
            || fields.iter().any(|(k, v)| {
                v.is_null()
                    || !(self.required.contains(&k.as_str()) || self.optional.contains(&k.as_str()))
            })
        {
            return Err(ErrorCode::InvalidInput);
        }
        let target = fields
            .remove("id")
            .map(|v| id(v.as_str().ok_or(ErrorCode::InvalidInput)?))
            .transpose()?;
        let revision = fields
            .remove("revision")
            .map(|v| id(v.as_str().ok_or(ErrorCode::InvalidInput)?))
            .transpose()?;
        if self.requires_edit() && fields.is_empty() {
            return Err(ErrorCode::InvalidInput);
        }
        Ok(Arguments {
            key,
            revision,
            target,
            body: args,
        })
    }
}
struct Arguments {
    key: Option<String>,
    revision: Option<i64>,
    target: Option<i64>,
    body: Value,
}

pub(super) fn list(admin: bool, scopes: &[String]) -> Vec<Value> {
    CATALOG
        .iter()
        .filter(|t| t.allowed(admin, scopes))
        .map(Tool::schema)
        .collect()
}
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

pub(super) async fn invoke(
    services: &Services,
    access: Access,
    binding: Binding,
    tool: &Tool,
    args: Value,
) -> Result<Value> {
    let actor = access.actor;
    let user = actor.id;
    let Arguments {
        key,
        revision,
        target,
        body: args,
    } = tool.parse(args)?;
    let expected = || revision.ok_or(ErrorCode::PreconditionRequired);
    let write = WriteRequest::delegated(&actor, key, revision, binding);
    let resource = || target.ok_or(ErrorCode::InvalidInput);
    use Operation::*;
    match tool.op {
        UserGetProfile => output(identity::me(actor)),
        UserGetPlatformQuotas => output(<storage::PgOverview>::from_ref(services).platform_quotas(user.try_into()?).await?),
        UserListGroups => {
            let groups = <storage::PgOverview>::from_ref(services).user_groups(user).await?;
            output(groups.into_iter().map(|g|
        json!({"id":g.id.to_string(),"name":g.name,"platform":g.platform,"rpm":g.rpm,"price_factor":g.price_factor})).collect::<Vec<_>>())
        }
        UserListChannels => output(<storage::PgMembers>::from_ref(services).member_channels(user.try_into()?).await?),
        UserListApiKeys => output(identity::key_page(&<storage::PgIdentity>::from_ref(services), user).await?),
        UserGetApiKey => output(identity::read(&<storage::PgIdentity>::from_ref(services), user, resource()?).await?),
        UserCreateApiKey => {
            output(identity::issue_key(&<storage::PgIdentity>::from_ref(services), &<storage::PgRouting>::from_ref(services), write, input(args)?).await?)
        }
        UserUpdateApiKey => {
            output(identity::edit_key(&<storage::PgIdentity>::from_ref(services), write, resource()?, input(args)?).await?)
        }
        UserDeleteApiKey => {
            identity::remove_key(&<storage::PgIdentity>::from_ref(services), write, resource()?).await?;
            Ok(json!({}))
        }
        UserListUsage => output(usage::usage_page(&<storage::PgUsage>::from_ref(services), &actor, input(args)?).await?),
        UserGetUsageStats | AdminGetUsageStats => {
            let scope = if tool.admin() {
                application::overview::UsageScope::Operations
            } else {
                application::overview::UsageScope::Member(user.try_into()?)
            };
            output(
                <storage::PgOverview>::from_ref(services)
                    .usage_buckets(scope, chrono::Utc::now())
                    .await?
                    .into_iter()
                    .map(overview::Bucket::from)
                    .collect::<Vec<_>>(),
            )
        }
        UserGetDashboard => {
            output(overview::workspace_view(&<storage::PgOverview>::from_ref(services), user.try_into()?).await?)
        }
        UserListSubscriptions => output(
            subscriptions::read(
                &<storage::PgEntitlements>::from_ref(services),
                Some(user.try_into()?),
                None,
                input::<subscriptions::Cursor>(args)?.cursor,
            )
            .await?,
        ),
        UserGetSubscriptionSummary => output(
            <storage::PgEntitlements>::from_ref(services)
                .subscription_summary(user.try_into()?)
                .await?,
        ),
        AdminGetDashboard => output(overview::operations_view(&<storage::PgOverview>::from_ref(services)).await?),
        AdminListUsers => output(overview::user_page(&<storage::PgOverview>::from_ref(services), input(args)?).await?),
        AdminGetUser => output(overview::UserRow::from(storage::PgOverview::from_ref(services)
            .member_details(resource()?.try_into()?).await?)),
        AdminUpdateUser => {
            let fields = args.as_object().ok_or(ErrorCode::InvalidInput)?;
            if (fields.contains_key("name") || fields.contains_key("enabled")) && fields.len() != 1
            {
                return Err(ErrorCode::InvalidInput);
            }
            let member = resource()?;
            use crate::http::control::members;
            if let Some(name) = args.get("name") {
                members::rename_member(&<storage::PgMemberAdmin>::from_ref(services), write, member, input(name.clone())?)
                    .await?;
            } else if fields.contains_key("enabled") {
                overview::set_member_status(&<storage::PgMemberAdmin>::from_ref(services), write, member, input(args)?)
                    .await?;
            } else {
                let mut batch = args;
                batch["members"] =
                    json!([{"id":member.to_string(),"revision":expected()?.to_string()}]);
                members::edit_members(&<storage::PgMemberAdmin>::from_ref(services), write, input(batch)?).await?;
            }
            Ok(json!({}))
        }
        AdminUpdateUserBalance => {
            output(commerce::adjust(&<storage::PgAdjustments>::from_ref(services), write, input(args)?).await?)
        }
        AdminListGroups => output(catalog::group_page(&<storage::PgCatalog>::from_ref(services)).await?),
        AdminGetGroup => {
            output(catalog::group_view(&<storage::PgCatalog>::from_ref(services), resource()?.try_into()?).await?)
        }
        AdminCreateGroup => output(
            catalog::add_group(
                &<storage::PgCatalog>::from_ref(services),
                &<storage::PgCatalogAdmin>::from_ref(services),
                &<crate::routing::ModelRoutes>::from_ref(services),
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
            let cmd = write.command("edit_group", target, &args)?;
            <storage::PgManagement>::from_ref(services)
                .edit_group(cmd, expected()?, name, sort)
                .await?;
            Ok(json!({"id":resource()?.to_string()}))
        }
        AdminDeleteGroup => {
            let cmd = write.command("delete_group", target, &())?;
            <storage::PgManagement>::from_ref(services).delete_group(cmd, expected()?).await?;
            Ok(json!({}))
        }
        AdminListAccounts => output(catalog::account_page(&<storage::PgCatalog>::from_ref(services)).await?),
        AdminGetAccount => {
            output(catalog::account_view(&<storage::PgCatalog>::from_ref(services), resource()?.try_into()?).await?)
        }
        AdminUpdateAccount | AdminSetAccountSchedulable => output(
            catalog::edit_account(
                &<storage::PgCatalog>::from_ref(services),
                &<storage::PgCatalogAdmin>::from_ref(services),
                &<std::sync::Arc<storage::RedisWaitRoom>>::from_ref(services),
                write,
                resource()?,
                input(args)?,
            )
            .await?,
        ),
        AdminClearAccountError => {
            let cmd = write.command("clear_account_error", target, &())?;
            <storage::PgManagement>::from_ref(services).clear_transient(cmd, expected()?).await?;
            Ok(json!({}))
        }
        AdminListUsage => output(
            storage::PgOverview::from_ref(services)
                .management_usage(id_field(&args, "user_id")?, id_field(&args, "before")?)
                .await?.into_iter().map(|row| json!({"id": row.id.to_string(), "user_id": row.user_id.to_string(),
                    "model":row.model,"state":row.state,"amount":row.amount,"dimension":row.dimension,
                    "units":row.units,"created_at":row.created_at.to_rfc3339()})).collect::<Vec<_>>(),
        ),
        AdminListSubscriptions => {
            output(subscriptions::admin_page(&<storage::PgEntitlements>::from_ref(services), input(args)?).await?)
        }
        AdminGetSubscription => Ok(storage::PgEntitlements::from_ref(services)
            .subscription_detail(resource()?.try_into()?)
            .await?),
        AdminAssignSubscription => output(
            subscriptions::assign_subscription(&<storage::PgSubscriptions>::from_ref(services), write, input(args)?).await?,
        ),
        AdminExtendSubscription => {
            let days = input(args["days"].clone())?;
            let cmd = write.command("extend_subscription", target, &days)?;
            <storage::PgSubscriptions>::from_ref(services)
                .extend_subscription(cmd, expected()?, days)
                .await?;
            Ok(json!({}))
        }
        AdminRevokeSubscription => {
            let cmd = write.command("revoke_subscription", target, &true)?;
            <storage::PgSubscriptions>::from_ref(services)
                .set_subscription(cmd, expected()?, true)
                .await?;
            Ok(json!({}))
        }
        AdminGetOpsOverview => {
            let activity = <storage::PgOverview>::from_ref(services).activity(chrono::Utc::now(), &[]).await?;
            output(activity.into_iter().map(|a|
        json!({"id":a.id.to_string(),"health":a.health,"active":a.active,"capacity":a.capacity,"attempts":a.attempts,"rejected":a.rejected,"p95_ms":a.p95_ms})).collect::<Vec<_>>())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_scope_is_independent_and_writes_require_a_retry_key() {
        assert_eq!(CATALOG.len(), 37);
        for tool in CATALOG {
            let scope = [tool.name.to_owned()];
            assert_eq!(list(true, &scope).len(), 1);
            assert_eq!(list(false, &scope).is_empty(), tool.admin());
            assert!(!tool.allowed(true, &[]));
            let mut args = json!({});
            for &field in tool.required {
                args[field] = json!("1")
            }
            if tool.write {
                assert!(tool.parse(args.clone()).is_err());
                args["idempotency_key"] = json!("example");
            }
            if tool.write
                && let Some(field) = tool.optional.first()
            {
                args[*field] = json!("example");
            }
            assert!(tool.parse(args.clone()).is_ok());
            args["path"] = json!("example");
            assert!(tool.parse(args).is_err());
        }
    }
}
