# 已知工程问题

**审计结论（`960b236`）　架构重构紧迫。** 设计列出的 7 个存储接口均无生产实现，HTTP 层至少 226 个函数直接访问 `app.store`。计费预留和结算已有独立于领域计划的执行路径，订单筛选和排队唤醒也已出现跨模块的语义偏差。沿用这些路径扩展业务，领域契约和相应测试对新增行为的约束会继续减弱。

`Runtime` 和 `PaymentRail` 已接入生产调用，脱节集中在存储接口及部分业务模型。见 `http/inference.rs:495`、`http/inference.rs:527`、`payments/src/lib.rs:196`、`http/payment.rs:81`。

`http/`、`pg/` 分别指 `crates/nextapi/src/http/`、`crates/storage/src/pg/`。其余 Rust 路径省略 `crates/`，编号 SQL 文件位于 `crates/storage/migrations/`。

## 领域模型与模块边界

### 1. PgStore 集中承载多个业务域的操作（上帝接口）

`storage/src/pg/` 的 50 个文件为同一 `PgStore` 定义了 72 个 `impl` 块，共 335 个带 `self` 的方法（331 个公开）和 9 个关联函数。拆文件没有缩小依赖面，订单、调度、媒体等调用方仍依赖同一具体类型。见 `pg/mod.rs:55`、`nextapi/src/main.rs:37`。

### 2. 七个领域接口没有生产实现（推测性通用）

[存储设计](05-implementation/crates/storage.md#具体类型与端口)列出的 `IdentityStore`、`LedgerStore`、`CatalogStore`、`WaitRoom`、`Orders`、`MediaJobs`、`Runs` 均无生产实现。业务入口直接调用具体方法，领域命令变更时这些调用仍可通过编译。

| 领域契约 | 实际调用 |
| --- | --- |
| `Orders::place(Place)` | `PgStore::place_order` 接收通用命令、支付方式和报价列表。见 `pg/orders.rs:27` |
| `Runs::admit(Admission)` | `PgStore::admit` 接收计划、旧租约和计时对象。见 `pg/runs.rs:182` |
| `WaitRoom::join(WaitPlan)` | `RedisWaitRoom::join` 接收资源号、调用号和时长。见 `storage/src/redis.rs:142` |

### 3. 预留和结算另有一套生产实现（领域逻辑分叉）

`ledger` 定义了 `quote`、`reserve`、`settle`，生产链路没有消费其 `HoldPlan` 和 `PostingPlan`。准入用 `Rate::maximum` 和 `pg/reserve.sql` 预留，结算用 `Rate::charge` 和存储层 `post` 扣款。修改领域计划的计算规则不会同步改变实际扣款。见 `ledger/src/reserve.rs:57`、`ledger/src/posting.rs:155`、`pg/runs.rs:89`、`pg/finish.rs:143`。

### 4. 领域状态与生产状态各自演化（影子领域模型）

`gateway/src/plan.rs:29` 的 `CallState` 未参与生产状态读写，结算读取字符串。`commerce/src/receipt.rs:51` 按 `OrderState` 判断收款结果，订单接口从时间字段另算 `OrderStatus`，领域测试不覆盖接口的状态推导。见 `pg/finish.rs:12`、`http/control/commerce.rs:309`。

### 5. 存储接口丢失 ID 类型（原始类型偏执）

`core-types/src/id.rs:36` 定义了 16 种名义 ID，`earnings`、`load`、`account_limits` 却分别用 `i64` 接收用户、分组、账号 ID。三者互换仍能通过编译。见 `pg/affiliates.rs:87`、`pg/metrics.rs:40`、`pg/entitlements.rs:194`。

### 6. HTTP 处理函数依赖整个应用对象（依赖粒度过粗）

`Services` 是 `Arc<Application>`，包含存储、部署、队列、任务及多组并发控制对象。`http/` 下有 289 个 `State<Services>` 参数，其中直接访问 `app.store` 的函数分布在 48 个文件中。仅读取图片存储列表也依赖完整应用类型。见 `nextapi/src/main.rs:17`、`http/control/stores.rs:22`。

### 7. MCP 委托信息依赖任务上下文（隐式依赖）

`http/mcp.rs:248` 将绑定放入 Tokio 任务局部变量，`PgStore::begin` 通过 `guard` 隐式读取。相同写方法的事务前置条件取决于调用所在的异步作用域，方法签名没有体现这一依赖。见 `pg/mcp.rs:39`、`pg/mod.rs:212`。

### 8. 写事务的主体版本约束不统一（事务契约）

`begin_admin` 接收并复核主体版本，通用 `Command` 不携带该版本。普通写入中，`cash_out` 单独复核版本，`create_key` 以成员关系为写入条件。版本约束取决于具体方法。见 `pg/mod.rs:155`、`pg/affiliates.rs:157`、`pg/identity.rs:212`。

### 9. MCP 工具复用 HTTP 响应体（表现层耦合）

部分工具直接调用 Axum 处理函数。用量列表直接取结构化结果，账号详情等分支则把响应体按 1 MiB 上限收集后再解析 JSON，额外受 HTTP 状态、编码和大小限制。见 `http/mcp/tools.rs:228`、`http/mcp/tools.rs:352`、`http/mcp/tools.rs:416`。

### 10. 调度决策分散在多个模块（模块边界）

`pg/catalog.rs:560` 排序候选，`http/inference/routing.rs:241` 按路由重排，`pg/dispatch.rs:115` 再处理利润和亲和性。最终顺序依赖 `http/inference.rs:409` 的调用次序，单看 `pool` 的选择逻辑无法确定实际首选账号。

### 11. 分组调度约束跨层重复（领域建模）

两个布尔开关和一份可空提供方名单同时出现在请求、`DispatchPolicy` 和表列中。写入端校验提供方并去重，候选过滤集中在 `inference_accounts`，空名单排除全部候选、未设置则不限提供方，策略类型本身不表达这一区别。见 `http/control/dispatch.rs:99`、`pg/dispatch.rs:22`、`0104_dispatch_scope.sql:35`。

### 12. 存储查询直接定义响应格式（表现层耦合）

成员详情、订阅汇总、成本报表在 SQL 中用 `jsonb_build_object` 决定字段名和数值文本格式，返回 `Value`。字段改名或类型变化不会在调用处触发编译错误。见 `pg/management.rs:6`、`pg/management.rs:33`、`pg/governance.rs:281`。

### 13. 上游平台标识分散维护（霰弹式修改）

以 Grok 为例，同一平台在推理枚举及双向字符串映射、提供方枚举、上游名称映射、协议匹配和数据库平台表中分别登记。新增平台需要同步多处映射。见 `inference/src/target.rs:5`、`providers/src/oauth.rs:15`、`providers/src/profile.rs:24`、`providers/src/connector.rs:158`、`0070_platforms.sql:3`。

### 14. 状态与计费分支依赖字符串（字符串类型编程）

结算按字符串比较调用状态。`meter` 按操作名匹配计费维度，未匹配的名称与聊天同样返回总 Token 计量。新增操作遗漏映射时没有穷尽性检查，函数本身也不报错。见 `pg/finish.rs:356`、`http/control/catalog.rs:17`、`http/inference.rs:408`。

### 15. 核心事务依赖运行时 SQL（编译期检查缺口）

准入、占槽、结算分别跨 Rust 分支与 PostgreSQL 查询执行。这些路径使用 SQLx 运行时查询，编译器不核对迁移后的列名、参数及结果类型。见 `pg/runs.rs:48`、`pg/slots.rs:54`、`pg/finish.rs:187`。

### 16. 协议适配和请求执行职责集中（低内聚）

`providers/src/connector.rs:51` 同时承载模型校验、协议选择、请求编码和网络发送。`http/inference.rs:38` 同时承载计时、入口解析、调用编排和 `Runtime` 实现。

## 调度、传输与运行时

### 17. 共享容量的排队与唤醒标识不一致（资源归属）

子账号占用父账号的槽，满载时按父账号 ID 排队。换号和结束调用却按子账号 ID 唤醒，父账号队列可能错过释放通知，等到定时复查。见 `0080_resource_views.sql:8`、`pg/slots.rs:59`、`http/inference/wait.rs:60`、`http/inference.rs:637`。

### 18. 排队重试固定在原候选账号（调度利用率）

首次准入始终取候选列表第一个账号，容量满后按原计划重试，只有进入换号流程才取第二个。排队期间其他候选即使先释放容量，当前请求也不会重新选择。见 `gateway/src/chat.rs:112`、`pg/runs.rs:232`、`http/inference/wait.rs:100`。

### 19. 等待顺序不决定准入顺序（调度公平性）

新请求先尝试数据库准入，容量满后才加入 Redis 队列。队首收到唤醒后与新请求竞争，释放的名额没有为队首保留。见 `http/inference/wait.rs:58`、`http/inference/wait.rs:100`、`pg/runs.rs:295`。

### 20. 路由过滤对候选列表反复线性查找（算法复杂度）

`resolve` 先按路由收集可用账号，再逐个调用 `allowed.contains` 判定排除项。即使只有一条路由且全部账号可用，排除阶段仍需O(n²) 次 ID 比较。见 `http/inference/routing.rs:241`。

### 21. 准入事务可超过调度期限（超时传播）

40 秒截止时间约束本地信号量和排队等待，未包住 `store.admit`。连接池的 8 秒只限制获取连接，应用未为该事务设置语句或锁等待超时。见 `http/inference/wait.rs:31`、`pg/mod.rs:134`、`pg/slots.rs:13`。

### 22. 持续输出的推理仍受固定总时限约束（超时策略）

从 `invoke` 开始计时，规划、排队与转发共享 120 秒。流式首帧最多等待 60 秒，收到数据帧后最多再等 50 秒，两者都不能越过总截止时间。见 `http/inference.rs:381`、`http/inference/relay.rs:283`、`http/inference/relay.rs:361`。

### 23. Redis 订阅结束后就绪状态无法自愈（故障恢复）

订阅流结束时读取任务唤醒等待者后退出，没有重订阅路径。`ping` 和 `join` 发现任务已结束就返回不可用，Redis 恢复后该进程仍无法通过就绪检查。见 `storage/src/redis.rs:42`、`storage/src/redis.rs:142`、`http/health.rs:8`。

### 24. 推理 WebSocket 缺少存量连接预算（容量控制）

Responses 和 Live 有握手限速、帧大小限制及 90 秒单次接收超时。连接在两次推理之间不占调用许可，也没有独立的连接数上限或最长连接时限。见 `http/inference/socket.rs:30`、`http/inference/socket.rs:92`。

### 25. 数据库连接预算固定（部署配置）

`PgStore::connect` 将普通、续租、结算、回调、恢复五池上限固定为 24、4、8、2、2。每个实例的上限合计 40，随副本数线性增加，部署配置不能调整各池配额。见 `pg/mod.rs:119`。

### 26. 通用请求体上限限制大输入（协议兼容性）

默认请求体上限为 256 KiB，压缩请求在解压前后分别受限，内嵌图片、长上下文和大型工具定义共用该额度。图片编辑单独允许 8 MiB 图片及 16 KiB 表单开销。见 `http/boundary.rs:15`、`http/boundary.rs:203`、`http/mod.rs:370`、`http/mod.rs:464`。

### 27. 账号信号量按历史账号数驻留（资源生命周期）

`AdmissionLanes` 首次遇到账号 ID 时将信号量插入进程级映射，调用结束只归还许可，账号停用或移除后没有条目淘汰路径。见 `http/inference/wait.rs:11`、`nextapi/src/main.rs:49`。

## 订单、退款与订阅

### 28. 订单落库后可能没有渠道订单（支付状态机）

非微信 JSAPI 的外部订单先提交本地记录，再请求渠道。渠道创建报错被当作待付处理，重放同一操作不会再次创建。若首次发送前中断，查单也无法补建，订单可一直待付至过期。见 `pg/orders.rs:33`、`http/control/commerce.rs:38`、`http/payment.rs:80`。

### 29. 未发出的退款可能持续占款（故障恢复）

`claim_refund` 先提交 `dispatched_at`，之后才读取渠道配置并发送。中途失败后只查不发，15 分钟后可转入复核，但无明确渠道结果时仍保留冻结额。见 `pg/payments.rs:175`、`http/payment.rs:200`、`pg/refunds.rs:154`。

### 30. 订单状态过滤与返回值不一致（查询语义）

管理端按是否有付款时间过滤，响应另算取消、过期和迟付。筛选 `pending` 会包含已取消和已过期的未付款订单，筛选 `paid` 会包含 `late`。见 `http/control/commerce.rs:242`、`pg/orders.rs:251`、`http/control/commerce.rs:316`。

### 31. 订单总额与退款申请使用不同基数（金额口径）

外部订单展示渠道实付额，退款申请按美元入账额（本金加赠送）换算，且必须整除。本金与实付均为 1,000 美分、赠送 100 美分时，按订单总额申请退 1,000 美分会被拒绝，全部退回对应的申请额是 1,100 美分。见 `pg/orders.rs:88`、`pg/orders.rs:123`、`pg/refunds.rs:47`、`pg/payments.rs:178`。

### 32. 等长订阅因续费分段获得不同日额度（时间窗口）

一天的订阅只有一个额度窗口，多天订阅在当地午夜切窗，首尾不足一天的窗口也各有完整额度。以 UTC 14 时起算、日额度 10 为例，一次购买两天产生 3 个窗口共 30，连续两次各买一天产生 2 个窗口共 20。见 `pg/entitlements.rs:128`、`pg/entitlements.rs:149`。

## 图片任务与存储

### 33. 图片入队事务重复借用同一连接池（资源争用）

`enqueue_batch` 持有普通池事务时，`catalog_for` 和 `personalize` 又分别从普通池查询。并发事务可能各持一条连接，耗尽池后同时等待第二条，直至超时。见 `pg/media.rs:33`、`pg/catalog.rs:512`、`pg/dispatch.rs:130`。

### 34. 图片发送与在线推理分开计算并发（容量口径）

图片入队时申请并释放用户和账号槽，实际发送时按同一容量所有者是否已有发送中任务判定，不再占用通用槽。在线推理与图片发送可以同时使用同一账号，通用槽统计不含发送中的图片任务。见 `pg/media.rs:68`、`pg/media.rs:84`、`pg/media.rs:89`、`pg/slots.rs:86`。

### 35. 图片存储对象数不能反映退役阻塞项（状态口径）

`image_stores` 只统计已完成、排队和发送中的任务，`retire_store` 还检查待复核任务。已停用的存储仅剩待复核任务时，列表显示零对象，退役仍返回冲突。见 `pg/media.rs:152`、`pg/media.rs:273`、`pg/media.rs:311`。

### 36. 图片任务领取失败被当成空队列（可观测性）

图片工作线程将领取失败和无任务合并为休眠分支，批处理轮询也只区分是否成功取到任务。持续查询失败时，这两个分支均不记录领取错误。见 `nextapi/src/media.rs:82`、`nextapi/src/media.rs:148`。

## 报表、运维与验证

### 37. 系统事件翻页遗漏同一时刻的记录（游标分页）

查询按时间、来源、资源排序，翻页只接收严格早于指定时间的记录。101 条同一时间的事件，首页取 100 条，以末条时间续查返回 0 条。见 `pg/metrics.rs:119`、`http/control/metrics.rs:233`。

### 38. 流量报表静默截断（聚合完整性）

接口允许查询 31 天，聚合后按时间倒序仅取 1,000 行，返回数组没有续页或截断标记。一天内每分钟均有数据时，按分钟汇总会缺少最早的 440 个时间桶。见 `pg/telemetry.rs:98`、`pg/telemetry.rs:125`、`http/control/operations.rs:46`。

### 39. 平台分布按分组默认渠道归类（统计归因）

`distribution` 从分组渠道取平台，忽略路由适配器和实际尝试账号。复合分组跨平台执行时，请求量、用量及各次尝试的成本都归到默认渠道。见 `0080_resource_views.sql:71`、`pg/metrics.rs:64`。

### 40. 入口拒绝计数可能丢失或跨分钟（遥测准确性）

后台任务先推进已上报计数，再写数据库，写入失败后该批差值不会重报。分钟归属使用写入时间，跨分钟采集的拒绝事件会一起计入后一分钟。见 `nextapi/src/operations.rs:47`、`pg/telemetry.rs:150`。

### 41. 后台维护任务共用串行执行链（故障隔离）

同一个定时循环依次执行媒体清理、审计清理、审核记录过期、入口计数上报、分钟聚合和邮件投递。任一慢操作都会推迟后续任务及下一轮维护。见 `nextapi/src/operations.rs:47`。

### 42. 事务发件箱只写不消费（数据生命周期）

控制操作、调用结算、充值和退款均写入 `outbox`，仓库内没有对应的消费、归档或清理路径，事件随业务量累积。见 `pg/mod.rs:237`、`pg/finish.rs:207`、`pg/orders.rs:227`、`pg/refunds.rs:191`。

### 43. 持续集成未覆盖发布特性和业务回归脚本（验证覆盖）

`.github/workflows/m0.yml:17` 使用默认特性检查和测试工作区，另跑迁移与并发测试。流程未编译启用 `embed-web` 的发布配置，也未运行 `tools/m1/finance.py` 等业务回归脚本。见 `nextapi/Cargo.toml:61`、`nextapi/build.rs:6`、`tools/m0/postgres.py:7`。
