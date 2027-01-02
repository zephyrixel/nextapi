# NextAPI 第三轮重构实施计划

八批均已完成。[终局验收记录](#acceptance)列出各批落点、端口取舍与验证结果。正文保留迁移前的名称，源码链接指向收口后的实现。

以 `e241c0d` 为基线，保留 16 个 crate。沿用[第二轮](15-refactor2-plan.md)的会话、连接池、组策略、推理和退款流程。保持协议、账务语义、历史编码和部署方式兼容。表结构重设计与行为修复另排。

实施从第 1 批组费率 GET / PUT 开始。按操作同步切换 HTTP、MCP 和后台调用方，删除旧入口、专属状态和重复判断。下表按依赖排序。

## 实施顺序

| 优先级 | 批次 | 实施顺序 | 该批要删掉的实现 |
| --- | --- | --- | --- |
| P0 | [1 计价与准入](#b1) | 组费率 → 倍率 → 发布与预览共用的选路 → 发现、用量和准入 | 接口计价、重复的倍率计算和模型匹配 |
| P0 | [2 成员与委派](#b2) | 成员改组 → 启停与删除 → 委派和重放 | SQL 中的权限组合、MCP 对面板处理器的依赖 |
| P0 | [3 调度与推理](#b3) | [3A 上游与探测](#b3a) → [3B 调度](#b3b) → [3C 历史、对象与搜索](#b3c) → [3D 尝试与交付](#b3d) | 全量 `Upstream`、数据库目录上的业务方法、驱动内的证据判定 |
| P1 | [4 媒体](#b4) | 实时会话与音频 → 视频 → 图像 → 混合入口 | 入口中的上游客户端、驱动中的厂商报文解析 |
| P1 | [5 剩余入口](#b5) | 身份与挑战 → 交易、运营和 MCP → 契约与路由 | `nextapi/src/http`、逐端点路由占位、重复错误映射 |
| P1 | [6 存储](#b6) | 授权复核 → 资金与权益 → 终态与恢复 → 收窄导出 | 事务内重复判断、公开的数据库行、`utoipa` 依赖 |
| P2 | [7 邮件与维护](#b7) | 挑战邮件 → 通知 → 报表与维护隔离 | 二进制投递循环、维护循环内的外部投递 |
| P2 | [8 组合根](#b8) | 安装与命令 → 配置收尾 → 监督与排空 | 全量配置传递、业务回调、失效依赖 |

## 每个操作怎么接

**谁决定下一步，谁就拥有流程。** 单域流程放所属领域库，包括 [Invoke::run](../crates/gateway/src/invoke.rs) 和 [ProcessRefund](../crates/commerce/src/refund.rs) 这类异步流程。`application` 只组合跨域决定、承载共享操作契约和写入材料。普通数据库操作直接绑定，不增加同名转发层。

| 操作 | 入口拿到什么 | 谁执行 |
| --- | --- | --- |
| 普通读写 | 业务参数与结果。参考 [profiles::routes](../crates/api/src/http/control/profiles.rs) 和 [Profiles](../crates/application/src/profiles.rs) | 组合根传 `db.profile_fields()` 等具体句柄。持锁操作由 [storage](../crates/storage/src/pg/command.rs) 开事务、读事实、同步调用业务函数、批量写回 |
| 外部动作 | 以退款审批为例，绑定后返回 `Result<RefundId, Failure>`，保留 [CommitUnknown](../crates/application/src/write.rs) | [退款驱动](../crates/runtime/src/refunds.rs) 在实现侧转换 `StorageError`，仅确认首次提交后即时调度。定时扫描复用同一退款流程 |
| 流式调用 | 用函数绑定启动操作，返回调用 ID 和有界接收端。双向会话另传输入端 | `runtime` 持有任务和发送端，[api::http::inference::deliver](../crates/api/src/http/inference.rs) 交付字节。通道只在适配代码中出现，领域库不引入 Tokio |

- **接线。** `api` 与 `runtime` 互不引用，`api` 不直接或间接依赖 `storage / providers / payments / outbound`。单个操作用函数绑定，同组方法共享稳定契约时再由操作所属库定义小接口。组合根只传实例或绑定参数，不做类型翻译、授权、选路或重试。禁止逐端点复制闭包、服务和仓储。
- **流式契约。** 首个推理入口迁移时，由 `gateway::invoke` 定义公开失败原因与重试提示。启动和通道共用该结果，驱动在返回前转换内部错误。`api` 只见 `wire` 输入、`inference` 意图、`gateway` 操作和结果，不暴露 `runtime::Request / DeliveryError`。不再维护跨库逐项互转的全局错误码。
- **过渡。** 新旧路由组在同一父路由合并，同一路径与方法只注册一次。迁出的声明暂由 [ControlApi](../crates/api/src/http/control.rs) 引用。MCP 保留一处分派，逐项改用共享操作。混合入口待各分支就绪后一次切换。旧入口可用新操作，新库不得回调二进制处理器。
- **事务。** 保留来源锁定、重放前授权、版本、锁序、取时点和条件更新。业务记录、审计、幂等结果与发件箱按原边界提交。区分 `commit` 与 `commit_intent`，提交未知后查到记录也不授予首次派发权。锁内不新增外呼。沿用[账务基线](14-refactor/accounting.md)。
- **SQL。** 每条资格和后果规则指定一个业务所有者。单笔判断用锁内事实调用领域函数。集合过滤、时区换算、聚合与分页保留在数据库，过滤先于计数和截断。可传入的阈值与范围用业务参数，必须在 SQL 表达的条件共用一个查询、函数或视图，写明对应规则和复核时点。保留并发保护，不全量拉回 Rust，不建 SQL 生成框架，不改历史迁移。

<a id="runtime"></a>

## runtime 的模块边界

每迁一个操作，就从 [Integrations](../crates/nextapi/src/config/integration.rs) 和 [DriverConfig](../crates/runtime/src/invoke.rs) 中拆出它实际需要的依赖。组合根创建并共享客户端、连接池和并发预算。按现有文件就近调整，不预建空模块。

| 模块 | 可以持有和执行 | 必须交回的决定 |
| --- | --- | --- |
| `credentials / sealing` | 密码散列与核对、共享封装与解封实现。只接收所需材料 | `access` 管凭据规则。各调用方保留自己的上下文和历史格式 |
| `identity / checks` | 前者执行身份交互，后者执行账号授权、探测与刷新 | `access / application::registration` 管登录与注册，`pool` 管账号资格、健康和复查 |
| `upstream` | 读取凭据、按已选出口绑定客户端，构造单次请求所需的隔离信息 | `pool` 选出口，`providers` 处理厂商协议。此模块不向其他驱动提供全量配置 |
| `invoke / wait / relay` | 启动任务、等待、续租、单次收发与交付 | `pool` 管资源选择与暂停，`gateway` 管尝试顺序、证据与终态 |
| `invoke::{history, objects}` | 加载、解封、封装，随结算提交 | `wire` 管协议字段，`gateway` 管续接、绑定和对象变化 |
| `media` | 连接、计时、任务领取、轮询和产物读写 | `providers` 解释厂商回执，`gateway` 管启动与证据，`ledger` 管计量取整 |
| `moderation` | 获取审核材料、调用检测器、限制并发和记录结果 | `gateway::moderation` 管抽样、豁免与审核后果 |
| `checkout / refunds / mail` | 各自持有渠道或邮件客户端，执行外呼与恢复 | `commerce` 管交易流程，`access` 管挑战资格，`application::notifications` 管通知与投递策略 |
| `maintenance / releases` | 本地清理、汇总、刷新，执行候选程序 | 各领域给出维护条件，`api::cli` 负责命令呈现 |

[lib.rs](../crates/runtime/src/lib.rs) 只公开装配需要的类型、构造器和操作入口。模块内部字段与辅助函数默认私有。共享同一技术实现时直接传具体句柄，禁止把完整驱动传给无关模块。只在生命周期或访问范围确实不同时拆依赖，避免每个阶段一套 trait。

<a id="b1"></a>

## 第 1 批　费率发布、发现、预览与准入

1. **迁移 [组费率 GET 和 PUT](../crates/api/src/http/control/tariffs.rs)。** 同步调整[依赖上限](#boundaries)。`api::http::control` 接管 `/api/v2/admin/groups/{id}/tariff`、DTO 与 OpenAPI。[Period](../crates/storage/src/pg/tariffs.rs) 的数据库行只用于解码。保留字符串版本、序列化顺序、未知字段拒绝和报错顺序。PUT 按原结构计算指纹，再构造 [AuthenticatedWrite](../crates/application/src/write.rs) 与受检费率。
2. **交回费率校验。** [ledger::pricing](../crates/ledger/src/pricing.rs) 管最多 48 个时段、同层时区、跨夜重叠、只计量与授权窗口组合。历史行解码与新政策校验分开。绑定 `PgTariffs::tariff` 读费率和版本，`PgPricing::save_tariff` 接收写入材料、组 ID、预期版本和费率，返回新版本。数据库保留时区解析、组锁、版本比对与原子写入。删除 [Billing](../crates/api/src/http/control/routing.rs) 的 `admin_groups_id_tariff` 和旧挂载。
3. **统一倍率来源。** [tariff_snapshot.sql](../crates/storage/src/pg/tariff_snapshot.sql) 按组和时点批量投影生效版本、标记、各层倍率和当地星期、分钟。`ledger` 复用 `tariff_period_applies` 处理跨午夜工作日、分层命中和缺省值。同一批模型复用组费率事实，保留授权用量的单次查询快照。
4. **提取发布和预览共用的选路。** 从 [ModelRoutes](../crates/runtime/src/routing.rs) 分离只读目录。`providers` 校验别名冲突并提供平台、别名、操作能力与上游名。`pool::routes` 复用 [Match::resolve](../crates/pool/src/routes.rs) 处理混合组，统一专用通道与名称匹配。`gateway` 对齐操作、计量和计价依据。绑定的上游名称失配时拒用报价。
5. **切换 [create_price 和两种预览](../crates/api/src/http/control/pricing.rs)。** `ledger` 管单位、阶梯、输入输出与缓存价、折扣、倍率和上限试算。`gateway` 组合目录、候选与价格事实，发布与预览共用匹配规则。传给 `api` 的操作只返回业务结果，不暴露客户端或 `pg::catalog::Catalog`。

| 调用方 | 保留的输入与输出 | 删除的重复实现 |
| --- | --- | --- |
| [发现与个性化](../crates/storage/src/pg/catalog.rs) | 会员倍率、当前组费率、授权、成本及绑定事实。发现只展示公开且有可用路线的模型 | `models` 直接将乘积转成文本、`personalize` 另转 `ledger_amount`，以及 [available](../crates/runtime/src/routing.rs) 里的字符串金额解析 |
| [价格与路由预览](../crates/api/src/http/control/pricing.rs) | 指定时点、无会员时倍率 1。保留只计量、用量缺省、暂不可估价和零金额的差异 | 处理器拼客户费率、计算成本与利润、硬编码排序依据。使用领域返回的金额和选路结果，保持公开字段兼容 |
| [真实准入](../crates/storage/src/pg/runs.rs) | 首次在锁内复核并冻结价格、费率版本、客户倍率、模式和窗口依据。换号沿用冻结客户报价，复核新账号成本 | `Snapshot::factor` 中的分层和乘法规则。不得在换号或结算时按当前费率重新报价 |
| [授权用量](../crates/storage/src/pg/usage.rs)与费率读取 | 保留分开展示的费率、会员倍率、时段顺序和原始数值格式 | SQL 拼装对外费率 JSON 和线上 [tariff_at](../crates/storage/migrations/0092_tariffs.sql) 计算调用。保留历史迁移 |

**精度兼容。** `ledger` 保留组与通道的精确积及展示所需的小数位，用量仍单列会员倍率。客户报价合入会员倍率后只舍入一次。`1.00000001 × 1.00000001` 的精确积为 `1.0000000200000001`，准入得到 `1.00000002`。发现路径保留 [8 位严格解析](../crates/core-types/src/money.rs) 的可见性差异，不重算历史报价。

**利润判断。** 复用 [pool::selection::profitable](../crates/pool/src/selection.rs)，按 `成本 × 10000 ≤ 倍率 × (10000 − 最低毛利基点 − 缓冲基点)` 比较。[凭据获取](../crates/storage/src/pg/oauth.rs)优先使用报价，[图片发送](../crates/storage/src/pg/media.rs)使用队列报价。[管理候选](../crates/storage/migrations/0091_profiles.sql)按倍率 1 在 SQL 内等价过滤，保留组范围和共享代理遮蔽，最后按 ID 截取 100 条。

<a id="b2"></a>

## 第 2 批　成员改组、授权与委派

先切换 [批量改组](../crates/api/src/http/control/members.rs) 和 [MCP admin_update_user](../crates/api/src/http/mcp/tools.rs)。两者构造同一操作输入，调用 [change_members](../crates/storage/src/pg/identity/members.rs) 的单笔命令事务。

1. [Change::checked](../crates/application/src/members.rs) 保留 1–100 人、最多 100 组和至少一项变更的限制。`pool::capacity` 约束容量与 RPM。事务按原顺序锁定用户与成员关系，复核目标数量、版本、启用状态、管理员身份和请求组。
2. [Change::decide](../crates/application/src/members.rs) 一次给出关系替换范围、授权与订阅撤销范围和容量变化。`access` 管授权失效，改组时共用保留组集合，撤订覆盖组外所有未撤销订阅。不要套用[手工撤订](../crates/commerce/src/subscription.rs)的有效期条件，不逐条取 ID，也不为同一条件增加多层布尔函数。
3. `storage` 保留有序锁、版本更新、授权与订阅批量更新、成员关系增删、容量和逐目标审计。SQL 按决定限定集合并检查当前状态。保留 [0064](../crates/storage/migrations/0064_members.sql) 的约束与历史预留。

| 操作 | 必须区分的后果 |
| --- | --- |
| 省略组列表 | 仅修改指定的容量或 RPM，关系和权益不变 |
| 传入组列表 | 替换关系，撤销保留组外的授权和订阅。空列表清空全部关系。保留组内已有关系和覆盖值不变 |
| 停用成员 | 清除会话、更新凭据代次、停用活跃授权。重新启用不自动恢复授权 |
| 删除成员 | 清除会话并撤销未撤销的授权。停用与删除均不套用改组撤订 |

**权限与重放。** 将 [PgDelegations::delegate 中的组合校验](../crates/storage/src/pg/identity.rs) 移入 `access::policy`，包括退款审批依赖订单读取、实例与设置范围配套、作用域去重。工具发现和执行用 `access::delegation`，新命令与重放仍在 [guard](../crates/storage/src/pg/identity/delegation.rs) 锁内复核主体、委派、会话、代次、时效和权限。

**指纹兼容。** 共用 [api::http::write](../crates/api/src/http/write.rs)。HTTP 沿用原 `If-Match` 字节，MCP 版本保留双引号和 `mcp/{delegation}/{tool}/{key}`。单人改组沿用原批量结构计算指纹，操作直接接收类型化参数，移除为调用面板辅助函数而拼装、再反序列化的 JSON。改名、启停、改组各守原版本要求，调账仍不要求版本。

<a id="b3"></a>

## 第 3 批　资源调度、推理与失败处理

<a id="b3a"></a>

### 3A　拆上游依赖，统一出口与账号探测

1. 从 [Upstream](../crates/runtime/src/upstream.rs) 提取 `sealing`。先切换 [checkout](../crates/runtime/src/checkout.rs)、[邮件](../crates/runtime/src/mail.rs)、审核词表，再切换令牌、历史、对象和媒体。保留每种数据的上下文、编码和错误语义。调用隔离所用的命名空间只交给凭据适配代码。结账、邮件与审核不再持有代理和 OAuth 客户端。
2. `providers` 提供客户端和传输能力。`pool::resources` 决定出口，运行时按选定名称取客户端。保留组范围全覆盖、配置代理和数据库路线各自的过期与回退规则。显式账号出口优先。OpenAI Bridge 仅对符合条件的推理请求按物理账号稳定分流，影子账号跟随主账号。监控、配置发布和实际连接共用代理资格判断。
3. [checks](../crates/runtime/src/checks.rs) 把手动探测、强制刷新和定时检查接入同一流程。`pool` 根据模式、有效期、直连标志与探测结果决定检查或刷新，`providers` 解释凭据、目录和额度回执。保留个人账号必须取得额度的差异。轮换后先 [save_rotation](../crates/storage/src/pg/oauth.rs)，再独立探测。领取时生成新代次，保存与完成时校验代次及租期。
4. 把 `Checks::inspect` 的健康判定与 `complete_check` 的复查策略收回 `pool`。撤销后停止定时检查，其他异常 2 分钟后复查。健康时取到期前 2 分钟和账号探测周期中较早者，下限 30 秒，周期缺省 600 秒。数据库用原时钟与当前账号配置计算落库时点，样本与状态同事务写入。
5. 分开处理[状态展示](../crates/storage/src/pg/reports.rs)、[模型同步](../crates/storage/src/pg/monitor.rs)和[实际调度](../crates/storage/migrations/0104_dispatch_scope.sql)。展示保留过期、停用与未知的区别。同步保留 10 分钟新鲜度、样本匹配及目录成功条件。调度保留授权剩余时间大于 30 秒、复查未到期、无在途探测及平台例外。不得用展示标签给账号放行。

切换 [探测入口](../crates/api/src/http/federation/checks.rs) 和使用方后删除全量 `Upstream`。尚未迁移的入口直接取所需句柄，不增加兼容外壳。

<a id="b3b"></a>

### 3B　统一候选目录和调用计划

| 起点 | 迁移内容 |
| --- | --- |
| [Catalog](../crates/storage/src/pg/catalog.rs) | `storage` 批量返回组、路由、账号、授权代次、容量、成本和绑定事实。沿用 [inference_routes](../crates/storage/migrations/0080_resource_views.sql) 集合过滤，保留隐私范围、授权方式、暂停和模型限制。快照缺失或过期时查实时关系 |
| [ModelRoutes](../crates/runtime/src/routing.rs) | 用第 1 批的目录和 [pool::selection](../crates/pool/src/selection.rs) 生成 `Selection / RankedRoutes`。按路由优先级、利用率、成本、稳定 ID 排序。偏好只能重排，硬绑定失效不得回退。删掉 `available / allowed` 和重复匹配，`runtime::routing` 仅适配目录事实与具体请求 |
| [planning](../crates/gateway/src/invoke/planning.rs) | `gateway` 用具体目录值处理绑定、代次与 `into_plan`，移除 `storage` 上的 `impl gateway::invoke::Catalog` 和只剩同一实现的 `Catalog` trait。沿用 `Planner` 获取外部事实和准备请求，多目标按最大上限冻结 |
| [模型声明](../crates/storage/src/pg/routing.rs) | `pool::routes` 定义命名路线优先及 `default` 仅用于 `total_tokens` 的限制。声明与查目录共用 `declared_model`，已声明但未定价仍算已声明。`gateway` 只允许未声明模型的新会话回退一次，重新鉴权且同用户、不同组 |
| [资源治理](../crates/api/src/http/control/transfers.rs) | 导入预览、批调度、复制、影子账号与模型同步共用 [pool::resources](../crates/pool/src/resources.rs) 的资格与默认值。写入复核范围、版本、容量、采样时间和导入指纹 |
| [Token 计数](../crates/runtime/src/invoke.rs) | `providers` 提供协议及本地估算、远端计数能力。`gateway` 复用 `count_plan` 的主路线与历史，不占用调用槽。删除驱动里的平台白名单 |

<a id="b3c"></a>

### 3C　迁出历史、对象和搜索的业务逻辑

- **历史。** [history.rs](../crates/runtime/src/invoke/history.rs) 中 Messages、Responses 的内容提取、字段裁剪和编码归 `wire`。`gateway` 决定保留、压缩、续接、上限及绑定。保留流式与工具限制、非压缩时最多 128 条，以及封装后 1 MiB 上限。
- **对象。** 拆 [resolve / capture_object](../crates/runtime/src/invoke/objects.rs)。`wire` 读写公开引用，`providers` 提取远端 ID、到期时间和用量，`gateway` 校验模型、账号、授权代次、续期增量及回执一致性。保留交互对象 30 天期限与缓存创建 5 秒容差。[storage](../crates/storage/src/pg/provider_objects.rs) 按主体和授权过滤，修改前按版本占用对象，结果未知时保留占用。
- **搜索与额外额度。** 将 [Call::open](../crates/runtime/src/invoke/relay.rs) 中的搜索登记、对象占用和额度许可条件交给 `gateway`。`providers` 给出连接器额度与能力。[search_start](../crates/storage/src/pg/search.rs) 在限额适用时锁定供应商与组的当前代次，排除本次和已释放调用。展示只统计当代已结算调用，重置递增代次。额外额度按尝试登记，只记录一次消耗。
- **提交。** 驱动加载、解封并暂存本次变化。[finish_native](../crates/storage/src/pg/finish.rs) 仅在新转入已结算状态时写历史与对象，和账务同事务提交。切换[历史](../crates/api/src/http/inference/history.rs)、[对象](../crates/api/src/http/inference/objects.rs)和[搜索](../crates/api/src/http/inference/search.rs)入口，删除驱动里的 JSON 字段分支和数据库行依赖。

<a id="b3d"></a>

### 3D　收窄调用状态，统一失败证据与交付

**按生命周期拆 [DriverConfig](../crates/runtime/src/invoke.rs)。** 启动时取得并发许可，规划时借用目录和历史读取能力。`Call` 持有输入、计划、目标、通道和准入、转发、结算所需句柄，移除 `Arc<DriverConfig>`。按账号审核、拒绝记录和历史、对象写入仍在计划生成后执行。

| 环节 | 实施要求 |
| --- | --- |
| 账号审核 | 保留 [admission::start](../crates/gateway/src/invoke/admission.rs) 的顺序。首次选中账号和换号后都按该账号执行 [screen](../crates/gateway/src/moderation.rs)，再申请容量。等待同一账号时不重复抽样。驱动只执行检测与记录 |
| 准入与换号 | [stage](../crates/storage/src/pg/runs.rs) 和 [snapshot](../crates/storage/src/pg/slots.rs) 按 `pool::capacity` 的容量所有者与 RPM 范围锁定。保留组锁、轮次去重、用户与账号锁。首次满载回滚轮次、预留与扣减。换号保留用户占用和冻结报价，只释放一次旧尝试，只扣新账号适用的 RPM |
| 等待与转发 | [wait](../crates/runtime/src/invoke/wait.rs) 从读快照前计时，登记后复查、续租并离队。唤醒只允许重新准入。保留 [forward](../crates/gateway/src/invoke/relay.rs) 的首帧前绑定、检查点和追加预留 |
| 结算与交付 | 客户端断开或关停后，驱动仍要完成收尾。提交未知只用同一证据回查或重放。确认后并行唤醒等待者和交付终止帧，诊断信息仍在终止帧前。首帧后出错按原协议中止流，不再发第二个 HTTP 响应 |

**从 [Interrupted::from / outcome / Stream::next](../crates/runtime/src/invoke/relay.rs) 移出证据判定。** `providers` 用 `inference` 的共享语义解释回执，驱动补充发送阶段、输出绑定、断开、超时和租约事实。进入发送调用只表示可能已经发出。`gateway / pool` 不依赖厂商错误、HTTP 响应或数据库枚举。

1. `gateway` 结合上述事实生成已有的 [Proof](../crates/inference/src/chat.rs)。发送前取消或有明确未发证据取 `NotSent`。明确执行前拒绝取 `Rejected`。内容拒绝在绑定前取 `Rejected`，绑定后取 `Unknown`。可能发出后的超时、断开或证据不足取 `Unknown`。完整用量沿用 `Complete`。
2. [Invoke::run](../crates/gateway/src/invoke.rs) 保留唯一尝试循环。只有首次明确被拒、未绑定、另有候选且非内容或媒体拒绝时才可换号。[CallState::finish](../crates/gateway/src/call/state.rs) 决定释放、结算、复核或重放。驱动不能凭错误字符串自行补发。
3. `pool::resources` 决定暂停与复查。保留搜索例外、权限暂停、限流和不可用缺省 30 秒、超时暂停 30 秒、授权拒绝后复查。由供应商事实确定相关模型与团队范围。[pause_models](../crates/storage/src/pg/oauth.rs) 按授权代次批量更新，不缩短已有暂停。
4. `gateway` 统一 [dispatch](../crates/api/src/http/control/dispatch.rs) 的公开原因、可配置状态和重试约束。仅 429、503 可配置 1–3600 秒提示。驱动记录失败、读取规则并返回操作结果。`api` 负责状态码、响应体和 `Retry-After`。移除 `Request::start` 的状态码分支，启动失败与通道失败共用同一套公开语义。

<a id="b4"></a>

## 第 4 批　图像、音视频与实时会话

复用 [gateway::media](../crates/gateway/src/media.rs) 的启动、交接、轮询与结算流程。将 [av::begin](../crates/runtime/src/media/admission.rs) 和图像提交共用的授权、目标选择、审核与绑定规则归入 `gateway`。第 3 批的目录提供候选，保留各媒体类型不同的上限和绑定要求。

1. **[实时会话](../crates/api/src/http/media/realtime.rs)。** `api` 负责鉴权材料、客户端 WebSocket 升级与帧限制，`providers` 负责上游握手与帧格式。两端用有界通道传递输入、输出和关闭信号，不跨库传 Axum socket。`runtime::media` 持有上游连接和计时器，断开后仍提交实测时长。普通会话默认 300 秒、上限 1800 秒，实测时长封顶，`ledger` 按冻结单位取整，最低 1 单位。
2. **[语音](../crates/api/src/http/media/voices.rs)与[音频](../crates/api/src/http/media/audio.rs)。** 保留音色所有权、原账号绑定、上传与下载预算。Grok 语音轮次、合成和转写沿用 [invoke](../crates/providers/src/grok.rs) 的独立限制与结算，禁止再启动一笔普通会话。
3. **[视频查询与取消](../crates/api/src/http/media/video.rs)。** 与[后台轮询](../crates/runtime/src/media/video.rs)共用供应商请求、路径与回执解析。`providers` 提取 Seedance、Grok 等平台的用量、分辨率和产物证据。`gateway` 校验输入输出合计、缓存上限与完成证据，决定迟到结果、取消和未知终态的后果。
4. **[图像与批任务](../crates/api/src/http/media/images.rs)。** 即时与后台产物共用 `media/{id}`，保留 `video/{id}` 暂存、图片任务历史编码以及下载、删除与清理权限。[stop_media](../crates/storage/migrations/0096_media.sql) 和 [cleanup_batch_files](../crates/storage/migrations/0098_batch_files.sql) 继续负责停轮询与登记清理。
5. **合并入口。** `api::http` 处理 multipart、响应与下载，按既有顺序分派 [responses](../crates/api/src/http/inference.rs) 的搜索、视频、图像和对话输入。各分支调用已绑定操作，删除处理器互调和 [media::Endpoints / Images](../crates/api/src/http/media.rs)。

保留 [start_media / handoff / finish_media](../crates/storage/src/pg/production.rs) 的锁序、代次和提交回查。任务与准入同事务，确认首次提交后才可派发，已交接或结果未知不得再次提交。驱动只负责领取、外呼、等待、取消与产物读写。

<a id="b5"></a>

## 第 5 批　迁完 HTTP、MCP 与契约

**逐组替换挂载。** 参考 [profiles](../crates/api/src/http/control/profiles.rs)，在 `api` 内相邻定义路径、HTTP 方法、处理器、专用 DTO 与 OpenAPI。组内完成 `with_state`，父路由统一合并。每迁一组就从 [route_groups!](../crates/api/src/http/control/routing.rs) 和 [nextapi::http::routes](../crates/api/src/http/mod.rs) 同时删除对应字段与注册。保留组内复用的别名，停止跨库传递逐端点的 `MethodRouter`。

### 5A　身份、挑战和剩余资源入口

1. **先拆注册依赖。** 从 [Publication](../crates/api/src/http/control/site.rs) 和 [mail::Config](../crates/runtime/src/mail.rs) 分开站点内容、注册条件与客户端凭据。`access` 管地址规范化、域名、密码和挑战资格。`api` 持有 [Widget](../crates/runtime/src/mail/challenge.rs)、`ToSchema`、语言选择、Cookie 和浏览器交互。`runtime` 调用验证码服务、认证器和密码散列实现。
2. **切换[登录](../crates/api/src/http/control/sessions.rs)、[认证因素](../crates/api/src/http/control/factors.rs)与[通行密钥](../crates/api/src/http/control/passkeys.rs)。** `access::session` 决定登录下一步。保持条款版本检查、原名查询与邮箱回退、限流、密码核对、同意记录的顺序。依次判断 MFA 和邮箱确认。命中即返回挑战，两者都不需要才签发会话。`api` 只根据操作结果输出挑战、跳转或会话。
3. **会话与密钥。** `access` 统一会话期限、刷新、凭据代次与失效条件。[PgIdentity](../crates/storage/src/pg/identity.rs) 在原锁内校验启用状态、版本和适用的密码代次，刷新时原子消费旧会话。保留 8 小时期限、首次认证时间与刷新差异。改密、重置、停用和撤销沿用各自失效范围。
4. **[注册与邮箱挑战](../crates/api/src/http/control/accounts.rs)。** `application::registration` 组合注册限制、邀请、促销与入组条件。管理端创建、邮箱注册和外部注册复用原事务的 `provision_user`。把[模板](../crates/api/src/http/control/templates.rs)缺省值、占位符和渲染交给 `application::notifications`，预览与入队共用。驱动封装邮件，存储写入挑战与待投递材料。第 7 批只接管投递。
5. **[联合登录](../crates/api/src/http/federation.rs)。** 返回路径白名单和浏览器绑定归 `api`，`application::registration` 区分登录、注册与首次绑定，既有身份登录不重发权益。[identity](../crates/runtime/src/identity.rs) 和 `checks` 分别执行用户身份交互与上游账号授权。`pool` 判定账号可授权性，保留会话复核与一次性回调。
6. **收齐剩余入口。** [账号与组](../crates/api/src/http/control/catalog.rs)、[代理](../crates/api/src/http/control/proxies.rs)复用 3A、3B 的规则。[额度重置](../crates/api/src/http/federation/resets.rs)先查重放，仅首次领取可兑换。[推理与 WebSocket](../crates/api/src/http/inference/socket.rs) 接回 [api::http::inference](../crates/api/src/http/inference.rs)。保留前缀、协议别名、来源限制和逐轮鉴权。删除剩余 `Endpoints` 容器。

### 5B　交易、运营与 MCP

1. **[商品](../crates/api/src/http/control/products.rs)、[订单](../crates/nextapi/src/composition/commerce.rs)和[回调](../crates/api/src/http/payment.rs)。** 沿用 [notices](../crates/api/src/http/payment.rs) 的绑定方式，原样传递签名头、查询串与报文字节。`payments` 验签、解释回执并校验渠道修订。`commerce` 复用 `PlaceOrder / ConfirmPayment / ProcessRefund` 决定交易与履约。通知、主动确认和模拟支付共用确认流程。保留 `checkout/{id}` 编码、原渠道选择和浏览器绑定。
2. **交易读写。** [订阅](../crates/api/src/http/control/subscriptions.rs)、兑换、促销与返利接到 `commerce`，调账与[对账](../crates/api/src/http/control/finance.rs)接到 `ledger`，[用量与复核](../crates/api/src/http/control/usage.rs)接到 `gateway`。同批将[成员频道](../crates/storage/src/pg/members.rs)和[订阅摘要、详情](../crates/storage/src/pg/entitlements.rs)改为类型化结果。HTTP、MCP 自行呈现字符串 ID、金额和文案，删除数据库中对应的对外 JSON 拼装。
3. **[运营](../crates/api/src/http/control/operations.rs)、[审计](../crates/api/src/http/control/audit.rs)、监控与信号。** 复用 [Page](../crates/api/src/http/page.rs) 和相同的游标算法。用户列表固定 50 条，审计保留 1–100 条可选范围。保留并行查询和各指标取时，禁止向 [Reports](../crates/application/src/overview.rs) 追加无关能力。对象存储探测只绑定探测操作。
4. **审核与模板。** 将 [moderation](../crates/runtime/src/moderation.rs) 的检测器报文编码和回执解析交给 `providers`。发布、预览与调用共用 `gateway::moderation` 的规则。保留先查重放再探测的顺序。公告和模板的接口呈现归 `api`，复用 5A 的渲染逻辑。[邮件探测](../crates/runtime/src/mail.rs) 随入口接入 `runtime::mail`，驱动只返回操作失败。
5. **[工具分派](../crates/api/src/http/mcp/tools.rs)。** 将剩余分支和唯一分派入口迁入 [api::http::mcp](../crates/api/src/http/mcp.rs)。按操作组绑定所需能力。去掉每次调用克隆全部数据库句柄的闭包，删除对 `control::*` 私有函数和面板 DTO 的依赖。保留 OAuth、会话、敏感操作复核、限流和第 2 批的指纹格式。

### 5C　删除二进制 HTTP 模块

- 将 [ControlApi](../crates/api/src/http/control.rs) 与计量扩展交给 [api::contract](../crates/api/src/contract.rs)。保留操作 ID、字段可空性、响应码、前端生成键和可调用、可预览、可发布的范围差异。`export-contract` 不连接数据库。
- 用 [api::http::error](../crates/api/src/http/error.rs) 统一普通 HTTP 错误与重试头。移除 [common.rs](../crates/api/src/http/error.rs) 的第二套状态映射、[dto.rs](../crates/api/src/http/dto.rs) 的 `ErrorCode` 及逐项互转。保留协议专属错误格式。[runtime::Error](../crates/runtime/src/error.rs) 中只为匹配 HTTP 而定义的分支随调用方删除。恢复决策前不得把 `CommitUnknown` 和普通不可用合并。
- 依照 5A 分离后的配置，删除 [Integrations](../crates/nextapi/src/config/integration.rs) 对 HTTP `Publication` 的引用。部署输入和图片清理在加载时完成。[application::site](../crates/application/src/site.rs) 组合可见范围和路由事实，`api` 呈现文档、条款与公开价格。
- 用 [api::http::router](../crates/api/src/http/mod.rs) 收齐所有路由。保持 `/api/v2` 只挂一次、来源与会话边界、支付回调例外、请求大小、解压限制、拒绝计数及静态回退顺序。删除 `nextapi/src/http`、`http::Runtime` 和对应的 `mod http`。组合根只注入操作并启动服务器。

<a id="b6"></a>

## 第 6 批　收回存储层剩余决定

沿调用方追到 `include_str!`、函数、视图与触发器。短 SQL 就近保留，复杂跨表写入可放同模块的 `.sql`，写清前置锁和零行含义。只处理仍在使用的实现。

**先收齐跨查询的资格判断。** [active_grant](../crates/storage/migrations/0104_dispatch_scope.sql) 仍做来源地址、成员关系、开关、有效期和专用通道的集合过滤。`access` 给出主体与授权条件，`pool` 给出通道兼容规则。鉴权、用量和媒体读取共用该查询，区分无有效授权与已授权但通道不支持。保留 [runs](../crates/storage/src/pg/runs.rs) 准入、换号和凭据读取各自的版本与代次复核，不能用先前查询替代锁内校验。第 3 批已经收归 `pool` 的默认模型、健康与样本规则不再在事务中另写一份。

| 起点 | 归还领域的决定 | 事务保留的责任 |
| --- | --- | --- |
| [billing::reserve](../crates/storage/src/pg/billing.rs) | 钱包缺失、过期复核预留、订阅和窗口资格由 [ledger::reserve](../crates/ledger/src/reserve.rs) 判断。需要提前拒绝时复用同一条件，不在取数前后各写一遍 | 保留钱包、订阅与窗口的锁序及原有短路。有效订阅缺窗口仍拒绝。只计量不选用户资金。预留失败与 RPM、槽位一起回滚 |
| [追加与结算](../crates/storage/src/pg/finish.rs) | `ledger` 按冻结的 [CallQuote](../crates/ledger/src/posting/call.rs) 决定扣款、成本、追加和分录。换号只替换适用的账号及平台窗口 | 保留新旧窗口有序锁、余额下界与持有明细。按原资金来源释放和入账，不按当前订阅重新选取 |
| [订阅](../crates/storage/src/pg/entitlements.rs)、[兑换](../crates/storage/src/pg/community.rs) | `commerce::subscription` 决定发放、续期和撤销，`ledger::windows` 决定限额和窗口。续期与兑换共用发放步骤 | 保留原计划重放、过期续期、时区与夏令时换算、集合插入和历史预留 |
| [促销](../crates/storage/src/pg/promotions.rs)、[返利](../crates/storage/src/pg/affiliates.rs)、[退款](../crates/storage/src/pg/refunds.rs) | 复用 `commerce` 的资格、金额、返利冲回和退款证据判断，`ledger` 定义分录 | 锁内复核收款、已发放量、在途预留和领取权。恢复只补缺，未知结果不能重发或按超时解冻 |
| [终态](../crates/storage/src/pg/finish.rs)、[任务](../crates/storage/src/pg/jobs.rs)、[恢复](../crates/storage/src/pg/recovery.rs) | `CallState::finish` 决定结算、释放、复核或重放，`gateway::media` 决定媒体动作 | 先监听再读期限，断线重建。锁根后用新语句取证据，保护输出绑定、检查点和代次。重放不重复写历史、对象或分录 |

**收窄导出。** 保留 [PgPools](../crates/storage/src/pg/connections.rs) 的五组连接池和按需句柄，最外层操作持有事务，内部步骤借用。按调用方收窄 [pg::mod](../crates/storage/src/pg/mod.rs)，不整体重排目录。

- 钱包、订单与用量结果分别归 `ledger / commerce / gateway`，删除 [storage::read](../crates/storage/src/pg/mod.rs) 转发。存储内部保留 `FromRow`、数据库数值编码和持久化 JSON。同形数据不逐层复制。第 7 批还要使用的邮件任务先改成投递所需字段，避免为过渡代码公开行类型。
- 从 `pg/{tariffs,moderation,telemetry,operations,affiliates,audit}` 清除剩余 `ToSchema`，删除 `storage` 的 `utoipa` 依赖。
- 将 [postgres.rs](../crates/storage/src/pg/migration_tests.rs) 的迁移与金额编码用例移到 `storage` 库内，同步 [postgres.py](../tools/m0/postgres.py) 的目标，收回 `MIGRATIONS / numeric` 的外部可见性。

<a id="b7"></a>

## 第 7 批　邮件、通知和维护

1. 将 [mail::deliver](../crates/runtime/src/mail.rs) 和 `deliver_notices` 迁入 `runtime::mail`。只注入投递客户端、封装能力、所需存储句柄和站点地址。保留事务邮件 HTTP 接口与原幂等键。SMTP 只用于配置指定的主机与收件箱探测、试发。
2. [application::notifications](../crates/application/src/notifications.rs) 给出通知对象、日界、阈值、退避与终态。替换 [signals](../crates/storage/src/pg/signals.rs) 和 [operations](../crates/storage/src/pg/operations.rs) 中的重复判断。数据库负责聚合、去重、批量领取、发送前资格复核与条件提交。三类邮件保留各自时限和重试方式。
3. 从 [composition](../crates/nextapi/src/composition.rs) 和 [maintenance::maintain](../crates/runtime/src/maintenance.rs) 同时删除报表回调。独立运行 10 秒报表循环，启用邮件时才调度报表，每轮最多投递 10 封。慢外呼不得阻塞日志更新、清理与分钟聚合。保留入口拒绝计数差值，写入结果未知时不盲目重放。
4. 挑战和站内通知按 2 秒轮询，本地维护 10 秒，候选与信号刷新 30 秒，账号检查 30 秒，退款扫描 45 秒。各驱动保留原并发预算和错过周期的处理。沿用 Tokio 任务与取消令牌，不建通用任务框架。

| 通道 | 保留的投递语义 |
| --- | --- |
| [邮箱挑战](../crates/storage/src/pg/accounts.rs) | 10 分钟有效，最多 5 次，按 `15 秒 × 2^已尝试次数` 退避。换发后旧任务不能确认新挑战 |
| [站内通知邮件](../crates/storage/src/pg/presence.rs) | 按尝试序号每次递增 2 分钟，第 5 次后到期清理。保留地址验证时间、退订和 24 小时窗口 |
| [运营邮件](../crates/storage/src/pg/operations.rs) | 120 秒领取期，按消息种类复核权限，第 5 次失败终止。按任务与尝试次数条件提交 |

删掉 `nextapi::mail` 以及 [lifecycle::External](../crates/nextapi/src/lifecycle.rs) 为投递持有的完整配置和数据库句柄。进程只启动已装配的任务并监督退出。

<a id="b8"></a>

## 第 8 批　让 nextapi 只负责装配与进程管理

| `nextapi/src` 保留位置 | 保留的实现 | 迁走的实现 |
| --- | --- | --- |
| [main.rs](../crates/nextapi/src/main.rs) | 进程入口、启动模式选择和退出 | 参数、标准输入输出、错误文案与契约导出交 [api::cli](../crates/api/src/cli.rs) 和 `api::contract` |
| [config](../crates/nextapi/src/config.rs) | 环境变量、文件与部署输入 | 代理回退、模型别名、支付修订、协议策略随首次使用分别交给 `pool / providers / payments / api`。本批删除 [Integrations::load](../crates/nextapi/src/config/integration.rs) 残余分支和 `Configured = Option<Arc<Integrations>>` 的传递 |
| [composition](../crates/nextapi/src/composition.rs) | 创建池、客户端、并发预算与取消令牌，绑定操作、路由组和驱动 | 维护命令绑定现有查询，结果 JSON 与错误文案交 `api::cli`。清除注入闭包里的授权、业务选择与错误翻译 |
| [lifecycle](../crates/nextapi/src/lifecycle.rs) | 监听、就绪、信号、任务监督与排空 | 任务循环归各驱动。数据库期限监听仍由 `PgRecovery` 维护连接和快照 |

**安装与命令。** [bootstrap](../crates/api/src/cli/installation.rs) 的输入上限保留 32 KiB。`api::cli` 读写输入输出，`access` 校验新凭据，`runtime::credentials` 计算散列，[PgInstallation](../crates/storage/src/pg/installation.rs) 保留独占锁、首位管理员和安装材料。仅 `init` 执行迁移。

`version / export-contract` 离线运行。[releases](../crates/runtime/src/releases.rs) 执行候选程序的版本查询与预检，返回结构化结果，`api::cli` 生成对外 JSON。维护命令保留先查安装状态再解释操作数的顺序和 `--apply` 语义。

**按生命周期关停。** 从第 3 批开始按下表归属任务，本批收齐进程监督。`TaskTracker` 负责跟踪和排空，常驻任务保留退出结果供进程监督，区分单轮失败和循环意外退出。

| 生命周期 | 责任与退出条件 |
| --- | --- |
| HTTP 请求与客户端连接 | `api` 在断开时关闭相应通道，停止新一轮输入。升级连接纳入任务跟踪，不持有上游结算权 |
| 已准入调用与外部动作 | 对应驱动持有许可、租约和任务。发送前可取消，可能已发出时按证据收尾。已交接或提交未知的动作由原持久流程继续恢复，不随 HTTP 请求重发 |
| 进程常驻任务 | 取消后停止新领取，已领取工作按原租约与代次收尾。探测、退款、媒体和邮件的单轮失败由各自流程处理，循环意外退出要报告。`PgRecovery` 监督失败触发进程取消 |

停收后 HTTP 最多排空 20 秒，再等待任务 15 秒，随后结束恢复监督，用 2 秒查询待恢复调用。未完成的持久意图交恢复流程。

**清理。** 删除失效重导出、专属状态、空转发文件、SDK 依赖和整段注释旧实现。保留 `embed-web / fixtures` 的功能转发，模拟入口与生产入口同属 `api`。同步受迁移影响的契约生成、部署说明和工具源码路径。

<a id="boundaries"></a>

## 防止职责再次回流

| 启用时点 | 随该批落实的约束 |
| --- | --- |
| 第 1 批 | 同步 [技术设计 §2.1](04-technical-design.md) 与 [workspace.py](../tools/m0/workspace.py)。16 个成员精确匹配，实际依赖必须是允许集合的子集。补齐 `api → core-types / gateway / ledger`。保留别名、可选、开发、构建依赖、纯业务库和传递隔离检查。`application → commerce` 仅在直接使用交易规则时声明 |
| 第 3 批起 | 通过 [runtime 模块边界](#runtime) 和私有字段限制访问范围。驱动不接收 `PgPools` 或整份部署配置，`Call` 不持有 `DriverConfig`，邮件、结账与审核不依赖推理客户端。移除旧类型和重导出，禁止换名保留同样的依赖集合 |
| 第 5、6 批 | 在既有工作区检查中限制生产代码。`nextapi` 可启动服务器，不定义路由、处理器或 OpenAPI 操作。`storage` 不依赖 `utoipa`，`runtime` 不导入 `storage::pg::*` 数据库行。无需新增检查框架或代码行数门槛 |

**后续维护。** 改复查周期只改 `pool`，改换号与终态只改 `gateway`，改邮件退避只改 `application::notifications`。已有事实足够时，调整规则不应修改驱动。新增入口复用已有操作，只有交互、等待、并发、取消或恢复方式变化才扩展 `runtime`。

<a id="acceptance"></a>

## 终局验收记录

### 八批落点

| 批次 | 规则与执行边界 | 复核重点 |
| --- | --- | --- |
| 1 计价与准入 | `ledger` 计算费率和计量，`gateway` 组合计价、发现与准入，`pool` 负责选路 | 发布、预览和实际调用共用模型匹配与倍率规则。HTTP 只转换协议参数和结果 |
| 2 成员与委派 | `access` 判权限与委派，`pool` 判容量，`application::members` 组合变更 | 面板与 MCP 共享操作，事务内复核授权、版本和锁定集合，重放也要授权 |
| 3 调度与推理 | `pool` 判健康、复查和候选，`gateway` 判尝试、证据、历史绑定与终态，`wire` 解释协议字段 | 驱动只取事实、等待、调用、封装与交付。展示、同步和实际调度各自保留资格条件 |
| 4 媒体 | `providers` 解释厂商能力与回执，`gateway::media` 给出首次派发结果，`ledger` 计量 | 音视频仅在获得派发权后交给跟踪任务。实时连接关闭输入与接收端，结算仍由驱动完成 |
| 5 入口 | `api` 负责 HTTP、MCP 和契约，组合根绑定同一组用例 | 会话与 MCP 复用限流绑定，保留各自的限额和桶。普通错误、协议专属响应及提交未知保持区分 |
| 6 存储 | `storage` 持有锁、事务、条件更新与集合查询，锁内使用领域决定 | 普通读写由具体句柄实现操作端口。迁移、幂等、审计、发件箱和恢复保持原事务边界 |
| 7 邮件与维护 | `access` 判挑战资格，`application` 组合投递对象、退避和报表，`runtime` 执行投递 | 外呼、报表与本地维护独立运行，逐轮失败按租约和代次恢复 |
| 8 组合根 | `nextapi` 读取部署输入、绑定驱动和路由、监督常驻任务。`api::cli` 管命令输入与呈现，`PgInstallation` 管安装锁与落库 | 支付首次外呼由 `commerce` 决定。模拟服务、Redis 订阅、恢复监督和各常驻循环的意外退出可见。关停顺序见[部署说明](../deploy/README.md) |

### application 端口取舍

按生产源码中的具名 trait 统计，66 个端口共 198 个方法，其中 32 个端口有两项操作。逐项按消费方、共同状态和读写权限复核。删除仅含一次校验的 `Sensitive`，由多个入口复用同一次函数绑定。原 MCP `Store` 分成授权管理与协议会话两个端口，同一个 `PgMcp` 实现二者。总数保持 66。

| 模块与数量 | 保留理由 |
| --- | --- |
| `login / factors / passkeys / keys / registration（含 email）/ mcp` · 8 | 登录、二次验证、设备、密钥、注册和账户安全各自维护成组操作。授权管理与会话调用方只获得所需的 MCP 能力 |
| `members / profiles / catalog / proxies / dispatch` · 10 | 成员变更、资料、目录读写、批量预览与执行、模型可用性、代理和调度策略分别绑定。目录查询与修改可由面板和 MCP 共用 |
| `checkout / finance / promotions / vouchers / subscriptions / rebates / resets` · 15 | 浏览器回调、商品、下单、管理和退款的副作用及权限不同。对账、修复与限额分开，交易与权益按各自读写范围暴露 |
| `audio / video / images / image_stores` · 9 | 语音、音频、视频文件与生成、图像提交、任务读取、下载和存储配置使用不同的驱动或资源预算 |
| `moderation / monitoring / operations / signals` · 14 | 检测外呼、审核记录、监控读取、配置修改、清理、报表、探测和告警按操作分组，读侧无需持有命令能力 |
| `overview / usage / audit` · 5 | 概览、成员、用量聚合、明细与审计的消费范围和投影不同，共用底层查询句柄 |
| `site / announcements / notifications` · 5 | 站点配置、公告阅读、发布、模板与收件对象各自成组，投递客户端只交给执行流程 |

### 依赖、转发与类型所有权

- [工作区检查](../tools/m0/workspace.py)按[依赖表](04-technical-design.md)校验 16 个成员及声明的依赖，覆盖别名、可选、构建与开发依赖。检查 API 和运行时的传递隔离，限制组合根直接引入数据库与网络客户端、声明路由或解析命令。源代码检查防止驱动重新依赖连接池集合、整份配置和数据库行。业务归属仍需按上表复核。
- `runtime` 的推理、媒体、审核、身份、支付、退款、邮件与维护分别装配。共享的任务跟踪只处理执行和等待。实时模型枚举和模拟连接上下文上限归 `providers`，代理回退配置校验归 `pool`。增加业务规则时先检查[对应领域](#runtime)。
- `PgMcp` 的 13 个操作与 `PgOverview` 的 9 个操作直接在端口实现中执行，代理、审核和站点设置也清除同名转发。保留需要锁内复核、并行读取、外部交互或错误语义转换的调用边界。
- 下单沿用一份可持有的 `commerce::Place`，事务和交易流程借用它。安装状态与版本信息由 `application::installation` 共享。数据库行、历史编码和 OpenAPI DTO 只在各自边界转换，领域逻辑不依赖这些表示。

### 验证结果

- 格式、工作区全目标编译和 Clippy 严格检查通过。Clippy 覆盖默认配置和全部功能。矩阵检查覆盖 304 个用例、37 个工具。工作区检查核对 16 个 crate、65 条直接依赖，并拒绝 11 个违规样例。
- `cargo test --locked --workspace` 通过 133 项。默认跳过的 27 项连同 2 项仅在 `fixtures` 下编译的用例，由 [postgres.py](../tools/m0/postgres.py) 在隔离 PostgreSQL 和 Redis 上执行。首次并行执行有 1 项建立 Redis 连接时返回不可用，保持原超时与断言，串行和默认并发复验均通过全部 29 项。
- `bun run generate --check` 与 `bun run typecheck` 通过。已提交的前端生成文件与导出契约一致。
- 全功能二进制通过本地模拟模式进程验收，覆盖离线命令、安装输入边界与并发初始化、维护参数顺序、清理预览与执行、候选版本预检、就绪探针、SIGTERM 与 SIGINT 排空，以及 Redis 订阅中断后的失败退出。
