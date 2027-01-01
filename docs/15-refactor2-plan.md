# NextAPI 第二轮重构实施计划

以 `096e05b` 为起点，工作区从 13 个 crate 调整为 16 个。新增 [api](#api-modules)、[application](#application-modules)、[runtime](#runtime-modules)。[storage](#storage-modules) 专注持久化，唯一二进制 `nextapi` 负责装配与进程生命周期。保持现有协议、账务语义和部署方式，表结构重设计另排。

<a id="order"></a>

## 1. 实施顺序

**先交付组策略发布。** 用 `PUT /api/v2/admin/groups/{id}/policy` 串起入口、授权、规则、事务和装配。按下表的依赖顺序推进，R1–R9 标识同一业务操作在不同批次的改动。

| 顺序 | 实施内容 |
| --- | --- |
| [0](#b0) + [1](#b1) | 同步删旧模型和失效依赖，拆出首批需要的连接句柄 |
| [2](#b2) + [3](#b3) | 接通 R1 组策略发布，移除旧 PUT。随首个调用加入 `api / application` |
| [4A](#b4a) → [4B](#b4b) | 统一 R4 成员、R6 委派写入，再迁注册与登录，接入 `runtime` |
| [5A](#b5a) → [6A](#b6a) → [6B](#b6b) → [6C](#b6c) → [6E](#b6e) → [6F](#b6f) | 推理、路由、容量、计费、终态和媒体 |
| [5B](#b5b) → [6D](#b6d) | 退款、支付与履约。4B 后可独立推进，订阅窗口按 6C 的分工只拆一次 |
| [7](#b7) → [8](#b8) | 迁完剩余查询、维护和部署，清理导出与依赖 |

**每次只改一条可切换的操作。** 将决定移回所属模块，原事务或驱动调用它，所有入口一起切换，随即删除旧实现及专属状态。迁移期间旧入口可用新能力，新库不得反向引用 `nextapi`。同一路由方法只注册一次，禁止新旧实现双写或重复派发。

- 增加查询字段只改投影和呈现。修改规则只改决定函数，缺事实时再改查询。新增入口直接复用已有操作。
- 不预建空库、目录和接口，不单排改名、搬文件或格式化。第 2–3 节的模块名表示归属，只有独立变化的实现才拆文件。
- 本文源码链接指向迁移前的位置。

[实施顺序](#order) · [工作区](#owners) · [重点模块](#boundaries) · [事务与 SQL](#sql) · [实施步骤](#work) · [发布边界](#release)

<a id="owners"></a>

## 2. 工作区与模块归属

### 2.1 直接依赖

下图是允许的工作区依赖上限，按实际使用声明。只有 `nextapi` 能引用 `api` 或 `runtime`。

```text
core-types   → 无
inference    → core-types
wire         → core-types、inference
access       → core-types
pool         → core-types、inference
ledger       → core-types
commerce     → core-types、ledger
gateway      → core-types、inference、pool、ledger
application  → core-types、access、pool、commerce、ledger
outbound     → 无
providers    → core-types、inference、wire、outbound
payments     → core-types、commerce、outbound
storage      → core-types、access、pool、ledger、commerce、gateway、application
runtime      → core-types、inference、wire、access、pool、ledger、commerce、gateway、
               application、storage、providers、payments、outbound
api          → core-types、inference、wire、access、pool、ledger、commerce、gateway、application
nextapi      → api、runtime、storage、providers、payments、outbound 及装配直接用到的业务库
```

`api` 与 `runtime` 互不引用。`api` 不得直接或间接引用 `storage / providers / payments / outbound`，也不引入数据库、Redis 或出站客户端。`application` 只接收业务值和显式事实，与领域库一起保持对运行时、框架和适配器的隔离。

### 2.2 领域、外部适配与组合根

按[现有功能与 Sub2API 的规模](01-research.md#scale)划分。

| crate | 模块分工 |
| --- | --- |
| [core-types](../crates/core-types/src) | `id / money / time` 管强类型 ID、金额、币种和时间区间。业务舍入留在计价处 |
| [inference](../crates/inference/src) | `operation` 定义 `CallOperation / MediaMeasurement`。`chat / native / tools` 管生产请求、工具、流片段和用量证据。保留 `Platform` |
| [wire](../crates/wire/src) | `chat / messages / responses / gemini / native / search` 编解码，`sse` 分帧，`adaptation` 做协议转换 |
| [access](../crates/access/src) | `identity / session` 管身份与失效，`policy / delegation` 管权限和委派，`membership` 管成员与授权变化。`console` 只投影可见动作 |
| [pool](../crates/pool/src) | `routes` 发布与匹配，`resources` 管组、账号、代理及调度，`selection` 排序、利润和绑定，`capacity / wait` 定义占用归属、RPM 范围与等待契约 |
| [ledger](../crates/ledger/src) | `meter / spec` 管单位，`pricing / charge` 算价和舍入，`reserve / windows` 选资金与额度，`posting / posting/call` 管结算、调整和冲正 |
| [commerce](../crates/commerce/src) | `order` 管条款和订单状态，`payment / rail / refund` 管交易流程和渠道契约，`entitlements / rebate / top_up` 管权益、返利和充值。分录交 `ledger` |
| [gateway](../crates/gateway/src) | `call` 管计划、尝试、租约和终态，`invoke` 组织选路、准入与转发，`meter` 映射计量，`moderation` 决定审核结果，`media` 管任务交接 |
| [outbound](../crates/outbound/src) | 保留 `lib.rs` 的地址、DNS、直连与代理客户端构造，`tls` 管 TLS。无业务重试 |
| [providers](../crates/providers/src) | `connector / adaptation / transport` 完成单次请求，`oauth / oidc / resets / probe / quota` 管授权与探测，`images / batch / media` 管远端作业。平台模块只保留差异 |
| [payments](../crates/payments/src) | `rail` 构造与分派渠道，`product` 解析渠道配置。各渠道实现报文、验签和回执，共用金额编码 |
| [nextapi](../crates/nextapi/src) | `main.rs` 启动和退出，`config` 读部署输入，`composition` 选实现并接线，`lifecycle` 监督、取消与排空。无路由、业务分支和任务循环 |

<a id="boundaries"></a>

## 3. 四个重点库

**接线规则。** 先复用现有契约。单个操作可直接绑定异步函数。同一组方法反复一起使用时，在操作所属库定义窄接口，由现有句柄直接实现，组合根按组注入。避免逐接口增加服务、仓储和转发闭包。

- 参数与结果归操作所有。将 [storage::read](../crates/storage/src/read.rs) 中入口需要的钱包、订单、用量结果分别归入 `ledger / commerce / gateway`。数据库行和历史编码留在适配器，协议字段留在入口。同形数据只构造一次。
- 适配器把错误转成操作失败，保留失败阶段、是否发出、提交确定性与重试提示。`api` 决定对外呈现。组合根不翻译错误。
- 模块默认私有，一个公开能力保留一个导入路径。兄弟模块互相调用时，把协调步骤提到共同上级，避免双方持有完整的上层状态。

<a id="application-modules"></a>

### 3.1 application · 跨域决定与共享值

只接收事实，返回决定或查询结果。允许 `storage` 在持锁时同步调用。单域操作直接使用所属库，保留 `Invoke / PlaceOrder / ProcessRefund` 的原有流程。

| 模块 | 输入与结果 |
| --- | --- |
| `write` | `WriteMeta` 携带幂等键、指纹和来源证明。共享写入失败区分冲突、版本不符和提交未知。动作和目标由具体操作确定 |
| `members` | 用锁内成员关系、版本和权限事实组合 `access / commerce / pool` 的决定，返回整批变更范围 |
| `registration` | 区分新建、登录、首次绑定，组合钱包、容量、组关系与权益初始化 |
| `overview` | 工作区与运营概览的查询范围、共享结果及必要的跨域计算。固定投影只定义结果 |
| `site / notifications` | 前者组合发布内容、可见范围和设置变更，后者决定通知对象、投递条件与终态 |

<a id="runtime-modules"></a>

### 3.2 runtime · 执行与恢复

负责等待、外呼、并发、取消和任务回收。纯数据库操作直接绑定存储能力。手动触发与定时任务复用同一次执行函数。

| 模块 | 执行内容 | 决定归属 |
| --- | --- | --- |
| `credentials / identity / mail` | 密码散列与核对、外部身份交互、挑战与投递 | `access / application` |
| `checks` | 上游授权、探测、轮换和额度重置 | `pool` 约束资源，`providers` 解释回执 |
| `invoke/planning` | 读取快照、历史与对象，取得凭据，准备上游请求 | `pool` 选路，`gateway` 组织尝试 |
| `invoke/wait`、`invoke/relay` | 单次准入、等待、续租、上传、背压与交付 | `gateway::invoke` 控制唯一的尝试循环 |
| `media / moderation` | 作业领取、轮询与产物读写，检测器队列和超时 | `gateway::media / moderation` |
| `checkout / refunds` | 渠道交互、结账动作恢复、退款派发和扫描 | `commerce` |
| `maintenance / releases` | 前者调度刷新、通知、汇总与清理，后者执行候选程序 | 维护规则归所属操作，命令呈现归 `api` |

拆 [Integrations](../crates/nextapi/src/integrations.rs) 时，`nextapi::config` 读文件，组合根把各项配置交给对应构造函数。旧入口复用迁出的实例，避免重复创建客户端。`runtime` 内共用一份封装与解封实现，保留令牌、历史、结账、产物各自的上下文和历史格式。

<a id="storage-modules"></a>

### 3.3 storage · 按事务组织读写

[pg](../crates/storage/src/pg) 按下表归并。每笔事务由最外层操作开始和提交，内部步骤借用事务，最多开放到 `pub(in crate::pg)`。连接池、SQLx 行和事务不出库。

| 目标模块 | 迁入内容 |
| --- | --- |
| `connections / command` | 前者管理连接池与句柄。后者管命令登记、来源锁定、重放、审计和提交回查，直接复用 `identity::delegation` 的锁定步骤 |
| `identity` | `accounts / sessions / factors / members / delegation / profiles`。合入 `oauth` 用户绑定、`presence` 设备与通行密钥、`mcp` 委派记录 |
| `routing` | `groups / routes / accounts / proxies / authorizations / candidates / dispatch`。收回资源维护、上游授权与重置、账号出口、批调度和候选刷新 |
| `billing` | `pricing / tariffs / wallet / windows / posting / rebuild`。收回 `catalog / members` 的价格、`entitlements / runs` 的额度和账务步骤 |
| `commerce` | `orders / checkout / payments / refunds / entitlements / affiliates / promotions / vouchers`。交易快照和回执映射集中到 `checkout`，消除订单和支付互引 |
| `calls` | `runs / slots / finish / provider_objects / search / moderation`。合入 `dispatch` 的历史、尝试与失败记录 |
| `media` | `jobs / production / batch / voices / image_stores`。任务、远端引用和产物归属 |
| `recovery` | 期限监听、到期处理，以及同时涉及调用和图片的复核事务。退款恢复交 `commerce::refunds` |
| `ops` | `settings / mail / announcements / audit / monitor / signals / telemetry`。合入模板、投递、公告、备份与运行设置 |
| `reports` | `overview / usage / metrics` 与 `management` 的跨域投影。单域详情回各自模块 |
| `import / installation` | 前者消费 `migration::Batch`。后者接管 `PgIdentity` 的迁移、预检、安装独占锁、初始化与安装材料 |

上层可直接复用下层事务步骤。箭头表示调用方向，锁序以原事务为准。

```text
recovery → media → calls → billing
installation → identity → commerce → billing
```

`redis` 共用连接，分开等待队列与短期限流，`wait.lua` 跟随等待实现。硬容量与消费 RPM 仍在 PostgreSQL。

<a id="api-modules"></a>

### 3.4 api · 按协议组织入口

| 模块 | 职责 |
| --- | --- |
| `http/{boundary,session,error}` | 传输限制、来源、请求 ID、Cookie、身份提取、响应头与错误呈现 |
| `http/control` | 按下表挂载控制面。处理器、专用 DTO 和 OpenAPI 声明相邻 |
| `http/{inference,media}` | 模型、会话、搜索、计数与流，图片、音视频和产物。共用凭据提取与混合协议分派放在父级 |
| `http/{payment,health,assets}` | 原始回调与回执、就绪与存活、静态资源和导航回退 |
| `mcp` | 连接、OAuth、工具目录、参数与结果。与 HTTP 共用操作，禁止调用面板处理器 |
| `cli / contract` | 参数、标准输入输出和退出码，汇聚已有契约与导出扩展 |

[控制面](../crates/nextapi/src/http/control)每组只接收所需能力，局部 `with_state` 后交给父路由挂载。

| 路由组 | 归属 |
| --- | --- |
| `identity` | 登录、注册、绑定、认证因素、通行密钥、会话和个人密钥 |
| `members` | 成员、属性、改组、委派与管理授权 |
| `routing` | 组、路由、账号、代理、候选、调度、上游授权和探测 |
| `billing` | 价格、费率、成本预览、余额调整、用量与对账 |
| `commerce` | 商品、订单、收款、退款、订阅、推广和兑换 |
| `operations` | 概览、审计、监控、复核、站点、设置、模板和通知 |

<a id="sql"></a>

## 4. 事务与 SQL

沿 Rust 调用追到 `include_str!`、函数、视图、触发器与约束。同名函数按签名和迁移顺序定位生效定义。

| 逻辑 | 实现方式 |
| --- | --- |
| 资格、优先级、缺省值、计价、资金来源和状态转换 | 在需要决定的位置读取最小事实，交给业务模块，原事务执行结果。删除 SQL 和事务代码中重复做决定的分支 |
| 授权范围、过滤、时区、聚合、排序和分页 | 业务模块提供口径与参数，数据库执行集合运算。过滤必须先于计数、排序截断和分页 |
| 锁、硬容量、余额下界、唯一性、版本与代次 | 保留条件写入。按操作解释零行，区分未命中、已执行、冲突和资格变化。不得擅自换候选或资金来源 |

**命令事务的顺序**

1. 保留原来先于重放的拒绝。[command](../crates/storage/src/pg/command.rs) 在锁内复核主体、来源、委派与版本，按主体、动作和幂等键查重并比较指纹。目标版本及重放所需的范围检查留在原位置。
2. 新命令按原锁序和隔离级别取事实。区分锁后新语句快照、`now()` 与 `clock_timestamp()`。需要前一步写入结果时就地再作决定。锁内不新增外呼。
3. 批量条件更新并核对行数。业务记录、命令结果、审计和发件箱按原边界提交。条件失效整笔回滚，保留明确需提交的等待或复核状态。
4. 区分 `commit` 和 `commit_intent`。后者丢失提交回执时，即便回查到记录也不能授予首次派发权。外呼在事务外进行，未知结果沿原证据核实。

短 SQL 就近保留。复杂 CTE 和跨表写入放同模块的 `.sql`，写明参数、前置锁及零行含义。改动查询时写明列名、绑定参数，动态结构限已知片段。保留原子集合语句，避免逐行往返和扩大锁范围。业务判断迁出后移除旧数据库函数的线上调用，历史迁移保持原样。

<a id="work"></a>

## 5. 逐批实施

<a id="b0"></a>

### 第 0 批　删除旧调用与路由模型

与第 1 批一并调整依赖。混合文件按符号删，保留仍被生产路径使用的定义。

- [gateway](../crates/gateway/src) 删除 `plan` 的旧 `CallPhase / Call / Plan`，移除旧 `relay / rpm` 及闲置的 `Clock / meter::Evidence`。保留 `chat::Plan / CallState::finish / Invoke::run / invoke::relay`。
- [pool](../crates/pool/src/lib.rs) 删除旧 `catalog / routing / decision / health`。保留 `OptionState / select / Selection / WaitRoom`。新路由规则从生产发布路径提取。
- 移除 `gateway → access` 和旧 `pool → inference`。后者等 `pool` 直接使用生产平台或操作类型时再加入。

<a id="b1"></a>

### 第 1 批　工作区与连接句柄

1. 同步 [Cargo.toml](../Cargo.toml)、[技术设计 §2.1](04-technical-design.md) 和 [workspace.py](../tools/m0/workspace.py)。去掉固定 13 个成员、39 条边，让设计表与实际依赖保持一致，覆盖别名、可选、开发及构建依赖，并保留传递隔离。新库首次使用时更新锁文件，`application` 纳入纯依赖限制。
2. 拆 [PgStorage::from_options](../crates/storage/src/pg/connections.rs)。每实例共享一组 `ordinary / renewal / settlement / callback / recovery` 池，保留上限 `24 / 4 / 8 / 2 / 2`、空闲探测和取连接超时。先提供会话和发布句柄。
3. [composition](../crates/nextapi/src/composition.rs) 按组绑定句柄，旧路由暂用原状态。字段失去消费者即移除对应 `FromRef`，不再给 `Services` 增补全量镜像。

<a id="b2"></a>

### 第 2 批　接通 R1 的公共依赖

1. 拆 [common](../crates/nextapi/src/http/common.rs) 和 [boundary](../crates/nextapi/src/http/boundary.rs)。`User / Admin` 从局部状态取会话读取与限流能力。`access` 根据 `admin_only / exempt_admin_control` 等事实决定准入。保留重操作、来源、解压、支付回调例外、拒绝顺序和计数。
2. 从 `WriteRequest` 提取 `WriteMeta`，将 [mcp::Binding](../crates/storage/src/pg/mcp.rs) 归入 `access::delegation`。推理来源由已认证的 `Invocation` 提供授权、组与通道事实。存储方法固定动作和目标，在内部构造 `Command`。
3. 新旧控制路由各自绑定状态后合并，共用 `origin`，只挂一次 `/api/v2`。保留全站 `context / enforce`、请求大小与唯一回退。已有 [ControlApi](../crates/nextapi/src/http/control.rs) 声明随处理器迁移，按路径和方法合并，保持原有导出范围。

<a id="b3"></a>

### 第 3 批　R1 组策略发布

1. 拆 [publish](../crates/nextapi/src/http/control/governance.rs)。`api::http::control::routing` 依次取身份、组 ID 和原请求体，先算指纹。`display_upstream` 省略表示保留，空列表恢复公开名。
2. 把 [ProxyPolicy](../crates/nextapi/src/http/control/proxies.rs) 和 [ModelRoutes](../crates/runtime/src/routing.rs) 的平台支持、别名映射作为只读事实交给 `pool::routes`。非混合模式规则为空，混合模式最多 128 条。按 `(endpoint, pattern, prefix, priority)` 判重。允许 `*`，禁止显式 `images`。保留平台集合、模式和改写链限制。历史解码不得直接生成受检发布值。
3. 规则通过后再解析版本。绑定的 [publish_routes](../crates/storage/src/pg/routing.rs) 接收主体、写入材料、组 ID、版本与受检值。混合组不能有指定适配器的路由，非混合组须接纳组内所有账号平台。`pool` 定义兼容条件。SQL 保留版本和 `channel_accepts` 保护，沿用原 JSON 和 `Stale / Invalid` 区分。展示名更新失败一并回滚。
4. 旧 `get(group_policy).put(publish)` 只留 GET。新组注册 PUT，成功仍回 `204`。删除原处理器和无约束的发布入口。

<a id="b4a"></a>

### 第 4A 批　R4 成员与 R6 委派写入

**改组。** [edit_members](../crates/nextapi/src/http/control/members.rs)、批量 PUT 和 [admin_update_user](../crates/nextapi/src/http/mcp/tools.rs) 的改组分支共用 [change_members](../crates/storage/src/pg/identity/members.rs) 的单笔命令事务。

1. `application::members` 处理 1–100 人、最多 100 组、至少一项变更。区分省略与空列表。`pool` 约束容量 `0..=10000` 和正 RPM。
2. 按 ID 有序锁定目标，复核启用状态、管理员身份、版本、数量、目标组与关系。`access` 决定关系和授权失效范围，`commerce` 决定失去资格后的订阅撤销。
3. 按原序批量更新授权、订阅、关系、容量、版本与逐目标审计。保留 [0064](../crates/storage/migrations/0064_members.sql) 和历史预留。删除成员时撤销授权，停用成员时停用现有授权并处理会话与凭据代次。两者均不套用改组撤订逻辑。

**多入口写入。** [Tool::allowed](../crates/nextapi/src/http/mcp/tools.rs)、`Command::check` 和 `mcp::guard` 共用 `access` 的动作与范围定义。发现、执行和重放各自在原时点授权，事务复核委派、会话和当前主体。

- `Tool::parse` 直接提取参数，去掉伪造的 `HeaderMap`。MCP 版本按原格式带双引号参与指纹计算。保留各协议对空格、引号和缺省值的差异。指纹仍按 `(target, 原 If-Match 字节或缺省, body)` 序列化，保留字段顺序、单人转批量结构与 `mcp/{delegation}/{tool}/{key}` 命名。
- [余额调整](../crates/nextapi/src/http/control/commerce.rs) 与 `admin_update_user_balance` 共用 `ledger::Adjustment` 和 [PgAdjustments::adjust](../crates/storage/src/pg/ledger.rs)。MCP 调账不要求 `revision`，改名、启停与改组仍按各自版本执行。
- 迁移期间保留一个 MCP 分派入口，逐项改用迁出的操作。最后一个工具切换后再把分派入口移到 `api::mcp`。

<a id="b4b"></a>

### 第 4B 批　R4 注册、登录与绑定

1. 合并 [bootstrap](../crates/nextapi/src/bootstrap.rs)、登录和密码修改的重复实现。`access::session` 区分新密码 12–256 字节限制与旧凭据核对。`runtime::credentials` 负责散列与核对。[Mailer](../crates/nextapi/src/mail.rs) 的地址、域名和注册资格回到 `access`。
2. 拆 [联合登录](../crates/nextapi/src/http/federation/mod.rs)。`api` 处理参数、浏览器绑定和 Cookie，`runtime::identity` 执行登录与绑定，`runtime::checks` 执行上游授权。只传条款版本、注册条件、`external_group / first_binding_group` 等事实，移除对整份 `Publication / Integrations` 的依赖。
3. 各创建路径在原事务内复用 [provision_user](../crates/storage/src/pg/accounts.rs)。注册邀请与普通兑换继续共用 [redeem_credit](../crates/storage/src/pg/community.rs)，保留 `registration_only` 区分。`ledger` 定义初始钱包，`pool` 提供容量与 RPM 默认值 `4 / 120`。

| 来源 | 保留的差异 |
| --- | --- |
| 邮箱 | 按原序处理域名配额锁、挑战、创建、初始化、推荐、邀请、促销、条款和入组 |
| [外部身份](../crates/storage/src/pg/oauth.rs) | 按颁发者和主体匹配。已有身份登录不重发权益。首次注册与首次绑定分开，保留组织同步、`first_identity_grants` 和 [map_display](../crates/storage/migrations/0091_profiles.sql) |
| 管理员创建 | 新命令才初始化，不套用邮箱促销 |
| [安装](../crates/storage/src/pg/identity.rs) | 切出 `pg::installation`，保留首位管理员、独占锁、安装材料和审计 |

<a id="b5a"></a>

### 第 5A 批　R8 推理与流式交付

1. 将 [chat](../crates/gateway/src/call.rs) 的 `Invocation / Plan / Permit / Lease / Finish` 与 `CallState` 归入 `gateway::call`。[execution](../crates/gateway/src/invoke/admission.rs) 的 `Admission / Runtime / start / acquire` 归入 `invoke::admission`。由 [Invoke::run](../crates/gateway/src/invoke.rs) 统一尝试与重试，消除 `chat ↔ invoke` 互引。
2. 拆 [Intent::read](../crates/api/src/http/inference.rs)。`api` 读路径、连接与头，`wire` 解码，`inference` 表达版本、Beta 和会话意图，`gateway` 判兼容性，`providers` 只准备上游请求。
3. 将 [Request::start](../crates/runtime/src/invoke.rs)、历史、对象、`ModelRoutes` 适配、`Integrations::credentials` 与检测器迁到对应驱动。去掉 `Deployment / ErrorCode` 回指。旧发现、预览和混合入口先消费迁出的能力，6A 收敛匹配规则，6F 再移交混合入口。
4. [wait](../crates/runtime/src/invoke/wait.rs) 从读取快照前计时，保留登记后复查、续租和离队。驱动每次只执行一次准入或等待，`gateway` 决定继续等、换号或终止。
5. [exchange](../crates/runtime/src/invoke/relay.rs) 复用 [forward](../crates/gateway/src/invoke/relay.rs) 的首帧前绑定、检查点追加预留与续传。区分发送、绑定和提交。只允许符合原条件的未绑定尝试换号，断开或超时本身不给重试权。
6. `runtime` 持有任务和发送端，`api` 接收调用 ID 与有界通道，交付字节或错误。实时音频另留输入。提交未知沿用相同证据，结算确认后才交付终止帧。接收端关闭后驱动负责收尾。删除旧 `Inference / Dependencies`。

<a id="b5b"></a>

### 第 5B 批　R7 退款派发与恢复

1. [审批后调度](../crates/nextapi/src/http/control/commerce.rs) 与 [45 秒扫描](../crates/nextapi/src/workers.rs) 共用 `runtime::refunds`。仅明确首次提交才即时调度。
2. [ProcessRefund](../crates/commerce/src/refund.rs) 计算金额、决定派发或查询并解释证据。存储复核范围、锁订单并冻结，不侵占在途预留。[claim](../crates/storage/src/pg/refunds.rs) 原子登记首次派发。提交未知只能按原渠道、交易和金额查询，不能重发或凭超时解冻。
3. `recover_refund` 重锁订单和工作记录，调用 `ProcessRefund::resolve`。`ledger` 决定解冻与冲正，`commerce::rebate` 决定返利冲回，原子提交分录、状态与发件箱。将 `RefundWriter::Command` 换为主体和写入材料。

<a id="b6a"></a>

### 第 6A 批　R2 发现、预览与实际选路

1. [catalog_for](../crates/storage/src/pg/catalog.rs) 提供按用户、组、计量维度和时点读取的模型、授权代次、成本与容量。该步骤只向 `providers` 查询平台对别名和操作的支持。
2. 合并 [matching](../crates/storage/src/pg/routing.rs) 与 [ModelRoutes::choices](../crates/runtime/src/routing.rs)。`pool::routes` 按精确、显式端点、长前缀、优先值升序、原顺序择优。指定别名优先。混合组未命中时区分无候选和多平台冲突。
3. `pool::selection` 按路由、利用率、成本、稳定 ID 排序，结果直接关联账号和路由。删掉 [route_index](../crates/gateway/src/invoke/planning.rs) 二次查找和 [av::begin](../crates/nextapi/src/http/av/mod.rs) 的 `candidates.retain`。候选只读，偏好只能重排，硬绑定失效不得回退。
4. [预览](../crates/nextapi/src/http/control/pricing.rs) 直接呈现决定依据，保留原公开标签。发现只取公开模型。调用仅在模型未声明且符合原会话限制时跨组回退一次并重新授权，保留多目标准入前冻结与最大上限。

<a id="b6b"></a>

### 第 6B 批　R3 资源、容量与候选刷新

- **资源**　合并 [治理](../crates/storage/src/pg/governance.rs)、[批调度](../crates/storage/src/pg/control.rs) 与 [管理](../crates/storage/src/pg/management.rs) 的同义判断。`pool::resources` 管组默认值、复制、导入、影子账号、模型同步与调度。预览与提交共用决定，写入复核范围、版本、容量和导入指纹。迁走 R1 余下的 GET。
- **代理与授权**　`proxy / resolve_route` 共用主备资格，保留部署与数据库的组、过期与回退差异。[手动与周期探测](../crates/nextapi/src/http/federation/checks.rs) 共用领取、授权代次与轮换保存。[额度重置](../crates/nextapi/src/http/federation/resets.rs) 先查重放，再取剩余次数、比对票据并领取。仅首次领取可兑换，未知留待复核。
- **快照**　保留[候选事件](../crates/storage/migrations/0053_dispatch.sql)和[父子失效](../crates/storage/migrations/0080_resource_views.sql)。[inference_accounts](../crates/storage/migrations/0104_dispatch_scope.sql) 仅用版本匹配的快照辅助排除，缺失或过期时查实时关系。

[stage](../crates/storage/src/pg/runs.rs) 与 [snapshot](../crates/storage/src/pg/slots.rs) 由 `pool::capacity` 给出执行账号、容量所有者和 RPM 范围。`pg::calls` 锁定并原子扣减。

| 情况 | 保留的事务行为 |
| --- | --- |
| 首次准入 | 组锁、实时轮次去重、用户与账号容量锁、等待后复核。扣适用的用户、成员和账号桶。满载回滚轮次、预留和扣减 |
| 换号 | 复核旧调用代次、输出绑定和报价。保留用户占用，只扣新账号适用的 RPM。旧尝试只释放一次，新账号满载时按原逻辑提交等待状态 |
| 再等待与释放 | 快照单次取时，保留桶顺序、行数保护、持有到确认的槽位与原唤醒行为。任一桶超限回滚整次扣减 |

<a id="b6c"></a>

### 第 6C 批　R5 计量、报价、预留与结算

**计量和报价**

1. [CallOperation](../crates/inference/src/operation.rs) 定义操作，[gateway::meter](../crates/gateway/src/meter.rs) 映射到 [MeterSpec](../crates/ledger/src/spec.rs)，`ledger` 按冻结单位取整。区分实时连接与音频轮次、视频时长、分辨率和令牌。
2. 对齐 [profiles](../crates/nextapi/src/http/control/catalog.rs)、[契约扩展](../crates/nextapi/src/http/mod.rs) 和 [Web 映射](../web/src/features/routing/meter.ts)。沿原契约生成流程共享单位与传输信息，保留可调用、可预览、可发布三种范围和未知值行为。
3. 从 [tariff_at](../crates/storage/migrations/0092_tariffs.sql) 收回版本选取、跨午夜工作日、分段、组与渠道倍率和缺省规则。`ledger::pricing` 算价，数据库换算时区和批量投影。区分缺失、零与非法精度。冻结实际报价、费率版本、会员倍率、计量模式与窗口依据。

**利润门槛**　[profitable](../crates/pool/src/selection.rs) 使用 `成本 × 10000 ≤ 倍率 × (10000 − 最低毛利基点 − 缓冲基点)`。共用比较规则，保留下列取值差异。

| 入口 | 事实来源 |
| --- | --- |
| [runs::revalidate](../crates/storage/src/pg/runs.rs) | 锁内最新条件，换号保留冻结的用户报价 |
| [inference_material](../crates/storage/src/pg/oauth.rs) | 取凭据前复核，优先报价，再用会员倍率或 1 |
| [image_material](../crates/storage/src/pg/media.rs) | 发送前复核任务、账号和绑定，沿用队列报价 |
| [scoped_candidates](../crates/storage/migrations/0091_profiles.sql) | 管理候选按倍率 1 在 SQL 内过滤，保留组范围与共享代理遮蔽，最后按 ID 取 100 条 |

**资金**　从 [reserve.sql](../crates/storage/src/pg/reserve.sql) 追到预留函数，并沿追加、订阅发放和结算路径分别迁移。`calls::runs` 持有准入事务，`billing` 写入资金和窗口变更。预留被拒时，RPM 和槽位一并回滚。

| 原实现 | 移出的决定 | 留在事务中的约束 |
| --- | --- | --- |
| [reserve_funds](../crates/storage/migrations/0057_subscription_status.sql) | `ledger::reserve` 根据未决复核、钱包、订阅和窗口选资金。有效订阅缺必需窗口时拒绝 | 钱包、订阅与窗口锁序，锁后取时，余额下界 |
| [reserve_usage](../crates/storage/migrations/0092_tariffs.sql) | 只计量时不选用户资金，按费率决定授权窗口 | 保留账号、平台硬限额和按 ID 锁定 |
| [hard_windows / adjust_hold](../crates/storage/migrations/0085_platform_windows.sql) | `ledger` 算锚点、边界、追加额度。换号只替换账号与平台窗口 | 冲突后重读，按序锁定新旧窗口，保护代次、上限与明细 |
| [grant_subscription](../crates/storage/src/pg/entitlements.rs) | `commerce` 决定发放、续订与撤销，`ledger` 算限额和窗口。订阅管理与兑换共用同一步骤 | 原计划重放、时区换算与集合插入，保留夏令时和过期续订语义 |
| [finalize_funds](../crates/storage/migrations/0011_funding.sql) | `ledger::settle` 算客户扣款、上游成本与分录，区分复核释放和真实结算 | 按冻结明细释放占用并落账，不能按当前订阅重选来源 |

<a id="b6d"></a>

### 第 6D 批　R7 商品、支付与履约

1. **发布。** [Product::validate](../crates/payments/src/product.rs) 与[控制面](../crates/nextapi/src/http/control/products.rs)共用 `commerce::order` 的档位、赠送、费率和期限规则。保留汇率、手续费与取整顺序，赠送不计本金。渠道保留旧档位与修订摘要格式。
2. **下单。** `PlaceOrder` 按发布版本、额度和已下单事实选报价。[订单事务](../crates/storage/src/pg/orders.rs) 先重放再锁支付方式，提交未知不得再建远端订单。`OrderWriter::Operation` 改用 `WriteMeta`。
3. **结账。** 合并 [seal](../crates/nextapi/src/http/payment.rs) 和 [read_order](../crates/nextapi/src/http/control/commerce.rs) 的结账动作编码与恢复，保留 `checkout/{id}`、浏览器绑定、渠道版本和预支付派发权。`commerce` 决定订单能否继续及是否需要微信授权。
4. **确认。** `api` 留原查询串、签名头和报文字节。`payments` 验签、查询与生成回执。通知、主动查询和模拟支付共用 `ConfirmPayment`。拆出 [payments.rs](../crates/storage/src/pg/payments.rs) 与订单共用的交易快照。
5. **履约。** `commerce` 决定首次发放及[促销](../crates/storage/src/pg/promotions.rs)、[兑换](../crates/storage/src/pg/community.rs)、[返利与转出](../crates/storage/src/pg/affiliates.rs)的资格。`ledger` 生成分录。`restore_fulfillment` 只按已收款和结算事实补缺，不能重复入账或发放权益。

<a id="b6e"></a>

### 第 6E 批　R8 审核、调用终态与恢复

- [gateway::moderation](../crates/gateway/src/moderation.rs) 统一采样、不可用处置、命中与复核。驱动只返回检测事实。普通调用共用 `Invoke`，无需准入的计数保留 `count_plan`。
- `gateway` 统一[公开错误规则](../crates/nextapi/src/http/control/dispatch.rs)的 8 个原因与状态码 `422 / 429 / 502 / 503 / 504`。仅 `429 / 503` 可带 1–3600 秒重试提示，独立于内部换号资格。合并 [ErrorRules](../web/src/features/routing/ErrorRules.tsx) 与 [Channel](../web/src/features/routing/Channel.tsx) 的重复清单，保留数据库约束与内部原因边界。

**拆掉 `finish → jobs → finish`。**

1. 把 [PgRecovery::recover 与 PgReview::resolve](../crates/storage/src/pg/finish.rs) 移到 `pg::recovery`。先锁调用根，再按分支读取图片、持有、检查点和复核事实。
2. `CallState::finish` 根据租约、绑定和证据决定 `Settle / Release / Review / Replay`。`gateway::media` 给出媒体动作。将 [jobs::complete](../crates/storage/src/pg/jobs.rs) 拆成图片写入与结算两步，由外层事务分别调用 `media::jobs` 和 `calls::finish`。重放不得重复写历史、对象或分录。
3. [finish.sql](../crates/storage/src/pg/finish.sql) 保留检查点、输出尝试、代次和容量保护，原子落账、写终态、按需释放槽位并写发件箱。复核所需占用不得提前释放。
4. [恢复监听](../crates/storage/src/pg/recovery.rs) 先订阅再读期限，断线重建。到期后在事务中重读事实，超时不能证明上游未执行。复核预留到期仍按原逻辑释放、通知和转人工。

<a id="b6f"></a>

### 第 6F 批　R9 媒体任务与产物

1. [responses](../crates/nextapi/src/http/inference.rs) 在 HTTP 父级按原顺序解析混合输入并分派。[音视频](../crates/nextapi/src/http/av/mod.rs) 不再转调 `inference/grok`。`gateway` 决定执行方式，平台报文回 `providers`。
2. [图像](../crates/nextapi/src/http/images/mod.rs) 与 `av::begin` 共享授权、审核、目标和绑定步骤，保留不同启动限制。`ImageQueue::Command` 改用主体和写入材料。`pg::media` 在原事务调用 `calls::runs::stage`，写任务并确认提交后才可派发。
3. `gateway::media` 决定交接、取消、迟到结果与终态。`runtime::media` 领取、外呼和轮询。保留 [start_media / handoff / finish_media](../crates/storage/src/pg/production.rs) 的锁序、领取代次与提交回查。已交接或结果未知的任务不得重新提交。
4. 即时产物、[视频读取](../crates/nextapi/src/http/av/video.rs)和[后台产物](../crates/runtime/src/media/video.rs)共用 `media/{id}` 读写及归属条件。保留 `video/{id}` 暂存和图片任务历史格式，区分下载、删除、清理的授权与保留期。
5. [stop_media](../crates/storage/migrations/0096_media.sql) 负责调用离开运行态时停轮询。[cleanup_batch_files](../crates/storage/migrations/0098_batch_files.sql) 负责 Gemini 图像离开发送态时登记清理。Rust 不重复执行触发器已有动作。

<a id="b7"></a>

### 第 7 批　查询、维护和部署

**7A　查询与报表**

- [workspace_view / operations_view](../crates/nextapi/src/http/control/overview.rs) 与 MCP 共用 `application::overview` 的范围和结果。`pg::reports` 保持并行读取与各指标取时。相同 `as_of` 不代表同一快照。
- 合并 `user_page` 的 50 与 [users](../crates/storage/src/pg/overview.rs) 的 51，按页长多取一条生成游标。[management](../crates/storage/src/pg/management.rs) 拆出成员、权益详情与跨域统计。移除 SQL 中的展示文案、字符串 ID 拼装和 [profiles](../crates/storage/src/pg/profiles.rs) 的 `ToSchema`。
- 用量、现金流、导出和重建共用各自的去重、冲正、时区与迟到结果口径。拆分 [growth](../crates/nextapi/src/http/control/growth.rs) 的费率、推荐、属性和候选接口。迁完剩余 MCP 查询和连接入口，移除 `Tools` 容器。

**7B　站点与后台任务**

| 来源 | 切换内容 |
| --- | --- |
| [发布](../crates/nextapi/src/http/control/publication.rs)与[设置](../crates/nextapi/src/http/control/settings.rs) | `application::site` 组合公开内容、价格范围、可修改字段与清空语义。`access` 决定可见性。部署输入与图片清理在加载时完成，`api` 只编码公开结果 |
| [通知](../crates/storage/src/pg/operations.rs)与[信号](../crates/storage/src/pg/signals.rs) | `notifications` 决定阈值、日界、接收范围和续投。数据库聚合、去重、领取和条件提交。区分运营邮件第 5 次失败终止、站内通知延迟清理、邮箱挑战指数退避 |
| [入口计数](../crates/nextapi/src/http/health.rs)与[维护](../crates/nextapi/src/operations.rs) | `api` 记录四类拒绝，`runtime` 读取计数快照并投递差值，失败不盲目重放。按原时限更新日志级别 |
| [workers](../crates/nextapi/src/workers.rs) | 保留候选与信号 30 秒、维护循环 10 秒的节奏，授权探测归 `checks`。保留备份、汇总、归档与清理的领取及取消边界 |

**7C　命令与进程**

将 [CLI](../crates/nextapi/src/cli.rs) 移到 `api::cli`。参数只解析一次，组合根按模式装配，CLI 调用已绑定操作并输出，保留错误顺序与退出码。

| 命令 | 装配与执行 |
| --- | --- |
| `version / export-contract` | 不建立数据库连接。组合根传入包版本、存储提供的末次迁移版本和嵌入标记。导出调用 `api::contract` |
| [releases](../crates/nextapi/src/cli/releases.rs) | `runtime::releases` 调候选程序的 `version / preflight`，保留版本比较、预检结果与嵌入要求 |
| `preflight / init` | 沿用数据库、Redis 和安装状态读取顺序。仅 `init` 执行迁移，保留 32 KiB 输入上限 |
| `profit-preview GROUP / cleanup-ingress [--apply]` | 分别绑定 `cost_report / expired_ingress`，保留预览和执行区别 |
| `serve` | 组合根建监听并监督，`api` 接收请求，`runtime` 运行任务，`PgRecovery` 监听数据库 |

1. [build.rs](../crates/nextapi/build.rs)、[静态资源](../crates/nextapi/src/http/assets.rs)、契约汇聚和[模拟 HTTP 入口](../crates/nextapi/src/adapters.rs) 移到 `api`。二进制转发 `embed-web` 与 `fixtures`，模拟客户端归各自适配器。
2. 按[原路由树](../crates/nextapi/src/http/mod.rs)合并全部前缀、回调和方法，保留中间件顺序与例外。删除过渡挂载、`substate! / FromRef` 全局装配及 `Services / Application / PgStorage` 全量字段。
3. [lifecycle](../crates/nextapi/src/lifecycle.rs) 保留就绪、监听与监督失败的行为。取消后依次停收、HTTP 排空 20 秒、任务等待 15 秒、结束恢复监督、查询待恢复调用 2 秒。未完成意图交持久恢复。

<a id="b8"></a>

### 第 8 批　清理残余实现

最后一个调用方移走即清理。以下只处理仍有残留的项。历史行为需要解释时在现役实现旁写短注释，不留整段注释代码。

| 位置 | 移除 | 保留 |
| --- | --- | --- |
| [ledger](../crates/ledger/src/pricing.rs) | 旧 `PriceRule / Terms / Quote / quote`、`rating::rate / cost::estimate` | `Rate / PriceStep / Usage / CallQuote / MeterSpec` |
| [commerce](../crates/commerce/src) | `offer::offer / receipt::decide / fulfillment::plan` | `Tender / Receipt / VerifiedFact / OrderState::at` 和履约修复 |
| [access](../crates/access/src) 与 `storage::objects` | 旧 `Grant / Scope / AuthorizedObject` 独占模型 | `Actor`、在用授权、委派范围和历史解码 |
| [providers](../crates/providers/src) | 未消费的 `specs / PlatformCatalog / MaterialSource` | 平台能力、探测和凭据轮换 |
| [wire](../crates/wire/src) 与 [inference](../crates/inference/src) | 先清无调用的编解码声明，再删旧 `Input / Target / Prepared / Connector` 及专属类型 | `wire::native::Input`、生产聊天模型与平台值 |
| [pg::work](../crates/storage/src/pg/work.rs) | 仅出现在装配和导出中的 `PgWork`、专属 `claim / complete` 和字段 | 在用的 `work` 表、退款意图、复核与到期恢复 |

确认订单、退款、图片队列的关联类型已迁走后，将 `pg::Command / Operation` 收为私有或删除。移除空模块、废弃重导出、未使用的依赖和失效开关。同步更新契约生成、部署说明、[pressure.py](../tools/m1/pressure.py) 与 [compare.py](../tools/m1/compare.py) 的源码路径，不留空转发文件。

<a id="release"></a>

## 6. 发布与回退

- 普通批次沿用原表、历史编码与[账务基线](14-refactor/accounting.md)。按完整操作回退，已提交的外部效果沿持久记录恢复。
- 函数、视图或触发器迁移单独发布。[preflight](../crates/storage/src/pg/identity.rs) 匹配版本与校验和。跨版本用兼容当前迁移的修复版二进制，必要时追加前向迁移，禁止改写历史。
- 表结构、历史数据以及[已知问题](12-known-issues.md)中的倍率精度、改写发布与调用差异、共享容量唤醒另行处理。
