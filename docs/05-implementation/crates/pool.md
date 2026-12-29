# pool · 可解释路由与等待

[施工顺序](../README.md) · 1A、1D、3A · **直接依赖**　`core-types`、`inference`。

## 先分清四种归属

`Group` 给出销售范围，`Channel` 决定模型映射和策略引用，`Account` 代表可选视图，`CapacityId` 标明实际共享上限。父子视图共享身份故障和约定容量，分开记录独立额度。`Binding` 是带所有者、调用身份、组、操作、原账号与到期点的强约束。`Affinity` 只表达短期偏好。目录只存授权引用与版本。

| 模块与签名 | 规则 |
|---|---|
| `catalog::validate(change, current) → Result<RevisionPlan, Violations>` | 先解出变更后的完整配置，检查组权限、能力、代理范围、共享容量、回退环与禁用引用，预览和保存共用 |
| `CatalogStore::snapshot(scope, revision) → Result<Snapshot, CatalogError>` | 不可变的组、路由、能力和资源视图。版本不符回源，提交以库内最新事实为准 |
| `resolve(request: &RouteRequest, view: &Snapshot) → Result<Route, NoRoute>` | 先验公开名和强归属。匹配次序为精确、指定端点、更长前缀、较小优先值、较小记录号。只有显式混用池可合并多平台 |
| `check(target: &Target, facts: &Facts, margin: Margin) → Result<(), Exclusion>` | 先排除能力、隐私、接入、禁用、冷却、代理和额度不符者。需利润门槛而无法计算时拒绝。金额由外部提供 |
| `rank(route: &Route, eligible: Eligible, load: &Samples, call: CallId) → Candidates` | 普通亲和优先，再按管理优先级、负载比例、健康惩罚、最久未用和按调用稳定分散排序。结果附比较依据 |
| `WaitRoom::join(plan: WaitPlan) → Result<WaitTicket, WaitError>`，`wait(ticket, deadline) → Result<Wake, WaitError>`，`leave(ticket) → Result<(), WaitError>` | 登记、通知、退票仅协调时机。被唤醒再走事务，超时、取消和队满分别报告 |

`routing` 对回退组返回需重新授权与计价的目标，由网关保留访问集合。`health` 按账号、模型、代理分别保存原因、观察时刻、恢复点和解除依据。主动探测有独立预算。`decision` 记录命中规则、缺口、候选与排序因子，管理投影按权限裁剪。

## 验收顺序

1. 1A 以旧 `service/composite_route_resolver.go:198` 的比较条件构造两两冲突样本，乱序输入结果不变。预览后禁用首选，实取必须排除。强绑定禁用返回明确原因。
2. 1D 验证满载、过期票、丢通知与重复唤醒。同一请求只登记一次，获票不等于获槽。空闲路径无额外等待。见 [等待实现](storage.md)。
3. 3A 增一兼容平台，不增加排序分支。测多平台歧义、客户明示端点、独立冷却、母身份失效、受控代理回退、内容拦截不记健康失败。对照 `server/routes/composite_platform_test.go` 的路径模型、实时会话和多段上传样本。
