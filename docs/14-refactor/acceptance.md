# G 段退出验收

[重构计划](../14-refactor-plan.md#四退出与后续演进) · [组合根](../05-implementation/crates/nextapi.md) · [存储边界](../05-implementation/crates/storage.md) · [账务基线](accounting.md)

## 构造与权限

以 F 收尾 `91c28bd` 为对照。旧实例方法、`Application.store` 和 HTTP 直接调用在 F 已清零。G1 删除剩余的 `PgStore` 定义、导出与 `PgStorage.store`。HTTP 的 `State<Services>` 参数由 170 降至 0。根状态只在装配、路由和提取时可见。

| 入口 | 生产路径与边界 |
|---|---|
| 启动 | `composition` 调用 `PgStorage::connect`，每次启动各建一个普通、续租、结算、回调、恢复池。`capabilities_share_their_assigned_pools` 验证限额、共享和隔离 |
| HTTP | `control/stores::stores` 只提取 `PgImageStores`。下单通过 `Checkout` 取得订单、收款和渠道配置 |
| MCP | `mcp/tools::invoke` 和 HTTP 共用 `usage_page`、`adjust` 等结构化结果。工具独立编码，无 HTTP 响应体回读 |
| CLI | `composition::maintenance` 核对安装状态后只交出 `PgAccountReports` 和 `PgTelemetry`。利润预览与 HTTP 共用 `cost_report` |
| 后台 | `workers::refresh` 使用分派和信号能力，`workers::refunds` 与 HTTP 共用 `ProcessRefund::execute`。恢复监督只持有 `PgRecovery` |

工作区依赖检查覆盖 13 个包、39 条边和 6 个反例。抽查 `composition`、`bootstrap`、`lifecycle`，计价、调度、业务授权、状态迁移和 SQL 均留在各自实现。隔离副本中从 HTTP 访问根私有字段报 E0616，提取 `PgStorage`、`PgPool` 或 `PgSettlement` 均报 E0277。存储包另有 10 个常驻编译负例。

## 七项契约

| 原接口 | 生产消费者与去向 |
|---|---|
| `Runs` | 删除平行契约。`gateway::Invoke` 经 `invoke/wait`、`invoke/relay` 使用 `PgAdmission`、`PgLeases`、`PgOutputBinding` 和 `PgSettlement` |
| `CatalogStore` | 推理计划向 `PgCatalog::catalog_for` 查询，图片批次在命令事务内借用目录查询 |
| `WaitRoom` | 保留收窄后的 `pool::WaitRoom`。等待循环消费 `RedisWaitRoom` 的票据，唤醒后重新准入 |
| `LedgerStore` | HTTP 和 MCP 的 `adjust` 共用 `ledger::Adjustment` 与 `PgAdjustments::adjust` |
| `IdentityStore` | `User`、`Admin` 提取器通过 `PgIdentity::load` 取得主体 |
| `Orders` | `PlaceOrder::execute` 通过 `OrderWriter` 调用 `PgOrders::place`。收款确认由 `PgPayments` 承接 |
| `MediaJobs` | 视频入口调用 `gateway::MediaJobs::submit_video`，通过 `VideoQueue::handoff` 交给 `PgMediaJobs` |

## 领域变异

每次只改一条领域规则，测试期望和 SQL 不变。恢复原文件后用同一输入复验。

| 规则 | 隔离变异 | 实际失败点 |
|---|---|---|
| `ledger::reserve` | 计价上限加一 | `accounting` 钱包准入 `lines` 为 4.125，期望 3.75 |
| `ledger::settle` | 客户计价误用账号倍率 | `accounting` 钱包结算 `calls` 为 0.60，期望 1.50 |
| `OrderState::at` | 观察时间晚于付款时间即误判迟付 | `finance::refunds` 中同一订单的详情与管理列表未满足 `paid` 断言 |

## 隔离验证

- PostgreSQL 18 与 Redis 上，变异前后各执行 `accounting`、`contention`、`postgres` 和 12 个存储与队列用例。钱包、订阅、仅计量三种模式各重放两次，核对准入、结算、重复提交和迟到复核，快照一致。
- 无 HTTP 时，`invoke_without_http` 覆盖成功与中断，`payment_and_refund_replay` 覆盖取消后到账和退款重放，`media_handoff_and_uncertain_submission` 覆盖任务交接与未知结果。
- 在隔离副本的下单用例中，写入前和提交前分别中止，订单、操作、审计、分录和收款记录数均未变。丢弃提交应答后按操作号核实，重放返回同一订单。订单、操作、审计各新增一条，未重复发起渠道动作。
