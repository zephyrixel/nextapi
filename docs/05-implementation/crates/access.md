# access · 身份、授权与审计意图

[施工顺序](../README.md) · 1A、4A、4C · **直接依赖**　`core-types`。

## 按责任拆模块

- `identity` 管用户、来源与外部主体、注册策略和恢复方式。`PendingIdentity` 只允许继续验证、明确绑定、新建或失效。邮箱相同只提示选择。外部登录、支付授权、上游账号接入使用不同流程。
- `session` 管会话状态、当前验证强度、到期和撤销代次。登录验证和敏感动作复验分别计时。`Principal` 区分会话、调用身份、受限管理授权、MCP 委托。渠道由独立通知入口核验，不能转作用户主体。
- `policy` 用 `Action` 与 `Resource` 表达动作、所有者、组、归属和必要约束。`Grant` 只含交集、动作、版本、有效期和审计关联。列表输出 `ReadScope` 供 SQL 限定，单项读取和导出复用相同策略。
- `audit` 生成 `AuditIntent`，记录操作者、被代理主体、动作、目标、结果、理由和版本。敏感变更同事务写入，拒绝记录只留安全分类。

## 接口与调用顺序

| 签名 | 结果与失败边界 |
|---|---|
| `authenticate(proof: Presented, context: AuthContext) → Result<Principal, AuthError>` | 根据入口选择标准验证器。检查主体状态、有效期、地址策略、绑定与撤销。先完成适用的短时限流 |
| `authorize(subject: &Principal, action: Action, resource: &Resource) → Result<Grant, Denial>` | 核对所有者、资源范围、委托上限、合规版本和复验时效。自查、取回、删除、消费是独立动作 |
| `recheck(grant: &Grant, facts: &Authority, at: InstantUtc) → Result<(), Denial>` | 授权或组范围变化令旧许可失效，由写事务持共享版本锁复核。消费资格交给 ledger |
| `IdentityStore::apply(change: IdentityChange) → Result<IdentityResult, ChangeError>` | 锁主体和绑定，核对前态，同写版本、审计、失效事件及一次性默认授予意图 |
| `IdentityStore::load(selector: IdentityRef) → Result<Authority, LookupError>` | 只返回此次验证或授权所需事实。缓存仅用于定位和预检 |

1A 实现管理员、本人会话、组成员和受限访问。4A 加注册域名与配额、绑定与找回、通行密钥、再验证、具名管理授权、MCP 同意与撤销。默认权益只产生带来源编号的意图，由组合根调用账本用例防重。站点身份改变前须验证重新登记与恢复。通知邮箱与可恢复身份分开。

## 测试

用 [控制面权限表](../api.md) 生成允许与拒绝对。并发解绑最后两种恢复方式至少保留一种。重复绑定回调只产生一个授予来源。旧版缓存命中后停用用户，最终写入拒绝。撤销后列表、详情、导出、MCP 和对象取回都重新验权。余额耗尽仍可读取本人已付结果，过期或跨主体拒绝。核对 `server/middleware/api_key_auth.go`、`pkg/adminaccess` 与 `server/routes/mcp.go` 的不同入口。
