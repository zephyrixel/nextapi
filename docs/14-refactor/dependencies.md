# PgStore 生产依赖清单

对应[实施计划 A1](../14-refactor-plan.md#二执行单位与过关条件)。基点与[业务规则清单](rules.md)一致。每行以原模块和方法名定位一个声明，第二列引用规则，第三列给出迁移去向。F 项的目标能力即同一行的用例，每个编号独立迁移。逐方法表只保留尚未从 PgStore 移除的声明。

## 构造与统计口径

- 审计基点有 72 个 PgStore 实现块、335 个实例方法（331 公开、4 非公开）和 9 个关联函数。D6 后有 69 个实现块、311 个实例方法（309 公开、2 非公开）和 7 个非公开关联函数。其他接收者及模块私有函数不计入。
- `cli::run` 通过 `PgStorage::connect` 一次建池，拆分能力后装配 Application。旧存储与各能力共享指定池。CLI 维护入口、bootstrap、integrations 和 http/federation/checks 仍使用 PgStore。异步块和宏归属所在 Rust 函数。
- A3 移除基点的 `mod::connect` 和 `media::image_stores`，旧方法调用分别从 4 处和 1 处降为零。前者由上面的工厂替代，后者的唯一调用方 `http/control/stores::stores` 经 ImageStores 子状态访问 `pg/image_stores::PgImageStores::list`，只读普通池，规则见 V4。管理命令仍在 media 中。
- `nextapi/src/http/` 按文件和函数去重，直接取应用存储字段的函数 **285** 个，`State<Services>` 参数 **287** 个，交集 **222**，两侧独有 **63** 和 **65**。基点分别为 296、289 和 226。字段统计包含传引用、跨行、self.app 和别名 services，排除请求中的两个同名布尔选项。
- 按直接调用 PgStore 方法统计为 284 个 HTTP 函数。字段与方法两种口径不同，如 `http/av/mod::client` 仅传引用，`http/federation/checks::probe` 直接使用传入的 PgStore。
- `integrations::{routed,credentials}` 消费的能力分别见 proxy_route 与 inference_material。传递引用的入口仍须随迁。测试文件按直接调用记录，postgres 的迁移探针直接用 SQLx。原始基点的 plan、finish 只被测试调用，import_batch、claim、complete 没有工作区调用者，仍须核对导出后逐项处置。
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
| D2 | 无 | 0 / 0 | `http/inference/wait` 通过 WaitRoom 登记、等待、退票。RedisWaitRoom 隐藏通知对象 |
| D3 | `adjust` | 1 / 0 | HTTP 和 MCP 共用调账解析与 `ledger::Adjustment`，PgAdjustments 复核管理版本 |
| D4 | `session` | 7 / 0 | 会话提取、联邦登录、实时指标和支付回跳使用 PgIdentity。签发后复用私有查询 |
| D5 | `place`、`place_order` | 3 / 0 | `create_order` 交给 PgOrders 执行 `commerce::Place`。只有新单带首次渠道动作 |
| D6 | `submitted` | 1 / 0 | `http/av/video::submit` 向 PgMediaJobs 交接已接受任务，轮询另验领取代次 |

[隔离入口](../../tools/m0/postgres.py) 同时运行[数据库边界](../../crates/storage/src/pg/tests.rs)与[排队用例](../../crates/storage/src/redis.rs)，覆盖单连接批次回滚及候选顺序、会话撤权、调账查重、商品下架后重放、并发日限额、并发绑定远端编号与退票。在临时副本中仅将 `Place::select` 的日限额放宽 200 个最小货币单位，并发用例因第二单未被拒绝而失败，原规则下通过。

工作区 88 项通过，默认忽略的 8 项在 PostgreSQL 18 和 Redis 上全部通过。finance、media、p1 通过。p2 首次暴露混合平台顺序丢失，改由 `pool` 按路由优先级稳定排序后，原断言和整套 p2 均通过。

## 条件编译与无生产调用

以上为源文件全集，保留宏、测试和受特性控制的调用。初次审计按调用点复核后，再按调用函数合并。默认构建在 storage 内有 128 处，在 nextapi 二进制有 444 处，原有集成测试另有 48 处。A2 新增的 tests/accounting::replay 原先使用 8 个方法，含重复及冲突验证共 10 处调用。A3 后建池改用 PgStorage，余下 7 个方法、9 处调用。以下 5 处旧存储调用只随 `fixtures` 编译，计入源码清单，单独验证源码开关。只用测试或模拟渠道验证不能证明生产入口已接通。

| 方法 | 仅在 fixtures 下的调用函数 |
|---|---|
| rail_material | cli::run |
| capture | http/control/commerce::confirm_order |
| confirm | http/control/commerce::confirm_order、http/payment::receive |
| simulate_capture | http/control/commerce::simulate_notice |

## 逐方法去向

默认公开实例，内表示非公开，关联表示无 self。声明相对 `storage/src/pg/`，调用者相对 `nextapi/src/`，前缀 pg/ 和 tests/ 分别指存储实现和 nextapi 集成测试。同一调用者的多次调用合并。begin 和 begin_admin 的高频调用用事务列反查，命令各行含先查目录的命令，不含二选一的 cash_out。

- 普、续、结、回、恢依次为普通、续租、结算、回调、恢复池，现有上限依次为 24、4、8、2、2。借入或转调行列出实际池，不表示另借连接。
- 本方法表示该行方法主调显式事务。命令与管理分别由该方法调用 begin 与 begin_admin 并通过 Write 提交。借入复用调用者的事务，接管提交表示接收事务所有权并负责最终提交。
- 独立表示无显式外层事务，各 SQL 独立执行，包括只读和单语句写。转调须继续看被调行。当前的跨池、二次借池及提交后读取分别标注。

| 声明 | 规则与用例 | 去向 | 池 | 事务主调方 | 直接调用者 |
|---|---|---|---|---|---|
| accounts::challenge | X2 身份因子 | F-accounts-challenge | 普 | 独立 | http/control/accounts::queue |
| accounts::due_mail | R4 邮件投递 | F-accounts-due_mail | 恢 | 独立 | mail::deliver |
| accounts::delivered_mail | R4 邮件投递 | F-accounts-delivered_mail | 恢 | 独立 | mail::send |
| accounts::register_email | X2 主体管理 | F-accounts-register_email | 普 | 本方法 | http/control/accounts::confirm_email |
| accounts::provision_user 内 关联 | X2 主体管理 | 用户开通事务内部函数 | 普 | 借入 | pg/accounts::register_email、pg/identity::initialize、pg/members::create_member、pg/oauth::external_login |
| accounts::verify_login | X2 身份因子 | F-accounts-verify_login | 普 | 独立 | http/control/accounts::verify_session |
| accounts::reset_password | X2 身份因子 | F-accounts-reset_password | 普 | 开，交 replace_password | http/control/accounts::confirm_email |
| accounts::change_password | X2 身份因子 | F-accounts-change_password | 普 | 开，交 replace_password | http/control/accounts::change_password、http/control/accounts::end_all |
| accounts::replace_password 内 关联 | X2 身份因子 | 密码变更共同提交函数 | 普 | 接管提交 | pg/accounts::change_password、pg/accounts::reset_password |
| accounts::rename | X2 主体管理 | F-accounts-rename | 普 | 命令 | http/control/accounts::update_profile |
| accounts::unlink_identity | X2 主体管理 | F-accounts-unlink_identity | 普 | 命令 | http/control/accounts::unlink |
| accounts::template | X4 邮件模板 | F-accounts-template | 普 | 独立 | http/control/templates::load |
| accounts::set_template | X4 邮件模板 | F-accounts-set_template | 普 | 管理 | http/control/templates::save |
| accounts::restore_template | X4 邮件模板 | F-accounts-restore_template | 普 | 管理 | http/control/templates::restore |
| accounts::confirm_binding | X2 身份因子 | F-accounts-confirm_binding | 普 | 本方法 | http/control/accounts::bind |
| affiliates::affiliates | X3 佣金查询 | F-affiliates-affiliates | 普 | 独立 | http/control/growth::list、http/control/growth::mine |
| affiliates::earnings | X3 佣金查询 | F-affiliates-earnings | 普 | 独立 | http/control/growth::mine |
| affiliates::affiliate_rules | O4 佣金兑付 | F-affiliates-affiliate_rules | 普 | 管理 | http/control/growth::rules |
| affiliates::cash_out | O4 佣金兑付 | F-affiliates-cash_out | 普 | 命令或管理 | http/control/growth::payout、http/control/growth::transfer |
| audit::audit_entries | X3 审计查询 | F-audit-audit_entries | 普 | 独立 | http/control/audit::get、http/control/audit::list |
| audit::audit_policy | X3 审计查询 | F-audit-audit_policy | 普 | 独立 | http/control/audit::policy |
| audit::save_audit_policy | X4 审计治理 | F-audit-save_audit_policy | 普 | 管理 | http/control/audit::update_policy |
| audit::prune_audit | X4 审计治理 | F-audit-prune_audit | 普 | 独立 | operations::maintain |
| audit::confirmation | X3 审计查询 | F-audit-confirmation | 普 | 独立 | http/control/audit::compliance |
| audit::confirm_notice | X4 审计治理 | F-audit-confirm_notice | 普 | 本方法 | http/control/audit::confirm |
| batch::index_batch_input | V7 图片批处理 | F-batch-index_batch_input | 普 | 独立 | media::produce |
| batch::submitted_batch | V7 图片批处理 | F-batch-submitted_batch | 普 | 本方法 | media::produce |
| batch::remote_batch | V7 图片批处理 | F-batch-remote_batch | 普 | 独立 | media::batch_worker |
| batch::batch_output | V7 图片批处理 | F-batch-batch_output | 普 | 独立 | media::poll |
| batch::cleaned_batch | V7 图片批处理 | F-batch-cleaned_batch | 普 | 独立 | media::poll |
| catalog::groups | S1 目录查询 | F-catalog-groups | 普 | 独立 | http/av/mod::uses_grok、http/control/catalog::create_group、http/control/catalog::list_groups、http/control/pricing::create_price、http/images/mod::submit、http/mcp/tools::invoke |
| catalog::create_group | X4 目录维护 | F-catalog-create_group | 普 | 管理 | http/control/catalog::create_group |
| catalog::accounts | S1 目录查询 | F-catalog-accounts | 普 | 独立 | http/control/catalog::list_accounts、http/control/catalog::read、http/federation/checks::bind_direct、http/federation/mod::start |
| catalog::save_account | S5 账号配置 | F-catalog-save_account | 普 | 命令 | http/control/catalog::create_account、http/control/catalog::update_account |
| catalog::add_price | M2 价格发布 | F-catalog-add_price | 普 | 管理 | http/control/pricing::create_price |
| catalog::models | S1 目录查询 | F-catalog-models | 普 | 独立 | http/control/catalog::capabilities、http/inference/models::discovery |
| community::publish | X4 公告管理 | F-community-publish | 普 | 管理 | http/control/community::write |
| community::withdraw | X4 公告管理 | F-community-withdraw | 普 | 管理 | http/control/community::withdraw |
| community::announcements | X3 公告阅读 | F-community-announcements | 普 | 独立 | http/control/community::list、http/control/community::published |
| community::mark_read | X3 公告阅读 | F-community-mark_read | 普 | 独立 | http/control/community::read |
| community::issue_voucher | O6 兑换权益 | F-community-issue_voucher | 普 | 管理 | http/control/community::issue |
| community::revoke_voucher | O6 兑换权益 | F-community-revoke_voucher | 普 | 管理 | http/control/community::revoke |
| community::redeem | O6 兑换权益 | F-community-redeem | 普 | 命令 | http/control/community::redeem |
| community::invitation | O6 兑换权益 | F-community-invitation | 普 | 独立 | http/control/accounts::check_invitation、http/control/accounts::request_email |
| community::redeem_credit 内 关联 | O6 兑换权益 | 兑换事务内部函数 | 普 | 借入 | pg/accounts::register_email、pg/community::redeem |
| community::vouchers | O6 兑换权益 | F-community-vouchers | 普 | 独立 | http/control/community::records |
| community::edit_vouchers | O6 兑换权益 | F-community-edit_vouchers | 普 | 管理 | http/control/community::batch |
| community::voucher_counts | O6 兑换权益 | F-community-voucher_counts | 普 | 独立 | http/control/community::stats |
| control::settings | X4 系统配置 | F-control-settings | 普 | 独立 | http/control/identity::public_site、http/control/settings::view |
| control::configure | X4 系统配置 | F-control-configure | 普 | 管理 | http/control/settings::update_settings |
| control::preview_schedule | S2 调度预览 | F-control-preview_schedule | 普 | 独立 | http/control/catalog::preview_accounts |
| control::schedule | X4 系统配置 | F-control-schedule | 普 | 管理 | http/control/catalog::change_accounts |
| dispatch::refresh_candidates | S5 候选刷新 | F-dispatch-refresh_candidates | 普 | 独立 | http/control/dispatch::rebuild、workers::serve |
| dispatch::dispatch_policy | S1 分组策略 | F-dispatch-dispatch_policy | 普 | 独立 | http/control/dispatch::get |
| dispatch::update_dispatch | S1 分组策略 | F-dispatch-update_dispatch | 普 | 管理 | http/control/dispatch::set |
| dispatch::update_factors | M2 价格发布 | F-dispatch-update_factors | 普 | 管理 | http/control/dispatch::factors |
| dispatch::conversation | I1 历史恢复 | F-dispatch-conversation | 普 | 独立 | http/inference/history::restore |
| dispatch::error_rules | I1 错误映射 | F-dispatch-error_rules | 普 | 独立 | http/control/dispatch::get |
| dispatch::record_retry | S4 换号原因 | F-dispatch-record_retry | 结 | 独立 | http/inference::relay |
| dispatch::report_error | I1 错误映射 | F-dispatch-report_error | 普 | 独立 | http/inference::start_invocation |
| entitlements::subscriptions | O5 订阅管理 | F-entitlements-subscriptions | 普 | 独立 | http/control/subscriptions::read |
| entitlements::set_subscription | O5 订阅管理 | F-entitlements-set_subscription | 普 | 管理 | http/control/subscriptions::set、http/mcp/tools::invoke |
| entitlements::grant_subscription 内 关联 | O5 订阅管理 | 订阅授予事务内部函数 | 普 | 借入 | pg/community::redeem_credit、pg/entitlements::extend_subscription、pg/entitlements::subscribe |
| entitlements::subscribe | O5 订阅管理 | F-entitlements-subscribe | 普 | 管理 | http/control/subscriptions::grant_subscription |
| entitlements::account_limits | M6 额度维护 | F-entitlements-account_limits | 普 | 独立 | http/control/finance::account_limits |
| entitlements::reset_account_limit | M6 额度维护 | F-entitlements-reset_account_limit | 普 | 管理 | http/control/finance::reset_account_limit |
| entitlements::add_limit | M6 额度维护 | F-entitlements-add_limit | 普 | 管理 | http/control/finance::create_limit |
| entitlements::extend_subscription | O5 订阅管理 | F-entitlements-extend_subscription | 普 | 管理 | http/mcp/tools::invoke |
| factors::enroll | X2 登录与授权 | F-factors-enroll | 普 | 独立 | http/control/factors::configure |
| factors::start_factor | X2 登录与授权 | F-factors-start_factor | 普 | 独立 | http/control/factors::challenge |
| factors::factor | X2 登录与授权 | F-factors-factor | 普 | 独立 | http/control/factors::configure、http/control/factors::sensitive、http/control/factors::status、http/control/factors::verify |
| factors::consume_factor | X2 登录与授权 | F-factors-consume_factor | 普 | 本方法 | http/control/factors::consume |
| governance::replace_authorizations | X1 委托与作用域 | F-governance-replace_authorizations | 普 | 管理 | http/control/governance::authorizations |
| governance::export_resources | X4 资源导入导出 | F-governance-export_resources | 普 | 独立，另调 proxy_routes | http/control/governance::export |
| governance::preview_resources | X4 资源导入导出 | F-governance-preview_resources | 普 | 本方法 | http/control/governance::preview |
| governance::import_resources | X4 资源导入导出 | F-governance-import_resources | 普 | 管理 | http/control/governance::import |
| governance::shadow | X4 资源导入导出 | F-governance-shadow | 普 | 管理 | http/control/governance::shadow |
| governance::account_policy | S5 账号配置 | F-governance-account_policy | 普 | 独立 | http/control/governance::account_policy |
| governance::set_account_policy | S5 账号配置 | F-governance-set_account_policy | 普 | 管理 | http/control/governance::save_policy |
| governance::sample_costs | M6 成本核对 | F-governance-sample_costs | 普 | 管理 | http/control/governance::sample |
| governance::reconcile_sample | M6 成本核对 | F-governance-reconcile_sample | 普 | 管理 | http/control/governance::reconcile |
| governance::cost_report | X3 余额与成本 | F-governance-cost_report | 普 | 独立 | cli::maintenance、http/control/governance::costs、http/control/governance::sample |
| grok::grok_policy | A2 限速策略 | F-grok-grok_policy | 普 | 独立 | http/inference/grok::policy |
| grok::set_grok_policy | A2 限速策略 | F-grok-set_grok_policy | 普 | 管理 | http/inference/grok::set_policy |
| identity::migrate | X5 启动装配 | F-identity-migrate | 普 | SQLx 迁移器 | cli::run、pg/tests::setup、tests/accounting::admit、tests/contention::one_permit_one_debit_and_no_resurrection |
| identity::initialize | X5 启动装配 | F-identity-initialize | 普 | 本方法 | bootstrap::initialize、pg/tests::setup、tests/accounting::admit、tests/contention::one_permit_one_debit_and_no_resurrection |
| identity::preflight | X5 启动装配 | F-identity-preflight | 普 | 独立 | cli::maintenance、cli::run |
| identity::rail_material | P1 渠道配置 | F-identity-rail_material | 普 | 独立 | cli::run |
| identity::login | X2 登录与授权 | F-identity-login | 普 | 独立 | http/control/accounts::change_password、http/control/factors::reauthenticate、http/control/identity::create_session、http/control/passkeys::login、pg/tests::placement_serializes_quota_and_replays_before_repricing、pg/tests::session_and_adjustment_authority、tests/contention::one_permit_one_debit_and_no_resurrection、tests/contention::renew_under_load |
| identity::issue | X2 登录与授权 | F-identity-issue | 普 | 本方法，提交后读取会话 | http/control/identity::issue、pg/tests::session_and_adjustment_authority、tests/contention::one_permit_one_debit_and_no_resurrection |
| identity::logout | X2 登录与授权 | F-identity-logout | 普 | 独立 | http/control/identity::end_session |
| identity::keys | X2 登录与授权 | F-identity-keys | 普 | 独立 | http/control/identity::list_keys、http/control/identity::read |
| identity::create_key | X2 登录与授权 | F-identity-create_key | 普 | 命令 | http/control/identity::create_key |
| identity::change_key | X2 登录与授权 | F-identity-change_key | 普 | 命令 | http/control/identity::revoke_key、http/control/identity::update_key |
| identity::delegate | X1 委托与作用域 | F-identity-delegate | 普 | 管理 | http/control/identity::set_permissions |
| import::import_batch | X4 资源导入导出 | F-import-import_batch 导入能力 | 普 | 本方法 | 无 |
| jobs::enqueue_image | V1 图片入队 | D8 图片入队事务 | 普 | 先查目录再开命令 | http/images/mod::submit |
| jobs::image | V3 图片操作 | F-jobs-image | 普 | 本方法 | http/images/api::generate、http/images/api::task、http/images/console::change、http/images/mod::download |
| ledger::wallet | X3 余额与成本 | F-ledger-wallet | 普 | 独立 | http/control/commerce::wallet |
| ledger::reconcile | M6 钱包调账与核对 | F-ledger-reconcile | 普 | 独立 | http/control/finance::reconcile、pg/tests::session_and_adjustment_authority |
| management::member_details | X3 管理查询 | F-management-member_details | 普 | 独立 | http/mcp/tools::invoke |
| management::member_channels | X3 管理查询 | F-management-member_channels | 普 | 独立 | http/mcp/tools::invoke |
| management::platform_quotas | X3 管理查询 | F-management-platform_quotas | 普 | 独立 | http/control/overview::workspace、http/mcp/tools::invoke |
| management::subscription_summary | X3 管理查询 | F-management-subscription_summary | 普 | 独立 | http/mcp/tools::invoke |
| management::subscription_detail | X3 管理查询 | F-management-subscription_detail | 普 | 独立 | http/mcp/tools::invoke |
| management::management_usage | X3 管理查询 | F-management-management_usage | 普 | 独立 | http/mcp/tools::invoke |
| management::edit_group | X4 目录维护 | F-management-edit_group | 普 | 管理 | http/mcp/tools::invoke |
| management::delete_group | X4 目录维护 | F-management-delete_group | 普 | 管理 | http/mcp/tools::invoke |
| management::clear_transient | X4 清理与重建 | F-management-clear_transient | 普 | 管理 | http/mcp/tools::invoke |
| mcp::register_mcp | X1 MCP 委托 | F-mcp-register_mcp | 普 | 独立 | http/mcp/oauth::register |
| mcp::mcp_client | X1 MCP 委托 | F-mcp-mcp_client | 普 | 独立 | http/mcp/oauth::consent |
| mcp::approve_mcp | X1 MCP 委托 | F-mcp-approve_mcp | 普 | 独立 | http/mcp/oauth::consent |
| mcp::exchange_mcp | X1 MCP 委托 | F-mcp-exchange_mcp | 普 | 本方法 | http/mcp/oauth::token |
| mcp::connections | X1 MCP 委托 | F-mcp-connections | 普 | 独立 | http/mcp/oauth::connections |
| mcp::purge_mcp | X1 MCP 委托 | F-mcp-purge_mcp | 普 | 独立 | http/mcp/oauth::purge |
| mcp::revoke_mcp | X1 MCP 委托 | F-mcp-revoke_mcp | 普 | 独立 | http/mcp/oauth::remove、http/mcp/oauth::revoke |
| mcp::mcp_access | X1 MCP 委托 | F-mcp-mcp_access | 普 | 独立 | http/mcp::access |
| mcp::open_mcp | X1 MCP 委托 | F-mcp-open_mcp | 普 | 本方法 | http/mcp::message |
| mcp::resume_mcp | X1 MCP 委托 | F-mcp-resume_mcp | 普 | 独立 | http/mcp::message、http/mcp::stream |
| mcp::stream_active | X1 MCP 委托 | F-mcp-stream_active | 普 | 独立 | http/mcp::stream |
| mcp::close_mcp | X1 MCP 委托 | F-mcp-close_mcp | 普 | 独立 | http/mcp::close |
| mcp::audit_tool | X1 MCP 委托 | F-mcp-audit_tool | 普 | 独立 | http/mcp::message |
| media::enqueue_batch | V1 图片入队 | D8 图片入队事务 | 普 | 命令内读取目录和个性化事实 | http/images/mod::submit、pg/tests::single_connection_batch_is_atomic |
| media::claim_image | V2 图片发送 | F-media-claim_image | 普 | 本方法 | media::worker |
| media::image_material | V2 图片发送 | F-media-image_material | 普 | 独立 | media::produce |
| media::publish_image | V2 图片发送 | F-media-publish_image | 结 | 本方法 | media::poll、media::worker |
| media::batch | V3 图片操作 | F-media-batch | 普 | 本方法 | http/images/api::batch、http/images/console::change、http/images/mod::download |
| media::owned_grant | A1 调用资格 | F-media-owned_grant | 普 | 独立 | http/images/console::change、http/images/console::create、http/images/console::download |
| media::images | V3 图片操作 | F-media-images | 普 | 独立 | http/images/console::list |
| media::activate_store | V4 图片存储 | F-media-activate_store | 普 | 管理 | http/control/stores::set_store |
| media::retire_store | V4 图片存储 | F-media-retire_store | 普 | 管理 | http/control/stores::set_store |
| media::test_store | V4 图片存储 | F-media-test_store | 普 | 本方法回滚 | http/control/stores::test_store |
| members::create_member | X2 主体管理 | F-members-create_member | 普 | 管理 | http/control/members::create |
| members::change_members | X2 主体管理 | F-members-change_members | 普 | 管理 | http/control/members::change |
| members::maintain_member | X2 主体管理 | F-members-maintain_member | 普 | 管理 | http/control/members::delete、http/control/members::rename |
| members::public_prices | S1 目录查询 | F-members-public_prices | 普 | 独立 | http/control/publication::content |
| members::login_consent | X2 主体管理 | F-members-login_consent | 普 | 独立 | http/control/identity::create_session、http/control/passkeys::authenticate、http/federation/mod::callback |
| members::is_admin | X2 主体管理 | F-members-is_admin | 普 | 独立 | http/control/identity::issue |
| metrics::load | X3 运行监控 | F-metrics-load | 普 | 独立 | http/control/metrics::live、http/control/metrics::metrics |
| metrics::samples | X3 运行监控 | F-metrics-samples | 普 | 独立 | http/control/metrics::metrics |
| metrics::distribution | X3 运行监控 | F-metrics-distribution | 普 | 独立 | http/control/metrics::metrics |
| metrics::disable_rule | X4 运行策略 | F-metrics-disable_rule | 普 | 管理 | http/control/metrics::disable |
| metrics::show_failures | X4 运行策略 | F-metrics-show_failures | 普 | 管理 | http/control/metrics::visibility |
| metrics::system_events | X3 运行监控 | F-metrics-system_events | 普 | 独立 | http/control/metrics::events |
| mod::ping | X5 启动装配 | F-mod-ping | 普 | 独立 | http/health::ready、pg/connections::connect |
| command::replay | X1 命令重放 | A4 命令事务 | 普 | 独立 | http/control/moderation::publish、http/control/monitor::policy、http/control/operations::test、http/federation/resets::redeem |
| command::begin_admin 内 | X1 命令重放 | A4 命令事务 | 普 | 借 begin，交调用者 | 管理各行、pg/affiliates::cash_out |
| command::begin 内 | X1 命令重放 | A4 命令事务 | 普 | 开 Write，交调用者 | 命令各行、pg/affiliates::cash_out |
| moderation::guard | H1 检测策略 | E4 审核判定事实 | 普 | 独立 | http/control/moderation::preview、http/control/moderation::publish、http/control/moderation::status、http/moderation::inspect、http/moderation::provider_refusal |
| moderation::checked_detector | H1 检测策略 | F-moderation-checked_detector | 普 | 独立 | http/control/moderation::check |
| moderation::publish_guard | H1 检测策略 | F-moderation-publish_guard | 普 | 管理 | http/control/moderation::publish |
| moderation::record_decision | H2 审核处置 | E4 审核判定事实 | 普 | 本方法 | http/moderation::record |
| moderation::moderation_events | H2 审核处置 | F-moderation-moderation_events | 普 | 独立 | http/control/moderation::events |
| moderation::moderate_action | H2 审核处置 | F-moderation-moderate_action | 普 | 管理 | http/control/moderation::action |
| moderation::expire_moderation | H2 审核处置 | F-moderation-expire_moderation | 普 | 独立 | operations::maintain |
| monitor::egress | S5 账号出站 | F-monitor-egress | 普 | 独立 | http/federation/checks::bind_direct、http/federation/checks::inspect、http/federation/mod::callback、http/federation/resets::fetch |
| monitor::monitor | S5 账号接入与维护 | F-monitor-monitor | 普 | 独立 | http/control/monitor::monitor |
| monitor::set_policy | S5 账号接入与维护 | F-monitor-set_policy | 普 | 管理 | http/control/monitor::policy |
| monitor::sync_models | S5 账号接入与维护 | F-monitor-sync_models | 普 | 管理 | http/control/monitor::sync |
| oauth::inference_material | S5 账号出站 | F-oauth-inference_material | 普 | 独立 | integrations::credentials |
| oauth::start_flow | X2 外部身份 | F-oauth-start_flow | 普 | 独立 | http/federation/mod::start |
| oauth::take_flow | X2 外部身份 | F-oauth-take_flow | 普 | 独立 | http/federation/mod::callback |
| oauth::sync_organization 内 关联 | X2 外部身份 | 外部身份事务内部函数 | 普 | 借入 | pg/oauth::bind_identity、pg/oauth::external_login |
| oauth::external_login | X2 外部身份 | F-oauth-external_login | 普 | 本方法 | http/federation/mod::callback |
| oauth::identity_issuers | X2 外部身份 | F-oauth-identity_issuers | 普 | 独立 | http/control/members::identities、http/federation/mod::identities |
| oauth::bind_identity | X2 外部身份 | F-oauth-bind_identity | 普 | 本方法 | http/federation/mod::callback |
| oauth::authorize_account | S5 账号接入与维护 | F-oauth-authorize_account | 普 | 本方法 | http/federation/checks::bind_direct、http/federation/mod::callback |
| oauth::revoke_authorization | S5 账号接入与维护 | F-oauth-revoke_authorization | 普 | 独立 | http/federation/checks::disconnect |
| oauth::authorization_status | S5 账号接入与维护 | F-oauth-authorization_status | 普 | 独立 | http/federation/checks::status |
| oauth::pause_models | S5 账号接入与维护 | F-oauth-pause_models | 续 | 独立 | http/inference/relay::open |
| oauth::recheck_authorization | S5 账号接入与维护 | F-oauth-recheck_authorization | 续 | 独立 | http/inference/relay::open |
| oauth::due_authorizations | S5 账号接入与维护 | F-oauth-due_authorizations | 续 | 独立 | http/federation/checks::maintain |
| oauth::claim_authorization | S5 账号接入与维护 | F-oauth-claim_authorization | 续 | 独立 | http/federation/checks::inspect |
| oauth::save_rotation | S5 账号接入与维护 | F-oauth-save_rotation | 续 | 独立 | http/federation/checks::probe |
| oauth::complete_check | S5 账号接入与维护 | F-oauth-complete_check | 续 | 本方法 | http/federation/checks::inspect |
| operations::backup_status | X4 系统配置 | F-operations-backup_status | 普 | 独立 | http/control/operations::backup_status |
| operations::request_backup | X4 系统配置 | F-operations-request_backup | 普 | 管理 | http/control/operations::request_backup |
| operations::log_level | X4 系统配置 | F-operations-log_level | 普 | 独立 | http/control/operations::level、operations::maintain |
| operations::set_log | X4 系统配置 | F-operations-set_log | 普 | 管理 | http/control/operations::set_level |
| operations::templates | X4 系统配置 | F-operations-templates | 普 | 独立 | http/control/operations::templates |
| operations::save_template | X4 系统配置 | F-operations-save_template | 普 | 管理 | http/control/operations::save |
| operations::probe_impact | X4 系统配置 | F-operations-probe_impact | 普 | 独立 | http/control/operations::impact |
| operations::apply_template | X4 系统配置 | F-operations-apply_template | 普 | 管理 | http/control/operations::apply |
| operations::report_settings | X4 系统配置 | F-operations-report_settings | 普 | 独立 | http/control/operations::reports |
| operations::change_report | X4 系统配置 | F-operations-change_report | 普 | 管理 | http/control/operations::subscribe、http/control/operations::test |
| operations::schedule_reports | X4 系统配置 | F-operations-schedule_reports | 普 | 独立 | operations::maintain |
| operations::next_notice | R4 通知投递 | F-operations-next_notice | 普 | 独立 | mail::deliver_notices |
| operations::sent_notice | R4 通知投递 | F-operations-sent_notice | 普 | 独立 | mail::deliver_notices |
| orders::order | O2 订单投影 | E1 订单投影 | 普 | 独立 | http/control/commerce::read_order、http/payment::create、http/payment::reconcile、http/payment::wechat_callback、http/payment::wechat_start |
| orders::cancel_order | O3 取消订单 | F-orders-cancel_order | 普 | 独立 | http/control/commerce::cancel_order |
| orders::simulate_capture | P2 收款确认 | F-orders-simulate_capture | 回 | 独立后转 capture | http/control/commerce::simulate_notice |
| orders::capture | P2 收款确认 | F-orders-capture | 回 | 独立 | http/control/commerce::confirm_order、pg/orders::simulate_capture |
| orders::confirm | P2 收款确认 | F-orders-confirm | 回 | 开，交 post_order | http/control/commerce::confirm_order、http/payment::receive |
| orders::post_order 内 关联 | P2 收款确认 | D7 确认事务内部函数 | 回 | 接管提交 | pg/orders::confirm、pg/payments::confirm_external |
| orders::orders | O2 订单投影 | E1 订单投影 | 普 | 独立 | http/control/commerce::list_admin_orders |
| orders::restore_fulfillment | O4 履约恢复 | F-orders-restore_fulfillment | 普 | 命令 | http/control/commerce::retry_fulfillment |
| overview::usage_buckets | X3 管理查询 | F-overview-usage_buckets | 普 | 独立 | http/control/overview::operations、http/control/overview::workspace、http/mcp/tools::invoke |
| overview::user_groups | X3 管理查询 | F-overview-user_groups | 普 | 独立 | http/control/overview::workspace、http/mcp/tools::invoke |
| overview::activity | X3 管理查询 | F-overview-activity | 普 | 独立 | http/control/overview::activity、http/control/overview::operations、http/mcp/tools::invoke |
| overview::payment_totals | X3 管理查询 | F-overview-payment_totals | 普 | 独立 | http/control/overview::operations |
| overview::users | X3 管理查询 | F-overview-users | 普 | 独立 | http/control/overview::users |
| overview::change_rpm | A2 限速策略 | F-overview-change_rpm | 普 | 管理 | http/control/overview::set_rpm |
| overview::set_enabled | X2 主体管理 | F-overview-set_enabled | 普 | 管理 | http/control/overview::set_status |
| payments::begin_wechat | P1 渠道下单 | F-payments-begin_wechat | 普 | 独立 | http/payment::wechat_start |
| payments::take_wechat | P1 渠道下单 | F-payments-take_wechat | 普 | 独立 | http/payment::wechat_callback |
| payments::dispatch_wechat | P1 渠道下单 | F-payments-dispatch_wechat | 普 | 独立 | http/payment::wechat_callback |
| payments::billing_enabled | P1 渠道配置 | F-payments-billing_enabled | 普 | 独立 | http/federation/options::list |
| payments::checkout | P1 渠道下单 | F-payments-checkout | 普 | 独立 | http/control/commerce::read_order、http/payment::reconcile、http/payment::wechat_callback、http/payment::wechat_start |
| payments::save_checkout | P1 渠道下单 | F-payments-save_checkout | 普 | 独立 | http/payment::save_action |
| payments::confirm_external | P2 收款确认 | F-payments-confirm_external | 回 | 开，交 post_order | http/payment::notify、http/payment::reconcile |
| payments::claim_refund | P4 发送与查退 | F-payments-claim_refund | 普 | 本方法 | http/payment::refund |
| payments::pending_external_refunds | P4 发送与查退 | F-payments-pending_external_refunds | 恢 | 独立 | http/payment::maintain |
| payments::record_refund | P4 发送与查退 | F-payments-record_refund | 回→恢 | 独立后转 recover_refund | http/payment::refund |
| payments::publications | O1 商品发布 | F-payments-publications | 普 | 独立 | http/control/products::list、http/federation/options::list |
| payments::publish_product | O1 商品发布 | F-payments-publish_product | 普 | 管理 | http/control/products::publish |
| presence::devices | X2 登录与授权 | F-presence-devices | 普 | 独立 | http/control/passkeys::devices、http/control/passkeys::list |
| presence::passkey_handle | X2 登录与授权 | F-presence-passkey_handle | 普 | 独立 | http/control/passkeys::register |
| presence::start_ceremony | X2 登录与授权 | F-presence-start_ceremony | 普 | 独立 | http/control/passkeys::login、http/control/passkeys::register |
| presence::take_ceremony | X2 登录与授权 | F-presence-take_ceremony | 普 | 独立 | http/control/passkeys::authenticate、http/control/passkeys::enroll |
| presence::register_device | X2 登录与授权 | F-presence-register_device | 普 | 本方法 | http/control/passkeys::enroll |
| presence::used_device | X2 登录与授权 | F-presence-used_device | 普 | 独立 | http/control/passkeys::authenticate |
| presence::edit_device | X2 登录与授权 | F-presence-edit_device | 普 | 独立 | http/control/passkeys::remove、http/control/passkeys::rename |
| presence::mailboxes | X2 登录与授权 | F-presence-mailboxes | 普 | 独立 | http/control/notifications::list |
| presence::verify_mailbox | X2 登录与授权 | F-presence-verify_mailbox | 普 | 本方法 | http/control/notifications::verify |
| presence::change_mailbox | X2 登录与授权 | F-presence-change_mailbox | 普 | 独立 | http/control/notifications::change、http/control/notifications::remove |
| presence::unsubscribe | X2 登录与授权 | F-presence-unsubscribe | 普 | 独立 | http/control/notifications::unsubscribe |
| presence::due_notifications | R4 邮件投递 | F-presence-due_notifications | 普 | 独立 | mail::deliver |
| presence::complete_notification | R4 邮件投递 | F-presence-complete_notification | 普 | 独立 | mail::notify |
| presence::can_complete_email | X2 登录与授权 | F-presence-can_complete_email | 普 | 独立 | http/control/accounts::bind、http/control/notifications::organizations |
| presence::organizations | X2 登录与授权 | F-presence-organizations | 普 | 独立 | http/control/notifications::organizations |
| production::stage_video | V8 素材与对象 | F-production-stage_video | 普 | 命令 | http/av/video::upload |
| production::video_file | V8 素材与对象 | F-production-video_file | 普 | 独立 | http/av/video::staged |
| production::delete_video | V8 素材与对象 | F-production-delete_video | 普 | 独立 | http/av/video::delete_file |
| production::start_media | V5 媒体提交 | F-production-start_media | 普 | 命令 | http/av/mod::begin、pg/tests::media_handoff_and_uncertain_submission |
| production::media_job | V6 媒体轮询 | F-production-media_job | 普 | 独立 | http/av/mod::begin、http/av/realtime::relay、http/av/video::cancel、http/av/video::worker |
| production::poll_media | V6 媒体轮询 | F-production-poll_media | 普 | 独立 | http/av/video::worker、pg/tests::media_handoff_and_uncertain_submission |
| production::defer_media | V6 媒体轮询 | F-production-defer_media | 普 | 独立 | http/av/video::poll、http/av/video::worker |
| production::finish_media | V6 媒体轮询 | F-production-finish_media | 结 | 本方法 | http/av/mod::begin、http/av/mod::failed、http/av/mod::publish、http/av/realtime::connect、http/av/video::cancel、http/av/video::poll、http/av/video::publish_grok、http/av/video::read、pg/tests::media_handoff_and_uncertain_submission |
| production::artifact | V8 素材与对象 | F-production-artifact | 普 | 独立 | http/av/mod::download、http/av/video::cancel、http/av/video::create、http/av/video::grok_video、http/av/video::status |
| production::prune_media | V8 素材与对象 | F-production-prune_media | 普 | 独立 | operations::maintain |
| profiles::scoped_candidates | S1 候选属性 | F-profiles-scoped_candidates | 普 | 独立 | http/control/growth::candidates |
| profiles::fields | S1 候选属性 | F-profiles-fields | 普 | 独立 | http/control/growth::profiles |
| profiles::attributes | S1 候选属性 | F-profiles-attributes | 普 | 独立 | http/control/growth::profiles |
| profiles::save_profiles | S1 候选属性 | F-profiles-save_profiles | 普 | 管理 | http/control/growth::save_profiles |
| promotions::save_promotion | O6 活动奖励 | F-promotions-save_promotion | 普 | 管理 | http/control/promotions::create、http/control/promotions::edit |
| promotions::retire_promotion | O6 活动奖励 | F-promotions-retire_promotion | 普 | 管理 | http/control/promotions::retire |
| promotions::promotions | O6 活动奖励 | F-promotions-promotions | 普 | 独立 | http/control/promotions::get、http/control/promotions::list |
| promotions::awards | O6 活动奖励 | F-promotions-awards | 普 | 独立 | http/control/promotions::uses |
| promotions::promotion_reward | O6 活动奖励 | F-promotions-promotion_reward | 普 | 独立 | http/control/accounts::preview |
| promotions::domain_users | O6 活动奖励 | F-promotions-domain_users | 普 | 独立 | http/control/accounts::domain |
| promotions::award_promotion 内 关联 | O6 活动奖励 | 活动授奖事务内部函数 | 普 | 借入 | pg/accounts::register_email |
| provider_objects::objects | V8 素材与对象 | F-provider_objects-objects | 普 | 独立 | http/inference/objects::list、http/inference/objects::resolve |
| provider_objects::lock_object | V8 素材与对象 | F-provider_objects-lock_object | 普 | 独立 | http/inference/relay::open |
| provider_objects::credit_permission | V8 素材与对象 | F-provider_objects-credit_permission | 普 | 独立 | http/inference/relay::open |
| provider_objects::credit_observation | V8 素材与对象 | F-provider_objects-credit_observation | 普 | 独立 | http/inference/relay::forward |
| proxies::proxy_route | S5 代理路由 | F-proxies-proxy_route | 普 | 独立 | http/control/governance::validate、http/control/monitor::policy、integrations::routed |
| proxies::proxy_routes | S5 代理路由 | F-proxies-proxy_routes | 普 | 独立 | http/control/monitor::monitor、http/control/proxies::list、pg/governance::export_resources |
| proxies::proxy_groups | S5 代理路由 | F-proxies-proxy_groups | 普 | 独立 | http/control/monitor::policy |
| proxies::proxy_quality | S5 代理路由 | F-proxies-proxy_quality | 普 | 独立 | http/control/monitor::policy、http/control/proxies::list |
| proxies::save_proxy | S5 代理路由 | F-proxies-save_proxy | 普 | 管理 | http/control/proxies::save |
| proxies::delete_proxy | S5 代理路由 | F-proxies-delete_proxy | 普 | 管理 | http/control/proxies::remove |
| proxies::clear_limit | S5 代理路由 | F-proxies-clear_limit | 普 | 管理 | http/control/proxies::clear |
| rebuild::rebuild | X4 清理与重建 | F-rebuild-rebuild | 普 | 管理 | http/control/finance::rebuild |
| rebuild::archive | X4 清理与重建 | F-rebuild-archive | 普 | 管理 | http/control/finance::archive |
| rebuild::operation | X3 运行监控 | F-rebuild-operation | 普 | 独立 | http/control::get_operation |
| rebuild::notices | X3 运行监控 | F-rebuild-notices | 普 | 独立 | http/control/finance::notices |
| rebuild::window_checks | M6 钱包调账与核对 | F-rebuild-window_checks | 普 | 独立 | http/control/finance::windows |
| rebuild::rebuild_window | M6 钱包调账与核对 | F-rebuild-rebuild_window | 普 | 管理 | http/control/finance::rebuild_window |
| refunds::pending_refunds | P3 申请与审批退款 | F-refunds-pending_refunds | 普 | 独立 | http/control/commerce::pending_refunds |
| refunds::request_refund | P3 申请与审批退款 | F-refunds-request_refund | 普 | 命令 | http/control/commerce::request_refund |
| refunds::approve_refund | P3 申请与审批退款 | F-refunds-approve_refund | 普 | 管理 | http/control/commerce::approve_refund |
| resets::reset_authorization | S5 账号接入与维护 | F-resets-reset_authorization | 普 | 独立 | http/federation/resets::fetch |
| resets::claim_reset | S5 账号接入与维护 | F-resets-claim_reset | 普 | 管理 | http/federation/resets::redeem |
| resets::reset_outcome | S5 账号接入与维护 | F-resets-reset_outcome | 普 | 独立 | http/federation/resets::redeem |
| resets::finish_reset | S5 账号接入与维护 | F-resets-finish_reset | 普 | 独立 | http/federation/resets::redeem |
| routing::declares_model | S1 目录查询 | F-routing-declares_model | 普 | 独立 | http/inference::run |
| routing::routing_defaults | S2 路由排序 | F-routing-routing_defaults | 普 | 独立 | http/control/governance::defaults |
| routing::default_group | S2 路由排序 | F-routing-default_group | 普 | 独立 | http/control/identity::create_key |
| routing::set_defaults | X4 目录维护 | F-routing-set_defaults | 普 | 管理 | http/control/governance::set_defaults |
| routing::group_policy | S1 分组策略 | F-routing-group_policy | 普 | 独立 | http/control/governance::group_policy |
| routing::publish_routes | X4 目录维护 | F-routing-publish_routes | 普 | 管理 | http/control/governance::publish |
| routing::copy_group | X4 目录维护 | F-routing-copy_group | 普 | 管理 | http/control/governance::copy |
| runs::authenticate | A1 调用资格 | F-runs-authenticate | 普 | 独立 | http/inference::authenticate、pg/tests::media_handoff_and_uncertain_submission、pg/tests::single_connection_batch_is_atomic、tests/accounting::admit、tests/contention::one_permit_one_debit_and_no_resurrection |
| search::search_start | I1 搜索限额 | F-search-search_start | 普 | 本方法 | http/inference/relay::open |
| search::search_used | I1 搜索限额 | F-search-search_used | 普 | 独立 | http/inference/search::connector |
| search::reset_search | I1 搜索限额 | F-search-reset_search | 普 | 管理 | http/inference/search::connector |
| signals::signals | X3 运行监控 | F-signals-signals | 普 | 独立 | http/control/signals::inbox |
| signals::availability | X3 运行监控 | F-signals-availability | 普 | 独立 | http/control/signals::availability |
| signals::traffic | X3 运行监控 | F-signals-traffic | 普 | 本方法 | http/control/signals::traffic |
| signals::alerts | X3 运行监控 | F-signals-alerts | 普 | 独立 | http/control/signals::alerts |
| signals::set_rule | X4 运行策略 | F-signals-set_rule | 普 | 管理 | http/control/signals::set |
| signals::acknowledge | X4 运行策略 | F-signals-acknowledge | 普 | 管理 | http/control/signals::acknowledge |
| signals::maintain_signals | X4 运行策略 | F-signals-maintain_signals | 普 | 本方法 | workers::serve |
| signals::user_failures | X3 运行监控 | F-signals-user_failures | 普 | 独立 | http/control/signals::failure、http/control/signals::failures |
| tariffs::tariff | M2 生效价查询 | F-tariffs-tariff | 普 | 独立 | http/control/growth::tariff |
| tariffs::time_price | M2 生效价查询 | F-tariffs-time_price | 普 | 独立 | http/control/pricing::preview |
| tariffs::save_tariff | M2 价格发布 | F-tariffs-save_tariff | 普 | 管理 | http/control/growth::change_tariff |
| telemetry::ops_policy | X3 运行监控 | F-telemetry-ops_policy | 普 | 独立 | http/control/operations::policy |
| telemetry::save_ops | X4 运行策略 | F-telemetry-save_ops | 普 | 管理 | http/control/operations::update |
| telemetry::traffic_buckets | X3 运行监控 | F-telemetry-traffic_buckets | 普 | 独立 | http/control/operations::traffic |
| telemetry::rebuild_minutes | X4 清理与重建 | F-telemetry-rebuild_minutes | 普 | 管理 | http/control/operations::rebuild |
| telemetry::record_ingress | X3 运行监控 | F-telemetry-record_ingress | 普 | 独立 | operations::maintain |
| telemetry::expired_ingress | X4 清理与重建 | F-telemetry-expired_ingress | 普 | 本方法 | cli::maintenance |
| telemetry::maintain_minutes | X4 清理与重建 | F-telemetry-maintain_minutes | 普 | 本方法 | operations::maintain |
| telemetry::cleanup_preview | X3 运行监控 | F-telemetry-cleanup_preview | 普 | 独立 | http/control/operations::preview |
| telemetry::cleanup_tasks | X3 运行监控 | F-telemetry-cleanup_tasks | 普 | 独立 | http/control/operations::jobs |
| telemetry::clean_usage | X4 清理与重建 | F-telemetry-clean_usage | 普 | 管理 | http/control/operations::cancel、http/control/operations::clean |
| usage::usage | X3 用量查询 | F-usage-usage | 普 | 独立 | http/control/usage::get_call、http/control/usage::list_usage |
| usage::reviews | H3 账务复核 | F-usage-reviews | 普 | 独立 | http/control/usage::list_reviews |
| usage::diagnostic | X3 用量查询 | F-usage-diagnostic | 普 | 本方法 | http/control/usage::diagnose_call、tests/contention::one_permit_one_debit_and_no_resurrection |
| usage::grant_usage | X3 用量查询 | F-usage-grant_usage | 普 | 独立 | http/inference::usage |
| voices::voices | V8 素材与对象 | F-voices-voices | 普 | 独立 | http/av/voice::list、http/av/voice::load |
| voices::create_voice | V8 素材与对象 | F-voices-create_voice | 普 | 命令 | http/av/voice::create |
| voices::voice_access | V8 素材与对象 | F-voices-voice_access | 普 | 独立 | http/av/voice::connect |
| voices::change_voice | V8 素材与对象 | F-voices-change_voice | 普 | 命令 | http/av/voice::change |
| voices::voice_result | V8 素材与对象 | F-voices-voice_result | 结 | 独立 | http/av/voice::finish |
| work::claim | R4 任务领取与完成 | F-work-claim 任务领取 | 普 | 独立 | 无 |
| work::complete | R4 任务领取与完成 | F-work-complete 任务完成 | 普 | 独立 | 无 |

## HTTP 的两个差集

### 直接访问字段但无根状态参数

- http/av/mod · begin、client、download、failed、publish、uses_grok
- http/av/realtime · relay
- http/av/video · grok_video、poll、publish_grok、read、staged、worker
- http/av/voice · change、connect、finish、load
- http/control/accounts · preview、queue
- http/control/catalog · read
- http/control/commerce · read_order
- http/control/community · records、write
- http/control/factors · challenge、consume、reauthenticate、sensitive、verify
- http/control/governance · validate
- http/control/identity · issue、read
- http/control/moderation · check
- http/control/passkeys · devices
- http/control/pricing · preview
- http/control/settings · view
- http/control/subscriptions · read
- http/control/templates · load
- http/federation/checks · inspect、maintain
- http/federation/resets · fetch
- http/images/api · generate
- http/images/mod · download、submit
- http/inference/history · restore
- http/inference/models · count_input、discovery
- http/inference/objects · resolve
- http/inference/relay · forward、open
- http/inference · authenticate、relay、run、start_invocation
- http/mcp/tools · invoke
- http/mcp · access
- http/moderation · inspect、provider_refusal、record
- http/payment · create、maintain、reconcile、refund、save_action

### 有根状态参数但未直接访问字段

- http/av/audio · stt、tts
- http/av/video · content、file
- http/av/voice · delete、detail、edit、preview
- http/boundary · enforce
- http/common · context、origin
- http/control/accounts · check_promotion
- http/control/catalog · get_account
- http/control/commerce · create_order、get_order
- http/control/community · edit、export_vouchers、publish、redemptions、vouchers
- http/control/governance · protocol
- http/control/identity · get_key、refresh_session
- http/control/moderation · probe
- http/control/pricing · preview_price、preview_route
- http/control/publication · document_image
- http/control/settings · get_settings
- http/control/subscriptions · admin、list
- http/control/templates · get、preview、probe
- http/control/usage · resolve_review
- http/federation/checks · check、refresh、refresh_batch
- http/federation/resets · get
- http/health · ingress
- http/images/api · archive、content、create、edit、sync
- http/inference/history · compact
- http/inference/models · count、embed、generate、get、list、response_tokens
- http/inference/objects · create、interact、read、update
- http/inference/search · alpha、search
- http/inference/socket · live、responses
- http/inference · infer、messages、responses、system_one
- http/mcp/oauth · resource、server
