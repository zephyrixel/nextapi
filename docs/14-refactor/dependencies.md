# PgStore 生产依赖清单

对应[实施计划 A1](../14-refactor-plan.md#二执行单位与过关条件)。基点与[业务规则清单](rules.md)一致。每行以原模块和方法名定位一个声明，第二列引用规则，第三列给出迁移去向。F 项的目标能力即同一行的用例，每个编号独立迁移。表中只保留尚未从 PgStore 移除的声明。

## 构造与统计口径

- 基点有 50 个 pg 源文件、72 个 PgStore 实现块、335 个实例方法（331 公开、4 非公开）和 9 个关联函数（1 公开、8 非公开）。A3 后有 52 个文件、72 个实现块、334 个实例方法（330 公开、4 非公开）和 8 个非公开关联函数。`Write::commit`、`Command::result`、`Root::lock` 等其他接收者不计入。
- `nextapi/src/main.rs` 的 Application.store 经 Services 共享。`storage/src/lib.rs` 重导出 PgStorage、PgStore 和 PgImageStores。`cli::run` 通过 `pg/connections::PgStorage::connect` 建池并拆分能力。`cli::maintenance` 与测试 accounting、contention 各自建池，只取旧存储。bootstrap、integrations、http/federation/checks 显式借 PgStore。workers 启动的长期任务按实际使用方法所在函数登记，异步块和宏归属其所在 Rust 函数。CLI、后台和测试与 HTTP 采用同一口径。
- A3 移除基点的 `mod::connect` 和 `media::image_stores`，旧方法调用分别从 4 处和 1 处降为零。前者由上面的工厂替代，后者的唯一调用方 `http/control/stores::stores` 经 ImageStores 子状态访问 `pg/image_stores::PgImageStores::list`，只读普通池，规则见 V4。管理命令仍在 media 中。
- HTTP 范围为 `nextapi/src/http/`。按文件和函数去重，A3 后有 **295** 个函数直接取应用存储字段（含传引用），**288** 个 State&lt;Services&gt; 参数分布在 288 个函数，交集 **225**，两侧独有 **70** 和 **63**，明细在文末。基点分别为 296、289 和 226，交集与计划所列下界相同。参数统计不要求访问存储，直接访问也可出现在辅助函数、提取器及运行时实现中。
- 字段统计包含跨行、self.app 和别名 services，排除请求中的两个同名布尔选项。`http/av/mod::client` 仅传引用。`http/federation/checks::probe` 直接用传入的 PgStore，计入方法调用者，不计取应用字段。按调用 PgStore 方法的 HTTP 函数计也为 295，两者并非同一集合。
- `integrations::{routed,credentials}` 消费的能力分别见 proxy_route 与 inference_material。传递引用的入口仍须随迁。测试文件按直接调用记录，postgres 的迁移探针直接用 SQLx。原始基点的 plan、finish 只被测试调用，import_batch、claim、complete 没有工作区调用者，仍须核对导出后逐项处置。
- 从仓库根运行 `python3 tools/m0/pgstore.py` 复核声明、逐方法调用者、A0 引用和两个差集。依赖见 [m0 工具清单](../../tools/m0/requirements.txt)，本项用到 `tree-sitter` 和 `tree-sitter-rust`。扫描遵循当前代码的接收者约定，当引入别名或改变调用形态时需同步复核语义。变更前另以 Rust 编译器类型解析交叉核对同名调用。

## A3 图片存储只读试点

- [连接工厂](../../crates/storage/src/pg/connections.rs) 只在启动时组装。普通、续租、结算、回调和恢复池的上限依次是 24、4、8、2、2。单元测试关闭普通池，要求查询句柄同步关闭，其余四池保持可用。
- [列表入口](../../crates/nextapi/src/http/control/stores.rs) 只提取 `State<ImageStores>` 与 `Admin`。用 `FromRef` 从根状态克隆[只读查询](../../crates/storage/src/pg/image_stores.rs)，无反向引用。运行 `cargo test -p storage` 覆盖连接约束和编译负例。另在处理函数内对解构得到的查询值临时调用 `retire_store`、`adjust`，均报 E0599。访问 `ordinary` 报 E0616。恢复原处理函数后编译通过。
- [管理端回归](../../tools/m1/p1.py) 在同一隔离场景检查普通用户读取返回 403、两个存储的字段与顺序、一次完成加两次取消只计一个对象，以及切换和退役后只返回原存储。沿用问题 35 的计数语义，不能由列表数推断允许退役。对照改造前后的 `export-contract`，`fixtures` 与 `embed-web` 两种构建各自的 149 条路径及类型定义均一致。

**连接数复核。** 对改造前后的 `fixtures` 调试构建各跑三轮，每轮从隔离库启动两个实例，管理员与普通用户分别登录。普通用户读取被拒绝后，管理员连续读取 32 次。每次从 `pg_stat_activity` 取客户端后端进程集合，排除观测连接，与首次管理员读取前的集合比较。旧构建三轮起始连接数为 10、8、10，新构建为 10、10、11。六轮各自的峰值和末值均与起始值相同，未出现新进程。启动时的绝对值会浮动，池共享另由关闭测试验证。

**本步回归。** 工作区通过 76 项，默认忽略的 3 项由隔离 PostgreSQL 入口另行执行，全部通过。finance、media、p1、p2 均通过。发布构建通过空库初始化、重复初始化、启动和存活、就绪检查。按 HTML 导航请求首页，响应及全部 124 个静态资源与本次前端构建逐字节一致。

## 条件编译与无生产调用

以上为源文件全集，保留宏、测试和受特性控制的调用。初次审计按调用点复核后，再按调用函数合并。默认构建在 storage 内有 128 处，在 nextapi 二进制有 444 处，原有集成测试另有 48 处。A2 新增的 tests/accounting::replay 原先使用 8 个方法，含重复及冲突验证共 10 处调用。A3 后建池改用 PgStorage，余下 7 个方法、9 处调用。以下 6 处只随 `fixtures` 编译，计入源码清单，单独验证源码开关。只用测试或模拟渠道验证不能证明生产入口已接通。

| 方法 | 仅在 fixtures 下的调用函数 |
|---|---|
| rail_material | cli::run |
| capture | http/control/commerce::confirm_order |
| confirm | http/control/commerce::confirm_order、http/payment::receive |
| simulate_capture | http/control/commerce::simulate_notice |
| extend_hold | http/inference/relay::forward |

## 逐方法去向

默认公开实例，内表示非公开，关联表示无 self。声明相对 `storage/src/pg/`，调用者相对 `nextapi/src/`，前缀 pg/ 和 tests/ 分别指存储实现和 nextapi 集成测试。同一调用者的多次调用合并。begin 和 begin_admin 的高频调用用事务列反查，命令各行含先查目录或另借查询的命令，不含二选一的 cash_out。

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
| catalog::catalog | S1 目录查询 | D1 PgCatalog | 普 | 转 catalog_for | http/inference/models::count_input、pg/runs::plan |
| catalog::catalog_for | S1 目录查询 | D1 PgCatalog | 普 | 独立 | http/av/mod::begin、http/control/pricing::preview、http/inference::invoke、pg/catalog::catalog、pg/jobs::enqueue_image、pg/media::enqueue_batch、tests/accounting::replay |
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
| dispatch::personalize | S2 路由排序 | C10 pool 排序与目录事实 | 普 | 独立 | http/av/mod::begin、http/inference/models::count_input、http/inference::invoke、pg/media::enqueue_batch、tests/accounting::replay |
| dispatch::error_rules | I1 错误映射 | F-dispatch-error_rules | 普 | 独立 | http/control/dispatch::get |
| dispatch::record_retry | S4 换号原因 | F-dispatch-record_retry | 结 | 独立 | http/inference::relay |
| dispatch::report_error | I1 错误映射 | F-dispatch-report_error | 普 | 独立 | http/inference::invoke |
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
| finish::extend_hold | M4 扩额 | C4 预留变更 | 普 | 本方法 | http/inference/relay::forward、tests/contention::one_permit_one_debit_and_no_resurrection |
| finish::finish | I3 在线收尾 | C5 测试改用 finish_native 后删除 | 结 | 转 finish_history | tests/contention::one_permit_one_debit_and_no_resurrection |
| finish::finish_history | I3 在线收尾 | C5 PgSettlement | 结 | 转 finish_native | pg/finish::finish |
| finish::finish_native | I3 在线收尾 | C5 PgSettlement | 结 | 本方法 | http/inference::finish、pg/finish::finish_history、tests/accounting::replay |
| finish::delivered | I4 交付确认 | C5 PgSettlement | 结 | 独立 | http/inference::after_commit |
| finish::resolve | H3 账务复核 | C6 PgReview | 普 | 管理 | http/control/usage::resolve_review、tests/contention::one_permit_one_debit_and_no_resurrection |
| finish::recover | R2 调用恢复 | C7 PgRecovery | 恢 | 本方法 | pg/recovery::watch_deadlines、tests/contention::one_permit_one_debit_and_no_resurrection |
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
| identity::migrate | X5 启动装配 | F-identity-migrate | 普 | SQLx 迁移器 | cli::run、tests/accounting::replay、tests/contention::one_permit_one_debit_and_no_resurrection |
| identity::initialize | X5 启动装配 | F-identity-initialize | 普 | 本方法 | bootstrap::initialize、tests/accounting::replay、tests/contention::one_permit_one_debit_and_no_resurrection |
| identity::preflight | X5 启动装配 | F-identity-preflight | 普 | 独立 | cli::maintenance、cli::run |
| identity::rail_material | P1 渠道配置 | F-identity-rail_material | 普 | 独立 | cli::run |
| identity::login | X2 登录与授权 | F-identity-login | 普 | 独立 | http/control/accounts::change_password、http/control/factors::reauthenticate、http/control/identity::create_session、http/control/passkeys::login、tests/contention::one_permit_one_debit_and_no_resurrection |
| identity::session | X2 登录与授权 | D4 PgIdentity | 普 | 独立 | http/common::from_request_parts、http/control/metrics::live、http/federation/mod::callback、http/federation/mod::start、http/payment::wechat_callback、pg/identity::issue |
| identity::issue | X2 登录与授权 | F-identity-issue | 普 | 本方法，提交后 session | http/control/identity::issue、tests/contention::one_permit_one_debit_and_no_resurrection |
| identity::logout | X2 登录与授权 | F-identity-logout | 普 | 独立 | http/control/identity::end_session |
| identity::keys | X2 登录与授权 | F-identity-keys | 普 | 独立 | http/control/identity::list_keys、http/control/identity::read |
| identity::create_key | X2 登录与授权 | F-identity-create_key | 普 | 命令 | http/control/identity::create_key |
| identity::change_key | X2 登录与授权 | F-identity-change_key | 普 | 命令 | http/control/identity::revoke_key、http/control/identity::update_key |
| identity::delegate | X1 委托与作用域 | F-identity-delegate | 普 | 管理 | http/control/identity::set_permissions |
| import::import_batch | X4 资源导入导出 | F-import-import_batch 导入能力 | 普 | 本方法 | 无 |
| jobs::enqueue_image | V1 图片入队 | D8 图片入队事务 | 普 | 先查目录再开命令 | http/images/mod::submit |
| jobs::image | V3 图片操作 | F-jobs-image | 普 | 本方法 | http/images/api::generate、http/images/api::task、http/images/console::change、http/images/mod::download |
| ledger::wallet | X3 余额与成本 | F-ledger-wallet | 普 | 独立 | http/control/commerce::wallet |
| ledger::adjust | M6 钱包调账与核对 | D3 PgAdjustments | 普 | 命令 | http/control/commerce::adjust_balance |
| ledger::reconcile | M6 钱包调账与核对 | F-ledger-reconcile | 普 | 独立 | http/control/finance::reconcile |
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
| media::enqueue_batch | V1 图片入队 | D8 图片入队事务 | 普 | 命令，另借目录和个性化查询 | http/images/mod::submit |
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
| mod::replay | X1 命令重放 | A4 命令事务 | 普 | 独立 | http/control/moderation::publish、http/control/monitor::policy、http/control/operations::test、http/federation/resets::redeem |
| mod::begin_admin 内 | X1 命令重放 | A4 命令事务 | 普 | 借 begin，交调用者 | 管理各行、pg/affiliates::cash_out |
| mod::begin 内 | X1 命令重放 | A4 命令事务 | 普 | 开 Write，交调用者 | 命令各行、pg/mod::begin_admin、pg/affiliates::cash_out |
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
| orders::place | O1 下单 | D5 PgOrders | 普 | 转 place_order | http/control/commerce::create_order |
| orders::place_order | O1 下单 | D5 PgOrders | 普 | 命令 | http/control/commerce::create_order、pg/orders::place |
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
| payments::publications | O1 商品发布 | F-payments-publications | 普 | 独立 | http/control/commerce::create_order、http/control/products::list、http/federation/options::list |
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
| production::start_media | V5 媒体提交 | F-production-start_media | 普 | 命令 | http/av/mod::begin |
| production::media_job | V6 媒体轮询 | F-production-media_job | 普 | 独立 | http/av/mod::begin、http/av/realtime::relay、http/av/video::cancel、http/av/video::worker |
| production::submitted | V5 媒体提交 | D6 PgMediaJobs | 结 | 独立 | http/av/video::submit |
| production::poll_media | V6 媒体轮询 | F-production-poll_media | 普 | 独立 | http/av/video::worker |
| production::defer_media | V6 媒体轮询 | F-production-defer_media | 普 | 独立 | http/av/video::poll、http/av/video::worker |
| production::finish_media | V6 媒体轮询 | F-production-finish_media | 结 | 本方法 | http/av/mod::begin、http/av/mod::failed、http/av/mod::publish、http/av/realtime::connect、http/av/video::cancel、http/av/video::poll、http/av/video::publish_grok、http/av/video::read |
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
| recovery::supervise | R1 到期扫描 | F-recovery-supervise | 恢 | 转 watch_deadlines | workers::serve |
| recovery::watch_deadlines 内 | R1 到期扫描 | 随 supervise 迁至恢复监听 | 恢 | 监听，转 recover 或 recover_refund | pg/recovery::supervise |
| recovery::pending | R1 到期扫描 | F-recovery-pending | 普 | 独立 | workers::serve |
| refunds::pending_refunds | P3 申请与审批退款 | F-refunds-pending_refunds | 普 | 独立 | http/control/commerce::pending_refunds |
| refunds::request_refund | P3 申请与审批退款 | F-refunds-request_refund | 普 | 命令 | http/control/commerce::request_refund |
| refunds::approve_refund | P3 申请与审批退款 | F-refunds-approve_refund | 普 | 管理 | http/control/commerce::approve_refund |
| refunds::recover_refund 内 | P5 退款恢复 | D7 退款恢复事务 | 恢 | 本方法 | pg/payments::record_refund、pg/recovery::watch_deadlines |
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
| runs::authenticate | A1 调用资格 | F-runs-authenticate | 普 | 独立 | http/inference::authenticate、tests/accounting::replay、tests/contention::one_permit_one_debit_and_no_resurrection |
| runs::plan | I1 推理计划 | C9 测试改用 Invoke 计划后删除 | 普 | 转 catalog | tests/contention::one_permit_one_debit_and_no_resurrection |
| runs::admit | A2 首次准入与换号 | C1 PgAdmission | 普 | 本方法 | http/inference/wait::admit、tests/accounting::replay、tests/contention::one_permit_one_debit_and_no_resurrection |
| runs::stage 内 关联 | A2 首次准入与换号 | C1 PgAdmission | 普 | 借入 | pg/jobs::enqueue_image、pg/media::enqueue_batch、pg/production::start_media、pg/runs::admit |
| runs::bind_output | I2 绑定输出 | C3 输出绑定 | 结 | 独立 | http/inference/relay::forward、tests/contention::one_permit_one_debit_and_no_resurrection |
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
| slots::renew | A4 续租 | C2 PgLeases | 续 | 本方法 | http/inference/relay::keep_alive、http/inference/wait::queued、tests/contention::one_permit_one_debit_and_no_resurrection |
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
- http/av/video · grok_video、poll、publish_grok、read、staged、submit、worker
- http/av/voice · change、connect、finish、load
- http/common · from_request_parts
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
- http/inference/relay · forward、keep_alive、open
- http/inference/wait · admit、queued
- http/inference · after_commit、authenticate、finish、invoke、relay、run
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
- http/control/commerce · get_order
- http/control/community · edit、export_vouchers、publish、redemptions、vouchers
- http/control/governance · protocol
- http/control/identity · get_key、refresh_session
- http/control/moderation · probe
- http/control/pricing · preview_price、preview_route
- http/control/publication · document_image
- http/control/settings · get_settings
- http/control/subscriptions · admin、list
- http/control/templates · get、preview、probe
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
