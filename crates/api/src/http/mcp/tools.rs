//! The discoverable schema and execution policy share one closed catalog.
use super::{Error, Value, json};
use crate::http::write::id;
use access::delegation::Scope;

type Result<T> = std::result::Result<T, Error>;

pub struct Tool {
    pub op: Operation,
    pub scope: Scope,
    description: &'static str,
    required: &'static [&'static str],
    optional: &'static [&'static str],
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Operation {
    Profile,
    Members(MembersOp),
    Keys(KeysOp),
    Catalog(CatalogOp),
    Reports(ReportsOp),
    Commerce(CommerceOp),
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum MembersOp {
    Channels,
    Update,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum KeysOp {
    List,
    Read,
    Create,
    Update,
    Delete,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum CatalogOp {
    ListGroups,
    GetGroup,
    CreateGroup,
    UpdateGroup,
    DeleteGroup,
    ListAccounts,
    GetAccount,
    UpdateAccount,
    SetAccountSchedulable,
    ClearAccountError,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum ReportsOp {
    UserGetPlatformQuotas,
    UserListGroups,
    UserListUsage,
    UserGetUsageStats,
    AdminGetUsageStats,
    UserGetDashboard,
    AdminGetDashboard,
    AdminListUsers,
    AdminGetUser,
    AdminListUsage,
    AdminGetOpsOverview,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum CommerceOp {
    MySubscriptions,
    MySummary,
    AdjustBalance,
    List,
    Read,
    Assign,
    Extend,
    Revoke,
}

macro_rules! catalog {
    ($( $op:expr, $name:literal, $desc:literal, $write:literal, [$($req:literal),*], [$($opt:literal),*]; )*) => {
        const CATALOG: &[Tool] = &[$(Tool {
            op: $op,
            scope: Scope { name: $name, write: $write },
            description: $desc,
            required: &[$($req),*],
            optional: &[$($opt),*],
        }),*];
    };
}
catalog! {
 Operation::Profile, "user_get_profile","Read your profile.",false,[],[];
 Operation::Reports(ReportsOp::UserGetPlatformQuotas), "user_get_platform_quotas","Read effective platform spending limits for your groups.",false,[],[];
 Operation::Reports(ReportsOp::UserListGroups), "user_list_groups","List your groups, rate factors and request limits.",false,[],[];
 Operation::Members(MembersOp::Channels), "user_list_channels","List public models in your channels.",false,[],[];
 Operation::Keys(KeysOp::List), "user_list_api_keys","List your key metadata.",false,[],[];
 Operation::Keys(KeysOp::Read), "user_get_api_key","Read one of your keys without its secret.",false,["id"],[];
 Operation::Keys(KeysOp::Create), "user_create_api_key","Create a key. The result includes its value once. Use an empty group_ids array for the default group.",true,["label","group_ids","address_policy"],["expires_at","quota"];
 Operation::Keys(KeysOp::Update), "user_update_api_key","Change the selected key's settings.",true,["id","revision"],["label","group_ids","address_policy","active","quota","expires_at"];
 Operation::Keys(KeysOp::Delete), "user_delete_api_key","Permanently revoke your key.",true,["id","revision"],[];
 Operation::Reports(ReportsOp::UserListUsage), "user_list_usage","Page through your usage.",false,[],["cursor","limit","from","to","group_id","status","model"];
 Operation::Reports(ReportsOp::UserGetUsageStats), "user_get_usage_stats","Read your seven-day usage by day and model.",false,[],[];
 Operation::Reports(ReportsOp::UserGetDashboard), "user_get_dashboard","Read your workspace overview.",false,[],[];
 Operation::Commerce(CommerceOp::MySubscriptions), "user_list_subscriptions","Page through your subscriptions.",false,[],["cursor"];
 Operation::Commerce(CommerceOp::MySummary), "user_get_subscription_summary","Read totals for your current subscription windows by period.",false,[],[];
 Operation::Reports(ReportsOp::AdminGetDashboard), "admin_get_dashboard","Read administrative traffic, accounts and cash flow.",false,[],[];
 Operation::Reports(ReportsOp::AdminListUsers), "admin_list_users","Search members.",false,[],["group_id","name","before"];
 Operation::Reports(ReportsOp::AdminGetUser), "admin_get_user","Read member status, groups and capacity.",false,["id"],[];
 Operation::Members(MembersOp::Update), "admin_update_user","Change status, display name or group and capacity settings in separate requests.",true,["id","revision"],["enabled","name","capacity","rpm","groups"];
 Operation::Commerce(CommerceOp::AdjustBalance), "admin_update_user_balance","Post a signed USD adjustment, with reason.",true,["owner_id","change","reason"],["original_id"];
 Operation::Catalog(CatalogOp::ListGroups), "admin_list_groups","Page through groups and published model names.",false,[],["cursor","limit","from","to","group_id","model"];
 Operation::Catalog(CatalogOp::GetGroup), "admin_get_group","Read group metadata and published models.",false,["id"],[];
 Operation::Catalog(CatalogOp::CreateGroup), "admin_create_group","Create a group with explicit members and models.",true,["name","platform","member_ids","models","mixed"],[];
 Operation::Catalog(CatalogOp::UpdateGroup), "admin_update_group","Rename or reorder a group.",true,["id","revision"],["name","sort_order"];
 Operation::Catalog(CatalogOp::DeleteGroup), "admin_delete_group","Delete an unused group. Configured dependencies prevent deletion.",true,["id","revision"],[];
 Operation::Catalog(CatalogOp::ListAccounts), "admin_list_accounts","Page through upstream accounts. Status is enabled or disabled.",false,[],["cursor","limit","from","to","group_id","model","status"];
 Operation::Catalog(CatalogOp::GetAccount), "admin_get_account","Read upstream account metadata.",false,["id"],[];
 Operation::Catalog(CatalogOp::UpdateAccount), "admin_update_account","Edit upstream metadata, capacity, groups or cost.",true,["id","revision"],["name","capacity","group_ids","cost_multiplier"];
 Operation::Catalog(CatalogOp::SetAccountSchedulable), "admin_set_account_schedulable","Enable or disable scheduling for this resource.",true,["id","revision","enabled"],[];
 Operation::Catalog(CatalogOp::ClearAccountError), "admin_clear_account_error","Clear transient upstream errors. Permission blocks and quota cooldowns remain in force.",true,["id","revision"],[];
 Operation::Reports(ReportsOp::AdminListUsage), "admin_list_usage","Page through platform usage, optionally filtered by user.",false,[],["user_id","before"];
 Operation::Reports(ReportsOp::AdminGetUsageStats), "admin_get_usage_stats","Read platform usage for the last seven UTC days.",false,[],[];
 Operation::Commerce(CommerceOp::List), "admin_list_subscriptions","Page through subscriptions.",false,[],["cursor","group_id","user_id"];
 Operation::Commerce(CommerceOp::Read), "admin_get_subscription","Read one subscription and current windows.",false,["id"],[];
 Operation::Commerce(CommerceOp::Assign), "admin_assign_subscription","Grant a subscription in the specified time zone with USD limits.",true,["user_id","group_id","days","timezone","daily"],["weekly","monthly"];
 Operation::Commerce(CommerceOp::Extend), "admin_extend_subscription","Extend an active subscription with its latest limits.",true,["id","revision","days"],[];
 Operation::Commerce(CommerceOp::Revoke), "admin_revoke_subscription","Revoke a subscription immediately.",true,["id","revision"],[];
 Operation::Reports(ReportsOp::AdminGetOpsOverview), "admin_get_ops_overview","Read account health, load and latency.",false,[],[];
}
pub fn scopes() -> impl ExactSizeIterator<Item = Scope> {
    CATALOG.iter().map(|tool| tool.scope)
}
pub fn names() -> Vec<&'static str> {
    scopes().map(|scope| scope.name).collect()
}
pub fn lookup(name: &str) -> Option<&'static Tool> {
    CATALOG.iter().find(|t| t.scope.name == name)
}
fn money_schema() -> Value {
    json!({"type":"object","properties":{"amount":{"type":"string"},"currency":{"const":"USD"}},"required":["amount","currency"],"additionalProperties":false})
}
impl Tool {
    fn requires_edit(&self) -> bool {
        matches!(
            self.op,
            Operation::Keys(KeysOp::Update)
                | Operation::Catalog(CatalogOp::UpdateGroup)
                | Operation::Members(MembersOp::Update)
                | Operation::Catalog(CatalogOp::UpdateAccount)
        )
    }
    fn schema(&self) -> Value {
        let mut required = self.required.to_vec();
        if self.scope.write {
            required.push("idempotency_key")
        }
        let mut properties = json!({});
        for &field in required.iter().chain(self.optional) {
            properties[field] = match field {
                "enabled" | "active" | "mixed" => json!({"type":"boolean"}),
                "quota" | "expires_at" if self.op == Operation::Keys(KeysOp::Update) => {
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
        json!({"name":self.scope.name,"description":self.description,"inputSchema":{"type":"object","additionalProperties":false,"properties":properties,"required":required,"minProperties":minimum},
       "annotations":{"readOnlyHint":!self.scope.write,"destructiveHint":self.scope.write&&!matches!(self.scope.name,"user_create_api_key"|"admin_create_group"),"idempotentHint":true,"openWorldHint":false}})
    }
    pub fn parse(&self, mut args: Value) -> Result<Arguments> {
        let fields = args.as_object_mut().ok_or(Error::InvalidInput)?;
        let key = if self.scope.write {
            let key = fields
                .remove("idempotency_key")
                .ok_or(Error::InvalidInput)?;
            let key = key
                .as_str()
                .filter(|s| s.trim() == *s && (1..=128).contains(&s.len()))
                .ok_or(Error::InvalidInput)?;
            // Preserve the original transport's accepted byte range.
            axum::http::HeaderValue::from_str(key).map_err(|_| Error::InvalidInput)?;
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
            return Err(Error::InvalidInput);
        }
        let target = fields
            .remove("id")
            .map(|v| id(v.as_str().ok_or(Error::InvalidInput)?))
            .transpose()?;
        let revision = fields
            .remove("revision")
            .map(|v| id(v.as_str().ok_or(Error::InvalidInput)?))
            .transpose()?;
        if self.requires_edit() && fields.is_empty() {
            return Err(Error::InvalidInput);
        }
        Ok(Arguments {
            key,
            revision,
            target,
            body: args,
        })
    }
}
pub struct Arguments {
    pub key: Option<String>,
    pub revision: Option<i64>,
    pub target: Option<i64>,
    pub body: Value,
}

pub fn list(include: impl Fn(Scope) -> bool) -> Vec<Value> {
    CATALOG
        .iter()
        .filter(|t| include(t.scope))
        .map(Tool::schema)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_scope_is_independent_and_writes_require_a_retry_key() {
        assert_eq!(CATALOG.len(), 37);
        assert_eq!(
            names()
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            CATALOG.len()
        );
        for tool in CATALOG {
            let scope = [tool.scope.name.to_owned()];
            assert_eq!(list(|s| s.allowed(true, &scope)).len(), 1);
            assert_eq!(
                list(|s| s.allowed(false, &scope)).is_empty(),
                access::delegation::admin_tool(tool.scope.name)
            );
            assert!(!tool.scope.allowed(true, &[]));
            let mut args = json!({});
            for &field in tool.required {
                args[field] = json!("1")
            }
            if tool.scope.write {
                assert!(tool.parse(args.clone()).is_err());
                args["idempotency_key"] = json!("example");
            }
            if tool.scope.write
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
