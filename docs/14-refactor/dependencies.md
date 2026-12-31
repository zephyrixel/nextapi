# PgStore 生产依赖清单

对应[实施计划 A1](../14-refactor-plan.md#二执行单位与过关条件)。基点与[业务规则清单](rules.md)一致。每行以原模块和方法名定位一个声明，第二列引用规则，第三列给出迁移去向。F 项的目标能力即同一行的用例，每个编号独立迁移。逐方法表只保留尚未从 PgStore 移除的声明。

## 构造与统计口径

- 审计基点有 72 个 PgStore 实现块、335 个实例方法（331 公开、4 非公开）和 9 个关联函数。F 收尾后旧 `PgStore` 有 0 个实现块和 0 个实例方法。其他接收者及模块私有函数不计入。
- `cli::run` 通过 `PgStorage::connect` 一次建池，拆分能力后装配 Application。旧存储与各能力共享指定池。G1 前仅在 `PgStorage` 中保留空的 `PgStore` 组装占位。异步块和宏归属所在 Rust 函数。
- A3 移除基点的 `mod::connect` 和 `media::image_stores`，旧方法调用分别从 4 处和 1 处降为零。前者由上面的工厂替代，后者的唯一调用方 `http/control/stores::stores` 经 ImageStores 子状态访问 `pg/image_stores::PgImageStores::list`，只读普通池，规则见 V4。管理命令仍在 media 中。
- `nextapi/src/http/` 按文件和函数去重，直接取应用存储字段的函数 **0** 个，`State<Services>` 参数 **170** 个，交集 **0**。基点分别为 296、289 和 226。字段统计包含传引用、跨行、self.app 和别名 services，排除请求中的两个同名布尔选项。
- 按逐方法表去重，直接调用 PgStore 方法的 HTTP 函数为 0 个。
- `integrations::routed` 只接收按名查询的 ProxyRoutes。测试文件按直接调用记录，postgres 的迁移探针直接用 SQLx。原始基点的 plan、finish 只被测试调用，import_batch、claim、complete 没有工作区调用者，仍须核对导出后逐项处置。
- 从仓库根运行 `python3 tools/m0/pgstore.py` 复核声明、逐方法调用者、A0 引用和两个差集。依赖见 [m0 工具清单](../../tools/m0/requirements.txt)，本项用到 `tree-sitter` 和 `tree-sitter-rust`。扫描遵循当前代码的接收者约定，当引入别名或改变调用形态时需同步复核语义。变更前另以 Rust 编译器类型解析交叉核对同名调用。

## A3 图片存储只读试点

- [连接工厂](../../crates/storage/src/pg/connections.rs) 只在启动时组装。普通、续租、结算、回调和恢复池的上限依次是 24、4、8、2、2。单元测试关闭普通池，要求查询句柄同步关闭，其余四池保持可用。
- [列表入口](../../crates/nextapi/src/http/control/stores.rs) 只提取 `State<ImageStores>` 与 `Admin`。用 `FromRef` 从根状态克隆[只读查询](../../crates/storage/src/pg/image_stores.rs)，无反向引用。运行 `cargo test -p storage` 覆盖连接约束和编译负例。另在处理函数内对解构得到的查询值临时调用 `retire_store`、`adjust`，均报 E0599。访问 `ordinary` 报 E0616。恢复原处理函数后编译通过。
- [管理端回归](../../tools/m1/p1.py) 在同一隔离场景检查普通用户读取返回 403、两个存储的字段与顺序、一次完成加两次取消只计一个对象，以及切换和退役后只返回原存储。沿用问题 35 的计数语义，不能由列表数推断允许退役。对照改造前后的 `export-contract`，`fixtures` 与 `embed-web` 两种构建各自的 149 条路径及类型定义均一致。

**连接数复核。** 对改造前后的 `fixtures` 调试构建各跑三轮，每轮从隔离库启动两个实例，管理员与普通用户分别登录。普通用户读取被拒绝后，管理员连续读取 32 次。每次从 `pg_stat_activity` 取客户端后端进程集合，排除观测连接，与首次管理员读取前的集合比较。旧构建三轮起始连接数为 10、8、10，新构建为 10、10、11。六轮各自的峰值和末值均与起始值相同，未出现新进程。启动时的绝对值会浮动，池共享另由关闭测试验证。

**本步回归。** 工作区通过 76 项，默认忽略的 3 项由隔离 PostgreSQL 入口另行执行，全部通过。finance、media、p1、p2 均通过。发布构建通过空库初始化、重复初始化、启动和存活、就绪检查。按 HTML 导航请求首页，响应及全部 124 个静态资源与本次前端构建逐字节一致。

## C1–C4 运行能力

对照 `047d356`，四个公开方法的旧调用在生产代码中从 5 处降到 0，集成测试从 26 处降到 0。移除 `PgStore::stage` 关联函数。在线、图片、批量图片和视频通过 `runs::stage` 借入同一事务，只有主调方提交。连接池沿用 A3 的配额。

| 现有入口 | 池 | 生产调用方 | 原 PgStore 调用数（生产 / 测试） |
|---|---|---|---|
| `PgAdmission::admit` | 普通 | `wait::admit` | 1 / 9 |
| `PgLeases::renew` | 续租 | `wait::queued`、`relay::keep_alive` | 2 / 2 |
| `PgOutputBinding::bind` | 结算 | `relay::forward` 首次流输出 | 1 / 1 |
| `PgHoldChanges::extend_hold` | 普通 | `relay::forward` 分段检查点，仅 fixtures | 1 / 14 |

HTTP 直接取存储字段的函数从 295 个降为 292 个。移出的是 `wait::admit`、`wait::queued` 和 `relay::keep_alive`。`relay::forward` 仍调用 `credit_observation`。

## D1–D6 存储接口

对照 `43ed971`，PgStore 公开实例方法从 318 降到 309。下表 9 个旧方法的直接调用合计从生产 24 处、测试 12 处降为零。HTTP 直接取存储字段的函数从 289 降到 285，根状态参数从 288 降到 287。C5–C10 已迁走的收尾、复核和恢复方法按该基点销项。

| 步骤 | 移除的 PgStore 方法 | 原调用数（生产 / 测试） | 现用能力与调用方 |
|---|---|---|---|
| D1 | `catalog`、`catalog_for`、`personalize`、测试专用 `plan` | 12 / 12 | 推理、计数、媒体和预览使用 PgCatalog。图片入队调用私有查询，批次直接借命令事务 |
| D2 | 无 | 0 / 0 | `gateway::chat::execution` 负责登记、复查和退票，`invoke/wait` 适配等待、续租与取消 |
| D3 | `adjust` | 1 / 0 | HTTP 和 MCP 共用调账解析与 `ledger::Adjustment`，PgAdjustments 复核管理版本 |
| D4 | `session` | 7 / 0 | 会话提取、联邦登录、实时指标和支付回跳使用 PgIdentity。签发后复用私有查询 |
| D5 | `place`、`place_order` | 3 / 0 | `create_order` 交给 PgOrders 执行 `commerce::Place`。只有新单带首次渠道动作 |
| D6 | `submitted` | 1 / 0 | `http/av/video::submit` 向 PgMediaJobs 交接已接受任务，轮询另验领取代次 |

[隔离入口](../../tools/m0/postgres.py) 同时运行[数据库边界](../../crates/storage/src/pg/tests.rs)与[排队用例](../../crates/storage/src/redis.rs)，覆盖单连接批次回滚及候选顺序、会话撤权、调账查重、商品下架后重放、并发日限额、并发绑定远端编号与退票。在临时副本中仅将 `Place::select` 的日限额放宽 200 个最小货币单位，并发用例因第二单未被拒绝而失败，原规则下通过。

工作区 88 项通过，默认忽略的 8 项在 PostgreSQL 18 和 Redis 上全部通过。finance、media、p1 通过。p2 首次暴露混合平台顺序丢失，改由 `pool` 按路由优先级稳定排序后，原断言和整套 p2 均通过。

## D7–E4 支付、媒体与主体

对照 `bc32c37`，PgStore 公开实例方法从 309 降到 280，HTTP 直接取存储字段的函数从 285 降到 255，根状态参数仍为 287。下表按旧声明和调用函数配对计数，重复调用合并。旧入口的直接调用均已移除。

| 步骤 | 旧声明数 | 原调用数（生产 / 测试） | 现用入口及事务 |
|---|---:|---:|---|
| D7 | 12 | 16 / 0 | 下单、通知、主动查单与退款由 [commerce](../05-implementation/crates/commerce.md) 编排。PgOrders、PgPayments、PgRefunds 分别提交订单、收款和退款，渠道调用在事务外 |
| D8 | 18 | 37 / 4 | 图片、批次和视频由 [MediaJobs](../../crates/gateway/src/media.rs) 编排。PgMediaJobs 复用普通池与结算池，执行器只取出站查询 ProxyRoutes |
| E2–E3 | 1 | 4 / 0 | `replay_admin` 取代裸查重。控制台与 MCP 写操作共用 WriteRequest，首次与重放均在事务内核对主体版本、委托和权限 |

[支付隔离用例](../../crates/storage/src/pg/tests/checkout.rs)核对取消后到账、并发通知和查询、并发退款与发送前中断。临时副本丢弃审批、派发、收款和退款结算的提交应答，仍只记一笔收款与一笔退款。仅移除 E1 的取消迟付条件，列表与详情的贯通断言即从 Late 变为 Paid。

[任务与命令用例](../../crates/storage/src/pg/tests.rs)覆盖单连接批次、远端首次绑定、过期领取、结果回滚、委托跨任务重放和旧版本拒写。E4 的阈值、模式、范围和未知事实与 [P2](../../tools/m1/p2.py) 的跨组裁决和阻断前后调用数互证。

本轮工作区 90 项通过。默认忽略的 10 项由 PostgreSQL 18 和 Redis 隔离入口执行，全部通过。默认构建、fixtures 下的 finance 和 media、embed-web 下的 P1 和 P2 均通过。

## F 第三批 · 主体与权益写命令

对照 `ce0483e`，PgStore 公开方法从 252 降到 227。下列 25 项的旧调用从生产 29 处、测试 1 处降到零。HTTP 直接访问旧存储字段的函数从 223 降到 196，根状态参数从 287 降到 259。

| 原模块 | 已迁方法 | 写能力 |
|---|---|---|
| accounts | rename | PgPersonalProfile |
| accounts | set_template、restore_template | PgMailTemplates |
| members | create_member、change_members、maintain_member | PgMemberAdmin |
| overview | change_rpm、set_enabled | PgMemberAdmin |
| identity | delegate | PgDelegations |
| profiles | save_profiles | PgProfileFields |
| affiliates | affiliate_rules | PgAffiliateRules |
| affiliates | cash_out | PgPayouts |
| community | publish、withdraw | PgAnnouncements |
| community | issue_voucher、revoke_voucher、edit_vouchers | PgVoucherAdmin |
| community | redeem | PgRedemptions |
| promotions | save_promotion、retire_promotion | PgPromotions |
| entitlements | subscribe、set_subscription、extend_subscription | PgSubscriptions |
| entitlements | add_limit、reset_account_limit | PgHardLimits |

以上命令共用普通池的 `command::begin` 或 `begin_admin`。个人改名、兑换和本人转余额校验主体版本，线下兑付及其他管理写另验权限。开通用户、核销兑换码和授予订阅的 3 个关联函数改为模块函数，只借入主调方事务。

## F 第四批 · 管理命令事务

对照 `38bd46b`，25 个公开方法的旧调用从生产 27 处、测试 0 处降为零。PgStore 公开方法从 227 降到 202，HTTP 直接取旧存储字段的函数从 196 降到 174，根状态参数从 259 降到 237。

| 能力 | 已迁方法 | 入口 |
|---|---|---|
| PgOperationCommands | request_backup、set_log、save_template、apply_template、change_report | HTTP 运维与探针模板 |
| PgMetrics | disable_rule、show_failures | HTTP 指标策略 |
| PgRebuild | rebuild、archive、rebuild_window | HTTP 钱包、操作和窗口维护 |
| PgTelemetry | save_ops、rebuild_minutes、clean_usage | HTTP 运维策略与清理 |
| PgSignals | set_rule、acknowledge | HTTP 告警管理 |
| PgProxies | save_proxy、delete_proxy、clear_limit | HTTP 代理管理 |
| PgManagement | edit_group、delete_group、clear_transient | MCP 管理工具 |
| PgGovernance | import_resources、shadow、set_account_policy、sample_costs | HTTP 资源与账号治理 |

写能力经普通池的 `command::begin_admin` 开启事务，各自提交。运维只读入口保留 PgOperations。工作区 91 项通过，另有 11 项由 PostgreSQL 18 和 Redis 隔离入口执行，全部通过。

## F 第五批 · 监控、报表与命令结果

26 个公开方法的旧调用从生产 34 处、测试 1 处降为零。PgStore 公开方法从 202 降到 176，HTTP 直接取旧存储字段的函数从 174 降到 151，根状态参数从 237 降到 206。

| 原模块 | 已迁方法 | 只读能力 |
|---|---|---|
| metrics | load、samples、distribution、system_events | PgMonitoring |
| signals | traffic、alerts | PgMonitoring |
| signals | signals、availability、user_failures | PgUserSignals |
| rebuild | notices | PgUserSignals |
| telemetry | ops_policy、cleanup_preview、cleanup_tasks | PgOperations |
| telemetry | traffic_buckets | PgTrafficReports |
| ledger | reconcile | PgReconciliation |
| rebuild | window_checks | PgReconciliation |
| rebuild | operation | PgOperationResults |
| command | replay_admin | PgOperationResults |
| governance | account_policy、cost_report | PgAccountReports |
| management | member_channels | PgMembers |
| management | platform_quotas | PgOverview |
| management | subscription_summary | PgEntitlements |
| management | member_details、subscription_detail、management_usage | PgManagementReports |

指标快照与实时流以 `Option<GroupId>` 区分全局和指定组。流量明细仍在同一只读快照中读取。HTTP 与 MCP 共用工作台、运营概览和用户分页结果，成本采样提交后与 CLI 共用查询。运维、财务、指标、信号和概览已清除根状态参数。

工作区 93 项通过，含错用主体 ID 和只读能力写入的编译负例。PostgreSQL 18 与 Redis 隔离测试 12 项全部通过，[新增断言](../../crates/storage/src/pg/tests.rs)覆盖空组与缺失组、本人消息先过滤后分页、跨主体查重隔离及旧版本重放拒绝。

## F 第六批 · 目录、路由与账号接入

对照 `053f5aa`，37 个公开方法的 45 处生产调用已全部改接，PgStore 公开方法从 176 降至 139。HTTP 直接取旧存储字段的函数从 143 降至 111，根状态参数从 206 降至 170。

| 原模块 | 已迁方法 | 能力 |
|---|---|---|
| routing | declares_model | PgCatalog |
| dispatch | dispatch_policy、error_rules | PgRouting |
| routing | routing_defaults、group_policy | PgRouting |
| tariffs | tariff、time_price | PgTariffs |
| profiles | scoped_candidates | PgCandidates |
| governance | export_resources | PgResourceInventory |
| proxies | proxy_routes、proxy_groups、proxy_quality | PgResourceInventory |
| monitor | monitor | PgAccountReports |
| oauth | authorization_status | PgAccountReports |
| monitor | egress | PgAccountEgress |
| oauth | inference_material | PgInferenceAccess |
| catalog | create_group、save_account | PgCatalogAdmin |
| catalog | add_price | PgPricing |
| dispatch | update_factors | PgPricing |
| tariffs | save_tariff | PgPricing |
| dispatch | update_dispatch | PgRoutingAdmin |
| routing | set_defaults、publish_routes、copy_group | PgRoutingAdmin |
| control | preview_schedule、schedule | PgAccountBatches |
| governance | preview_resources、reconcile_sample | PgGovernance |
| monitor | set_policy、sync_models | PgGovernance |
| oauth | authorize_account、revoke_authorization | PgAccountBindings |
| oauth | due_authorizations、claim_authorization、save_rotation、complete_check | PgAccountChecks |

HTTP 与 MCP 共用组和账号的列表、详情，以及创建组和编辑账号的写入逻辑。调度和资源导入预览写入快照。探测队列、领取、轮换与完成共用续租池，其余迁移项复用普通池。

[隔离用例](../../crates/storage/src/pg/tests/catalog_boundaries.rs)覆盖发布重放与版本冲突、候选顺序、预览后跨组拒绝整批更新、重复领取和解绑后拒绝回写。

## F 第七批 · 账号身份、订单投影与活动查询

21 个公开方法与 1 个关联函数的旧调用已改接，PgStore 公开方法从 139 降至 118。测试与启动入口统一使用 `PgIdentity`，订单投影使用 `PgOrders`，候选属性使用 `PgProfileFields`，活动查询使用 `PgPromotions`，路由默认组使用 `PgRouting`。

| 原模块 | 已迁方法 | 能力 |
|---|---|---|
| identity | migrate、initialize、preflight、rail_material、login、issue、logout、keys、create_key、change_key | PgIdentity |
| orders | order、cancel_order、orders、restore_fulfillment | PgOrders |
| profiles | fields、attributes | PgProfileFields |
| promotions | promotions、awards、promotion_reward、domain_users、award_promotion | PgPromotions |
| routing | default_group | PgRouting |

`accounting`、`contention`、storage 隔离用例和目录边界用例的身份调用已改接到 `PgIdentity`。默认工作区全目标检查通过，清单中的上述 22 行已删除。

## F 已落地批次补记 · 账户接入、MCP、媒体对象与查询

交接前已完成的批次已将账户邮件与因子、审计和公告阅读、系统配置、调度、MCP 会话、图片存储、对象结算、退款查询、用量查询和声音对象等方法接到对应能力。旧声明与旧调用已在本次清单复核中一并删除，工作区保留能力对象和组合根装配。

## F 已落地批次 · 治理、外部身份、审核、通知与支付

此前批次迁移 26 个公开方法。治理授权与 Grok 策略分别由 `PgGovernance`、`PgGrok` 持有，外部身份流程由 `PgOAuth` 持有，续租池上的暂停与复核由 `PgAccountChecks` 持有。审核使用 `PgModeration`，运维通知使用 `PgOperations`，支付流程与商品发布使用 `PgPayments`。探活由 `PgHealth` 从普通池独立提供，导入能力归 `PgImport`。HTTP、worker 和 invoke 只取得对应能力，未保留这些方法的 `PgStore` 入口。

## F 收尾 · 清空旧入口

本轮将剩余 36 个方法迁至 `PgPresence`、`PgMediaJobs`、`PgResets`、`PgAdmission`、`PgSearch`、`PgSignals`、`PgTelemetry` 和 `PgWork`。启动、HTTP、worker、邮件与集成测试均改取最小能力。`PgWork` 暂无生产调用者，保留为独立能力并完成导出核对。

## 条件编译与无生产调用

以上为源文件全集，保留宏、测试和受特性控制的调用。初次审计按调用点复核后，再按调用函数合并。默认构建在 storage 内有 128 处，在 nextapi 二进制有 444 处，原有集成测试另有 48 处。A2 新增的 tests/accounting::replay 原先使用 8 个方法，含重复及冲突验证共 10 处调用。A3 后建池改用 PgStorage，旧入口调用已清零。模拟收款查询和确认已转入 PgPayments，`rail_material` 由 `PgIdentity` 提供。

## 逐方法去向

F 清单已清零。旧 `PgStore` 实现块和方法均已移除，剩余 `PgStore` 仅作为待 G1 删除的空组装占位。

### 直接访问字段但无根状态参数

### 有根状态参数但未直接访问字段

- http/av/audio · stt
- http/av/audio · tts
- http/av/realtime · connect
- http/av/video · cancel
- http/av/video · content
- http/av/video · create
- http/av/video · delete_file
- http/av/video · file
- http/av/video · status
- http/av/video · upload
- http/av/voice · create
- http/av/voice · delete
- http/av/voice · detail
- http/av/voice · edit
- http/av/voice · list
- http/av/voice · preview
- http/boundary · enforce
- http/common · context
- http/common · origin
- http/control/accounts · bind
- http/control/accounts · change_password
- http/control/accounts · check_invitation
- http/control/accounts · check_promotion
- http/control/accounts · confirm_email
- http/control/accounts · domain
- http/control/accounts · end_all
- http/control/accounts · request_email
- http/control/accounts · unlink
- http/control/accounts · verify_session
- http/control/audit · compliance
- http/control/audit · confirm
- http/control/audit · get
- http/control/audit · list
- http/control/audit · policy
- http/control/audit · update_policy
- http/control/commerce · approve_refund
- http/control/commerce · cancel_order
- http/control/commerce · confirm_order
- http/control/commerce · create_order
- http/control/commerce · get_order
- http/control/commerce · list_admin_orders
- http/control/commerce · pending_refunds
- http/control/commerce · request_refund
- http/control/commerce · retry_fulfillment
- http/control/commerce · simulate_notice
- http/control/commerce · wallet
- http/control/community · export_vouchers
- http/control/community · list
- http/control/community · published
- http/control/community · read
- http/control/community · redemptions
- http/control/community · stats
- http/control/community · vouchers
- http/control/dispatch · rebuild
- http/control/factors · configure
- http/control/factors · status
- http/control/governance · authorizations
- http/control/governance · protocol
- http/control/growth · list
- http/control/growth · mine
- http/control/growth · profiles
- http/control/identity · create_key
- http/control/identity · create_session
- http/control/identity · end_session
- http/control/identity · get_key
- http/control/identity · list_keys
- http/control/identity · public_site
- http/control/identity · refresh_session
- http/control/identity · revoke_key
- http/control/identity · update_key
- http/control/members · identities
- http/control/moderation · action
- http/control/moderation · events
- http/control/moderation · preview
- http/control/moderation · probe
- http/control/moderation · publish
- http/control/moderation · status
- http/control/notifications · change
- http/control/notifications · list
- http/control/notifications · organizations
- http/control/notifications · remove
- http/control/notifications · unsubscribe
- http/control/notifications · verify
- http/control/passkeys · authenticate
- http/control/passkeys · enroll
- http/control/passkeys · list
- http/control/passkeys · login
- http/control/passkeys · register
- http/control/passkeys · remove
- http/control/passkeys · rename
- http/control/products · list
- http/control/products · publish
- http/control/promotions · get
- http/control/promotions · list
- http/control/promotions · uses
- http/control/publication · content
- http/control/publication · document_image
- http/control/settings · get_settings
- http/control/settings · update_settings
- http/control/stores · set_store
- http/control/stores · test_store
- http/control/subscriptions · admin
- http/control/subscriptions · list
- http/control/templates · get
- http/control/templates · preview
- http/control/templates · probe
- http/control/usage · diagnose_call
- http/control/usage · get_call
- http/control/usage · list_reviews
- http/control/usage · list_usage
- http/control/usage · resolve_review
- http/federation/mod · callback
- http/federation/mod · identities
- http/federation/mod · start
- http/federation/options · list
- http/federation/resets · get
- http/federation/resets · redeem
- http/health · ingress
- http/health · ready
- http/images/api · archive
- http/images/api · batch
- http/images/api · content
- http/images/api · create
- http/images/api · edit
- http/images/api · sync
- http/images/api · task
- http/images/console · change
- http/images/console · create
- http/images/console · download
- http/images/console · list
- http/inference/grok · policy
- http/inference/grok · set_policy
- http/inference/history · compact
- http/inference/models · count
- http/inference/models · embed
- http/inference/models · generate
- http/inference/models · get
- http/inference/models · list
- http/inference/models · response_tokens
- http/inference/objects · create
- http/inference/objects · interact
- http/inference/objects · list
- http/inference/objects · read
- http/inference/objects · update
- http/inference/search · alpha
- http/inference/search · connector
- http/inference/search · search
- http/inference/socket · live
- http/inference/socket · responses
- http/inference · infer
- http/inference · messages
- http/inference · responses
- http/inference · system_one
- http/inference · usage
- http/mcp/oauth · connections
- http/mcp/oauth · consent
- http/mcp/oauth · purge
- http/mcp/oauth · register
- http/mcp/oauth · remove
- http/mcp/oauth · resource
- http/mcp/oauth · revoke
- http/mcp/oauth · server
- http/mcp/oauth · token
- http/mcp · close
- http/mcp · message
- http/mcp · stream
- http/payment · notify
- http/payment · receive
- http/payment · wechat_callback
- http/payment · wechat_start
