# 业务规则归属清单

对应[实施计划 A0](../14-refactor-plan.md#二执行单位与过关条件)。以 `960b236` 为基点，复核至 `9cb3e9d`，两者生产代码相同。这里分配迁移责任，保留现状偏差，不宣称已修复[已知问题](../12-known-issues.md)。编号供[生产依赖清单](dependencies.md)引用。

- 现状省略 `crates/storage/src/pg/` 和扩展名，`http/` 相对 `crates/nextapi/src/`。数据库提供行、时钟、锁与约束。规则列描述如何使用这些事实。
- 决策列指定唯一目标来源。写入列指定该结果的唯一落点和必须同成同败的事实。借用表示在上层命令的同一事务内执行，只有最外层主调方提交。只读和纯决策没有写权。不同用例可以调用同一个执行函数。
- 最后一列是可验收的反例输入与预期，包含重复请求或与其他实现重叠的语义。标有问题号的偏差按现状复现，改变业务政策需另立任务。这里是测试规格，实际执行的账务断言见 A2。

## 入口、准入和调度

| 编号 | 规则与现状证据 | 唯一决策者 | 唯一写入者与原子边界 | 重复语义及反例 |
|---|---|---|---|---|
| X1 | 命令身份、版本、作用域和同义重放，`mod::{replay,begin,begin_admin}`、`mcp::guard` | access 主体授权 | storage 命令事务 Write，查重、主体复核、业务写入、审计同提交 | 两入口同义同号只得一个结果，异义冲突，撤销委托后重放也拒绝 |
| X2 | 主体与会话有效性，`PgIdentity::load`、`access::Actor::require`、`accounts`、`presence` | access 主体校验 | PgIdentity 只读会话。凭据消费与主体变更由各写命令同事务提交 | 旧版本主体不得改新资料，已消费挑战不得再生效 |
| A1 | 请求绑定用户、授权和分组，`runs::{authenticate,revalidate}` | access 调用资格 | PgAdmission 借 stage 在资源锁后复核，失败回滚整个准入 | 首次认证通过后撤销授权，旧计划不应获许可 |
| A2 | 首次准入、会话轮次去重、限速，`PgAdmission::admit`、`runs::stage`、`reserve.sql`、`grok::admit` | `gateway::chat::Admit` | stage 借事务写轮次、RPM、调用、报价、预留、双槽、首尝试 | 提交未确认不签发许可。重复轮次冲突，钱不足时任何一项都不能留下 |
| A3 | 资源所有者与并发上限，`slots::{lock,snapshot,release}`、`capacity_owner` | pool 容量判定 | slots 在准入或收尾事务按用户、升序账号锁定，同代占还 | 两子账号共用最后一槽时最多一方成功，旧代不能归还新槽 |
| A4 | 续租时效，`PgLeases::renew` | gateway 租约规则 | PgLeases 仅用续租池，同代调用和槽一起续期 | 等锁后过期不得复活，缺槽时不得只延长调用 |
| S1 | 模型、渠道、分组约束及候选，`PgCatalog::{catalog_for,personalize}`、`routing::matching`、`inference_accounts`、`http/control/dispatch` | pool 候选资格 | PgCatalog 只读，发布约束由 update_dispatch 的版本事务写入 | 请求、策略、表列的同义限制只解释一次。未设置名单不限，空名单无候选（11） |
| S2 | 路由优先级、倍率利润和亲和性，`PgCatalog::personalize`、`routing::Deployment::choices`、`pool::selection` | pool 候选排序 | 只读，由 gateway::Invoke 消费同一序列 | 固定精确匹配、亲和账号与亏损候选，按现有三段顺序核对首选及备选，不能各自再排（10） |
| S3 | 满载后登记、复查与通知，`http/inference/wait`、`storage/src/redis.rs`、`http/inference::after_commit` | pool::WaitPlan | RedisWaitRoom 实现 WaitRoom 并独占票据，数据库提交后才唤醒 | 父号排队、子号通知可能只靠复查（17）。次选先空闲仍重试原计划（18），重复通知不能直接授予槽 |
| S4 | 是否允许换号及等待，`gateway::chat::retry`、`runs::stage`、`dispatch::record_retry` | gateway::chat 重试规则 | stage 换号事务封旧尝试、还旧账号槽，满载转等待，成功时换占用并增代 | 已输出或第二代不得再换。等待重入不得重复扣 RPM 或再发首尝试 |
| S5 | 调度事实的发布、刷新与隔离，`dispatch::refresh_candidates`、`oauth`、`monitor`、`proxies` | pool 账号可用性 | 账号维护命令按版本写事实，刷新投影不授予许可 | 旧探测结果不能覆盖新配置，缓存命中仍须准入复核 |

## 推理、计量和账务

| 编号 | 规则与现状证据 | 唯一决策者 | 唯一写入者与原子边界 | 重复语义及反例 |
|---|---|---|---|---|
| I1 | 操作解析后恢复历史、固定账号和路由，`http/inference::{invoke,start}`、`history::restore`、`dispatch::conversation` | gateway::Invoke | 读取无写，历史只由 finish_native 随成功收尾写入 | HTTP 和 MCP 复用同一用例，跨主体或异模型不得继承历史 |
| I2 | 是否可输出及来源绑定，`PgOutputBinding::bind`、`finish::apply`、`http/inference/relay` | gateway::plan 的 CallState | 调用的输出绑定操作，流式首字节前条件写，非流式借收尾事务 | 同一次调用只能绑定一个尝试，旧代抢绑失败，绑定后不得按未发送释放 |
| I3 | 等待、运行、复核及终态迁移，`finish::{Root,apply}` 与 `gateway/src/plan.rs` | gateway::plan 的 CallState | finish::apply 借事务同步调用、尝试、证据、释放槽和事件 | 生产字符串与影子状态机重叠（4）。等待仅可拒绝，终态同证据重放，改变缓存量即冲突 |
| I4 | 收尾附加历史、原生对象与交付确认，`finish::{finish_native,delivered}`、`provider_objects::apply` | gateway::Invoke | PgSettlement 原子写附加事实和收尾，提交后单独确认交付 | 附加写失败整笔回滚，交付重试不得再次计费 |
| M1 | 操作计量、精度与证据，`inference::CallOperation`、`gateway::meter::spec`、`ledger::MeterSpec` | inference 标识操作，gateway 映射到 ledger 的固定维度与单位 | stage 写入报价对应的维度，收尾从原调用和价格校验并恢复同一规范 | 未知操作或维度、非总 token 的输入细分、成功搜索数量非一均拒绝 |
| M2 | 报价、分阶、缓存、Flex、倍率与上界，`catalog::Rate`、`tariffs`、`http/control/pricing` | ledger::quote | stage 在首次事务冻结价格版本、费率及倍率 | charge 与 rating 的重复公式归一。跨阶前一单位、改价后结算仍按原快照（3） |
| M3 | 钱包、有效订阅、仅计量与窗口选择，`runs::reserve`、`reserve.sql` | ledger::reserve 的 HoldPlan | reserve_funds 或 reserve_usage 按模式互斥，借 stage 锁内落实际来源、窗口与占用 | 领域预留与生产路径重叠（3）。刚好够可准入，差一单位不留占用，仅计量不冻结钱包 |
| M4 | 增量扩额、换号和检查点，`PgHoldChanges::extend_hold`、`runs::stage` | ledger 预留变更计划 | adjust_hold 借调用锁内事务更换明细，扩额与证据同提交 | 降价不缩额，同界重放增量零，换号失败原明细仍全，终值低于已确认值拒绝 |
| M5 | 对客金额、账号成本、资金核销，`finish::apply`、`ledger::post`、`finalize_funds` | ledger::settle 的 PostingPlan | apply 借事务按原明细核销，分录、余额及 I3 结果同提交 | 领域结算与生产路径重叠（3）。会员倍率不可算入账号成本，订阅无钱包扣款，仅计量仍有成本，同证据不得重扣 |
| M6 | 钱包调账、对账与额度维护，`PgAdjustments::adjust`、`ledger::reconcile`、`rebuild`、`entitlements` | ledger 账务调整规则 | PgAdjustments 以 Write 记操作与分录，核对只读，窗口重建由 rebuild_window 单事务替换 | 同号异额不得覆盖，已占用额度不得被当成可用款 |

## 订单、支付和权益

| 编号 | 规则与现状证据 | 唯一决策者 | 唯一写入者与原子边界 | 重复语义及反例 |
|---|---|---|---|---|
| O1 | 商品快照、方式、报价与额度，`PgOrders::place`、`payments::publish_product` | `commerce::Quote::published`、`Place::select` | PgOrders 在支付方式锁内以 Write 创建本地订单 | 同义重放返回原单，异义冲突，支付方式并发不超限 |
| O2 | 付款、取消、过期、迟付的投影，`orders::orders`、`http/control/commerce` 与 `commerce/src/receipt.rs` | commerce::OrderState | 只读，以同一观察时刻过滤和返回 | 现状未付筛选含取消和过期，已付含迟付（4、30）。以到期瞬间和取消后付款区分 |
| O3 | 允许取消的主体与时机，`orders::cancel_order` | commerce 订单取消规则 | PgOrders 条件写取消时间，与确认争同一订单 | 跨用户取消失败，重复取消不能抹去收款事实 |
| O4 | 履约、赠送、佣金及撤销，`orders::{post_order,restore_fulfillment}`、`affiliates::{accrue,reverse}` | commerce 履约计划 | 订单履约执行函数借确认或恢复事务写权益和对应账项 | 一笔收款只能履约一次，重复恢复不得多发赠送或佣金 |
| O5 | 订阅期限与额度切窗，`entitlements::{grant_subscription,extend_subscription}` | ledger 窗口规则 | grant_subscription 借购买或管理事务写期限与全部窗口 | UTC 14 时日额 10，一次两天得 30，连续两次一天得 20（32），不得默改为等额 |
| O6 | 兑换、邀请和活动奖励，`community::{redeem,redeem_credit}`、`promotions::award_promotion` | commerce 奖励资格 | 对应兑换或授奖命令在 Write 内核销资格并入账 | 同券并发不应重复入账，撤销后新兑换拒绝 |
| P1 | 首次渠道创建、跳转和查单，`http/{control/commerce,payment}`、`payments::{dispatch_wechat,save_checkout}` | commerce::PlaceOrder | 本地 O1 先提交，支付适配器在锁外发送，渠道动作由 PgOrders 单独保存 | 非 JSAPI 首发前中断可一直待付，重放不会补建（28）。禁止把查单当新建 |
| P2 | 本地或渠道收款证据、金额及重复通知，`orders::confirm`、`payments::confirm_external` | commerce::ConfirmPayment | 回调池订单确认事务，post_order 收口收款、账项与 O4 | 同流水重放不得二次到账，异金额冲突。充值专用确认不可套到其他商品 |
| P3 | 退款基数、整除与冻结，`refunds::{request_refund,approve_refund}`、`payments::claim_refund` | commerce::ProcessRefund | 申请事务登记，审批事务锁定可退额并冻结、登记动作 | 实付 1000 加赠 100 时申请 1000 不整除，申请 1100 才全退（31）。并发审批不得超额 |
| P4 | 渠道退款发送、核实和结果，`payments::{claim_refund,record_refund}`、`http/payment::refund` | commerce::ProcessRefund | claim_refund 先提交发送标记，网络在锁外，record_refund 单独写渠道事实 | 标记后发送前失败只查不发，结果不明仍冻结，不能凭超时重发（29） |
| P5 | 退款回收、冲正与复核，`refunds::recover_refund` | commerce::ProcessRefund | 恢复池按动作锁定并提交冻结处理、退款分录、关联冲正和任务状态 | 15 分钟无结论可转复核，非成功不得当作已退款，重读成功证据不重复冲正（29） |

## 媒体、审核和恢复

| 编号 | 规则与现状证据 | 唯一决策者 | 唯一写入者与原子边界 | 重复语义及反例 |
|---|---|---|---|---|
| V1 | 图片与批次准入，`jobs::enqueue_image`、`media::enqueue_batch` | gateway::MediaJobs 入队 | 图片入队 Write 借 stage，占用、任务、还槽同提交 | 批次中途超限应整批回滚。目录和个性化查询共用入队事务（33） |
| V2 | 图片领取、发送容量与发布，`media::{claim_image,publish_image}`、`nextapi/src/media.rs` | gateway::MediaJobs 图片状态机 | claim_image 先提交领取，publish_image 用结算池写结果与 I3 | 同一容量所有者发送互斥，但可与在线槽并存（34）。领取错误与空队列当前都休眠（36） |
| V3 | 图片读取、取消、删除，`jobs::{image,act,load}`、`media::batch` | gateway::MediaJobs 图片操作 | act 借单图或批次事务，取消与调用释放同提交 | 取消已取消任务不再释放，发送中不可当排队取消，跨授权不可读 |
| V4 | 存储可见数、启用和退役，`image_stores::PgImageStores::list`、`media::{activate_store,retire_store}` | gateway 图片存储保留规则 | PgImageStores 只读，管理命令锁定配置并检查引用后退役 | 仅剩待复核任务时列表数为零而退役冲突（35），查询不得有退役权 |
| V5 | 视频等媒体首次提交，`production::start_media`、`PgMediaJobs::handoff` | gateway::AcceptedJob | start_media 借 stage 建任务，外部接受后由 handoff 首次绑定远端编号 | 重复绑定、非运行状态均不得改号，提交未知只核实 |
| V6 | 媒体轮询、延期及完成，`production::{poll_media,defer_media,finish_media}` | gateway::MediaJobs 轮询决策 | poll_media 原子递增领取代次，finish_media 在结算池同写结果与 I3 | 过期领取不能完成，用量不符转未知，重复轮询不得再扣 |
| V7 | 批处理文件、远端绑定、轮询与清理，`batch::{submitted_batch,remote_batch,cleaned_batch}` | gateway::MediaJobs 批次状态机 | submitted_batch 同改调用与任务期限、远端号，文件动作锁外，结果走 V2 | 已过期不可续命，重绑失败，现状轮询失败与无任务同被忽略（36） |
| V8 | 媒体素材、语音和原生对象归属，`production::artifact`、`voices::voice_access`、`provider_objects::lock_object` | gateway 对象访问用例 | 读无写，修改意图由对象命令占用，结果只经 I4 收尾 | 跨授权访问拒绝，重入不得覆盖另一次修改意图 |
| H1 | 策略范围、豁免、抽样、阈值与故障，`http/moderation::{inspect,scan,provider_refusal}`、`moderation::guard` | gateway 的 ModerationDecision | 纯判定，检测器只报事实，持久化交 H2 | 同分数到阈值即命中。观察模式队列满记录错误但放行，执行模式拒绝 |
| H2 | 事件、累计命中与封禁，`moderation::{record_decision,moderate_action,expire_moderation}` | gateway 审核处置用例 | record_decision 同写事件和处置，人工逆转以管理 Write 复核范围 | 同一调用多事件不能算多次调用，撤销某次不能顺带解除无关封禁 |
| H3 | 人工账务复核，`finish::resolve` | gateway 的 CallState 复核分支 | PgReview 在管理事务校验范围、写证据、借 apply 和 M5 | 管理员范围变更后重放拒绝，非复核状态不能强制入账 |
| R1 | 到期扫描、断连重读与领取，`recovery::{supervise,watch_deadlines}` | gateway 恢复编排 | 监听只触发重读，退款交 P5，其余交 recover，绝不按通知直接改账 | 断线错过通知或提交未知时重新读取最早期限，重复唤醒不得二次执行 |
| R2 | 租约与复核预留到期，`finish::recover` | gateway 的 CallState 恢复分支 | PgRecovery 锁内重判，借 apply 或同写解冻、通知、复核任务 | 等待到期拒绝，运行到期转未知。复核到期只释放活跃预留，已续租不得被旧扫描回收 |
| R3 | 图片超时、结果过保留期，`jobs::complete`、`finish::recover` | gateway::MediaJobs 恢复决策 | PgRecovery 借 complete 和 apply，已结算清理仅删到期结果 | 排队未发与发送未知不可同判，已结算重扫不得再次结算 |
| R4 | 工作领取、重试与外部不确定，`work::{claim,complete}` | gateway 工作领取状态机 | 队列领取命令以所有者和代次约束完成操作 | 旧领取不得完成，外部结果不明只转核实，不回到可发送队列 |

## 辅助能力与交叉核对

| 编号 | 规则与现状证据 | 唯一决策者 | 唯一写入者与原子边界 | 重复语义及反例 |
|---|---|---|---|---|
| X3 | 范围化投影、审计与统计，`usage`、`metrics`、`management`、`audit` | 对应查询用例的范围判定 | 查询只读，投影维护由相应重建命令写独立投影 | 先限主体再分页，换入口不得扩大可见范围，不得从报表回写账本 |
| X4 | 策略、目录与运维配置发布，`control`、`governance`、`operations` | 对应配置的发布用例 | 对应配置命令独占写权，发布与版本核验同事务 | 迟到的发布不能绕过管理范围，预览不能产生发布事实 |
| X5 | 建池、初始化、迁移与探活，`connections::PgStorage::connect`、`identity::{migrate,initialize,preflight}` | 启动装配根 | storage 连接工厂创建五池，迁移器独占迁移，探活只读 | 重启既有库不得重复初始化，拆能力不得重复建池 |

按问题号反查如下。每个辅助用例的具体主调方法以 A1 对应行区分，同一编号不授予该组其他方法的写权。

| 问题 | 归属与拆除条件 |
|---|---|
| 1 | 所有行按用例拆出，A1 对照每个方法和调用者，不能给根对象加接口后继续透传 |
| 2 | IdentityStore → X2，LedgerStore → M6，CatalogStore → S1，WaitRoom → S3，Orders → O1，MediaJobs → V5，Runs → A2、S4、I2、I3。仅保留 WaitRoom，其余约束归入实际命令和查询 |
| 3、4 | M2–M5 的生产报价、占用和结算，I3 的持久状态及 O2 的订单投影 |
| 10、11、17、18 | 分别见 S2、S1、S3、S3。换号的不同分支见 S4 |
| 28、29、30、31、32 | 分别见 P1、P4/P5、O2、P3、O5 |
| 33、34、35、36 | 分别见 V1、V2、V4、V2/V7 |
