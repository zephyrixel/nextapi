# PostgreSQL · 表、约束与演进

[总计划](README.md) · [事务协议](transactions.md) · [历史导入](migration.md)

由 storage 管理显式 SQL 迁移，发起用例决定同一提交内的事实。以下按首次需要的批次列最小键和访问路径。括号内是列组，唯一约束的所有业务维度默认非空。金额和引用不藏在扩展字段里。

## D1 · 1A 身份、资源与价目

| 表 | 强制关系与约束 | 读写路径 |
|---|---|---|
| `users`、`identities`、`sessions` | 身份唯一 (issuer, subject)，用户有状态及授权版本，会话引用用户、验证级别、失效点与撤销代次 | 按用户查有效会话。身份收缩与版本更新同写，停用保留主体 |
| `grants`、`memberships` | 授权记录主体、用途、校验摘要、范围、到期、状态和版本。成员唯一 (user_id, group_id) | 调用、管理、委托分用途查验。先建组再落成员关系 |
| `groups`、`channels`、`routes` | 有独立配置版本。规则含端点、匹配种类、公开名、目标、优先级和启用状态 | 按组与版本读取完整规则集，排序用稳定编号破同分 |
| `accounts`、`account_groups`、`proxies` | 关联唯一 (account_id, group_id)。账号引用共享身份、实际容量、可选代理、独立额度维度和能力版本 | 组到账号建反向索引。共享身份的刷新代次单独存储。删除前核对在用归属 |
| `prices`、`capacity` | 价格版本只追加。容量主键 (kind, resource_id)，ceiling 非负 | 按价源和版本定位。有限维度无行拒绝，零停发，不限维度不申请 |
| `operations`、`audit`、`outbox` | 控制动作唯一 (principal_id, operation, operation_id)，保存指纹和结果引用。事件按来源动作与种类唯一 | 敏感修改同写审计和失效事件，审计按操作者、时间、编号检索 |

## D2 · 1B 先能入账

| 表 | 关键约束 | 并发或恢复入口 |
|---|---|---|
| `wallets` | 唯一 (owner_id, currency)，booked 可负，held 非负。可用额实时相减 | 资金来源行预建或唯一创建后锁读。不得限定 held 小于等于 booked |
| `settlements`、`entries` | 结算唯一 (business_kind, business_id, fee_kind)，含规范指纹和结果。流水唯一 (settlement_id, line_no)，记录资金账户、单位、带符号变动和可选原行 | 原业务号查重。用户账单按账户、发生时间、编号。冲正引用原行且有新操作号 |
| `orders`、`receipts`、`fulfillments` | 外部订单号唯一，原实例、金额、币种和产品快照不可变。收款唯一 (instance_id, transaction_id)，履约唯一 (order_id, benefit_id) | 锁订单确认应收与交易归属，额外实收转核对。按订单读取所有发放项 |
| `work` | 唯一 (action_kind, business_id, step)，状态、可领取时间、所有者、代次、租期与尝试数 | 待领按 (available_at, id)，已领按 (lease_until, id) 建部分索引。重试同一动作更新进度 |

## D3 · 1C–1D 真实调用

| 表 | 键与关联 | 读写路径 |
|---|---|---|
| `quotes`、`calls` | 报价固定规则、时点、资金来源与原价项。调用保存主体、调用身份、组、操作、报价、状态、代次、期限和可空输出来源 | 按 (user_id, created_at, id) 倒序查账，按非终态和期限恢复。可幂等创建另关联操作号 |
| `attempts`、`observations` | 唯一 (call_id, ordinal)，有执行权的尝试对 call_id 建部分唯一索引。观察唯一 (attempt_id, dimension, evidence_no)，含单位、模式、可信来源与完整性 | 先终止旧执行权再写新尝试。以 (call_id, attempt_id) 校验输出归属，避免指向其他调用。证据编号与上游可选序次分列 |
| `slot` | 主键 (kind, resource_id, holder)，引用 capacity，含 generation、expires_at、hold_until_confirmed | (kind, resource_id, expires_at) 支持有效成员计数，另检查隔离项。持有者编号从同一空间分配，调用、尝试、会话不碰撞 |
| `rpm_buckets` | 唯一 (scope_kind, scope_id, minute_start)，非负计数 | scope_id 指用户、用户组关系或实际账号计数主体。使用同一次数据库取时，按稳定顺序条件递增 |
| `holds`、`hold_lines` | 预留有业务归属、状态、责任方、到期与最长占用点。明细唯一 (hold_id, line_no)，每行只指向一个资金或额度来源 | 活跃状态按到期点索引，按来源复算占用。钱包与额度同口径的占用不能相加当实扣 |
| `usage_lines`、`reviews` | 用量关联结算及尝试，保留单位、价源、规则版本和费用拆分。案件关联业务号、证据、责任人和下次核实时间 | 用量明细可按时间分区，结算唯一性留在非分区表。开放案件按到期点读取 |

## D4–D6 · 后续扩展

- **2A–2B**　增加 `subscriptions` 和 `quota_windows`。锁定用户组订阅根，期间历史独立保存。窗口唯一 (scope_kind, scope_id, dimension, starts_at, generation)，保留时区、锚点、截止点、上限、已用与占用。扩展明细到原窗口外键。保留旧去重命名空间，当前结算主键不按日期轮换。
- **3A–3B**　`bindings` 唯一 (resource_kind, platform_scope, external_id)，另查所有者、组、调用身份和到期。`jobs`、`items`、`objects` 保存原句柄、完成规则、保留期、所有者与引用。条目唯一 (job_id, item_no)，外部自定义编号在批内唯一。实时按会话与轮次防重。
- **4A–4B**　`refunds` 以退款操作号唯一，关联原交易，区分请求额、未决额、实退与扣回项。实例、套餐和商户快照可追溯。绑定、邀请、兑换、转出和提现按各自来源动作唯一。配置按域和版本更新，聚合按来源、时区、时间桶及维度唯一。
- **5A**　在独立暂存区建立批次、编号映射、例外与分区交接记录。历史事实只读，禁止向运行表直接覆盖导入。

## 每批如何验收

1. 内部编号用正 bigint，外部可见编号独立唯一。时间点用 timestamptz，规则另存时区，区间左闭右开。金额用 `numeric(28,8)`，渠道用整数最小单位与币种。应用在绑定 SQL 前检查精度、范围与零值。仅给不可变快照和有限扩展使用带版本 JSON。
2. 先建被引用表再加外键。循环引用如调用与输出尝试，先以空来源建调用，落尝试后按同调用的复合键绑定。资金关联禁止级联删除。状态更新同时检查前态、代次和影响行数，零行区分重放与过期执行者。
3. 每批分别从空库和上一版本升级，二次执行迁移器只核版本与校验值。构造重复活动尝试、孤立明细、错误币种、过期任务与旧代次完成，分别验证数据库约束或领域拒绝。用合成分布核对分页、过期领取和单热账号的查询计划、等待和写放大。
4. 发布按扩展、分批回填、校验、切读、过回退期再收缩。在线大表索引单独登记非事务步骤和中断清理方式。回退先验证旧应用可读新增状态。不得以删除流水表或清空防重事实恢复旧版本。
