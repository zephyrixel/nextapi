# storage · 原子操作与受限投影

[施工顺序](../README.md) · 1A–1E、2B、3B、5A · **直接依赖**　`core-types`、`access`、`ledger`、`pool`、`commerce`、`gateway`。

## 具体类型与端口

| 模块 | 实现或签名 | 范围 |
|---|---|---|
| `pg/connections` | `PgStorage::connect` | 启动时各建一个普通、续租、结算、回调、恢复池，连接上限依次为 24、4、8、2、2。组合根按消费者拆分能力，池句柄留在存储内部 |
| `pg/image_stores` | `PgImageStores::list` | 仅持有普通池句柄。按编号返回未退役的图片存储，统计已完成、发送中和排队中的对象。退役约束由管理命令独立校验 |
| `pg/identity` | `PgIdentity::load` | 只读普通池。会话未过期、用户启用且版本一致才返回 `access::Actor` |
| `pg/catalog` | `PgCatalog` | 按组、模型、计量规范和时点读取目录。个性化沿用会员倍率与亲和记录。批次入队的两项查询均借用命令事务 |
| `pg/catalog`、`pg/routing`、`pg/dispatch`、`pg/tariffs` | `PgCatalogAdmin`、`PgRouting`、`PgRoutingAdmin`、`PgTariffs`、`PgPricing` | 分开维护目录、路由和价格。发布按组版本校验，候选顺序与别名解析沿用调用路径 |
| `pg/control`、`pg/profiles` | `PgCandidates`、`PgAccountBatches` | 候选受主体和组范围限制。批量预览保存账号和版本，提交时锁定账号并重新核对完整范围 |
| `pg/monitor`、`pg/oauth`、`pg/proxies` | `PgAccountEgress`、`ProxyRoutes`、`PgInferenceAccess`、`PgAccountBindings`、`PgAccountChecks` | 普通池按账号读取出站策略、按名查询代理或变更绑定。续租池领取探测并按代次提交，解绑后旧结果失效 |
| `pg/runs` | `PgAdmission`、`PgOutputBinding` | 准入在普通池按[事务锁序](../transactions.md)执行，确认提交后才发许可。图片和视频入队借外层事务执行同一阶段。流式绑定在结算池原子选定本代输出来源 |
| `pg/slots` | `PgLeases` | 仅借续租池，等锁后复核调用及所有持有槽的期限，换号等待期间只续用户槽 |
| `pg/finish` | `PgHoldChanges`、`PgSettlement`、`PgReview`、`PgRecovery` | 扩额和复核使用普通池，在线收尾与交付确认使用结算池，到期恢复使用恢复池 |
| `pg/ledger` | `PgAdjustments::adjust` | 复用管理命令事务，锁定授权版本，核对原流水归属。调账、分录、余额与审计同提交 |
| `pg/command` | `Operation`、`Command`、`Write` | 已验主体提供标识、版本与来源。首次和重放均在查重前复核，管理写另查动作，MCP 按原委托和工具隔离操作号。审计与业务同提交 |
| `pg/accounts`、`pg/members`、`pg/identity`、`pg/profiles` | `PgPersonalProfile`、`PgMemberAdmin`、`PgDelegations`、`PgProfileFields`、`PgMailTemplates` | 个人改名只作用于命令主体。成员管理和权限委派分别授权，批改时成员与预期版本成对传入。创建成员在同一事务开通钱包与容量 |
| `pg/entitlements` | `PgSubscriptions`、`PgHardLimits` | 订阅授予和续期沿用同一订阅号，重放结果与审计指向该号。硬额度按调用授权、账号或平台锁定，重置保留原窗口 |
| `pg/community`、`pg/promotions`、`pg/affiliates` | `PgAnnouncements`、`PgVoucherAdmin`、`PgRedemptions`、`PgPromotions`、`PgAffiliateRules`、`PgPayouts` | 发券与兑换分权，注册和直接兑换共用事务内核销。返佣转余额只入本人钱包，线下兑付另验管理权限 |
| `pg/orders`、`pg/payments`、`pg/refunds` | `PgOrders`、`PgPayments`、`PgRefunds` | 普通池冻结报价、登记退款与派发。回调池确认到账、记录渠道结果。恢复池按动作号解冻或冲正 |
| `pg/media`、`pg/jobs`、`pg/batch`、`pg/production` | `PgMediaJobs` | 普通池提交创建与领取。结算池锁调用和任务，复核领取、应用结果与账务。提交未知按调用号和代次核实 |
| `read` | `calls(scope: ReadScope, filter, cursor) → Result<Page<CallView>, ReadError>` | 先按授权限制可见数据，再分页、汇总、导出。本人和管理视图显式选列 |
| `redis` | `RedisWaitRoom` 实现 `pool::WaitRoom` | 票据封装通知和退队清理。唤醒只触发重新准入 |
| `objects`、`migration` | `open(object: AuthorizedObject) → Result<BoundedStream, ObjectError>`，`import_batch(run, batch) → Result<Counts, ImportError>` | 文件按用途隔离，数据库保留关联和校验结果。导入按来源唯一映射与版本复核 |

授权材料的读取和刷新仅提供按身份、目的、版本收窄的操作，由组合根接到 providers。模型和支付 SDK 不进入存储层。SQLx 行映射、连接池、迁移和重试分类不穿出领域签名。

## 实现要点

1. 按 [建库批次](../database.md) 先打通真实查询与约束。普通准入不能耗尽续租、结算、回调和恢复的连接预算。将锁超时、条件不符、唯一冲突、提交未知分别映射。只有确认回滚且可安全重做的本地事务能在预算内重试。
2. Redis 按资源复用订阅。先订阅后登记，登记后再复核一次。脚本用服务端时间，进入顺序和到期点各一份同槽有序集合。清过期、按请求去重、验人数、登记或退票同步完成。释放提交后按空位唤醒队首，丢信号时最多在下一已知到期点补一次唤醒，受总截止点约束。
3. 快照带作用域、版本及新鲜度。限量合并同范围回源，丢失失效事件也要在写事务内复核。工作领取按到期点、编号取有限批，过期重新领取推进代次。对象上传与引用分开，未引用项到期清理。

## 集成测试

真实 PostgreSQL 双连接复现锁后旧快照、续期与新增竞争，再跑 16 连接最后一槽和同一结算。真实 Redis 验证双副本先释放后登记、重复退票、丢唤醒、队满和断连。注入领任务后崩溃、旧代次回写、上传成功引用失败、归档后重放。查询测试覆盖过滤前后计数、同时间游标、多主体不可见行。端到端门槛见 [验证](../verification.md)。
