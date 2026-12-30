# 10 · NextAPI 前端页面与组件设计

**设计提案** · 基线 `adf0880` · 2026-12-30 · [原技术选型](04-technical-design.md#ui-cost) · [分域施工单](05-implementation/frontend/README.md) · [控制面契约](05-implementation/api.md)

**阅读路径**　选型依据见 §1，导航和页面见 §2–3，接口差异与权限见 §4，组件生成与代码评审见 §5，视觉和交互见 §6–7，包体与交付验收见 §8。

## 1. 先用任务选模式

用户要判断模型能否用、一次调用扣了多少。管理员要从异常找到账号和结算依据，在明确范围内变更。付款人要在手机上核对金额、回跳后找回同一订单。用这三条路径评估信息密度、误操作代价、窄屏可用性和现有栈的改造成本。

### 1.1 同类产品

下表依据公开页面、官方交互说明及指定版本源码。登录后的私有界面未实测。

| 参考与观察 | 在 NextAPI 采用 | 边界 |
|---|---|---|
| OpenRouter [模型目录](https://openrouter.ai/models) 与 [并排比较](https://openrouter.ai/compare)把选择依据放在一起 | `/models` 先看平台、模型和计价单位，再按组核对可用能力。小范围比较留在当前页 | 没有基准分、排名或统一上下文字段，不推算。公开价格不代表本人可调用 |
| [Vercel Runtime Logs](https://vercel.com/docs/logs/runtime) 在项目内按路由、部署等维度缩小范围 | 管理用量页保留当前范围、时间、筛选与请求列表，进入调用详情后可原位返回 | 不引入项目层级。流量聚合、近期样本、单次调用各标来源 |
| Linear [筛选](https://linear.app/docs/filters)与[自定义视图](https://linear.app/docs/custom-views)分开组织条件和显示 | 表头上方展示可移除的已用条件，清空一次生效。可分享白名单筛选，密度留本机 | 暂无团队视图存储和任意逻辑组合，首期只给接口支持的条件 |
| [Stripe Dashboard](https://docs.stripe.com/dashboard/basics)交易列表保留状态，[退款](https://docs.stripe.com/refunds)有独立进度 | 管理订单先看金额和状态，再进详情执行动作。付款、权益交付和退款分栏 | 申请回执只证明已受理。没有退款读模型时不显示进度条 |
| Sub2API `v0.2.33` 的 `frontend/src/components/layout/AppSidebar.vue`、`views/admin/AccountsView.vue`、`views/user/UsageView.vue` | 保留用户熟悉的分区、账号筛选与批改工具栏、统计到明细路径 | 账号视图已有 2,730 行。筛选、选中、编辑、授权、监控各自维护，避免一个页面协调所有弹层 |

### 1.2 三套设计语言的取舍

| 判断维度 | [shadcn/ui](https://ui.shadcn.com/docs) · Zinc | Fluent 2 | Material 3 |
|---|---|---|---|
| 目录与密集管理页 | 中性层级便于横向扫数。表格可按域组合，需自己定导航与选中反馈 | [分组导航](https://fluent2.microsoft.design/components/web/react/core/nav/usage)和[抽屉](https://fluent2.microsoft.design/components/web/react/core/drawer/usage)对桌面主从任务规定更完整 | [色彩角色与形状](https://developer.android.com/develop/ui/compose/designsystems/material3)区分区域清楚。较大控件与容器需为密集表格另定密度 |
| 手机付款与详情 | 需补触控尺寸、单列次序和返回行为 | 可复用遮罩抽屉，长流程仍需独立页面 | [自适应列表与详情](https://developer.android.com/develop/ui/compose/layouts/adaptive/canonical-layouts)对宽窄切换最直接。Android 的 dp 阈值不直搬到网页 |
| 接入与维护 | CLI 分发源码，适配现有 Tailwind、Radix、TanStack。团队负责上游差异与可访问性回归 | 可保留[语义令牌](https://fluent2.microsoft.design/design-tokens)分层。整套采用 React v9 需迁移已有控件和主题 | 可单独采用布局规则。MUI 小样不能代表 M3，[Material Web](https://github.com/material-components/material-web)已声明维护模式 |

**决定**　采用 Zinc 双主题、shadcn CLI 生成的 Radix 基础件、Fluent 的分组导航与上下文面板、M3 的宽屏并列和窄屏逐页。保留现有交互库，避免同时维护两套焦点、表单和样式体系。相对 04 §11，主操作由蓝改为近黑，状态和焦点保留颜色。若换 Slate 或 Stone，只替换色值并复核对比度。各方案缺少同功能实测，包体以第 8 节的入口预算裁决。

## 2. 信息架构与外壳

[路由清单](../web/src/app/routes.ts)有 57 个页面路由、2 个重定向和通配兜底，分布于 13 个功能域。五个分区布局目前均只渲染出口，[根布局](../web/src/app/layouts.tsx)提供品牌和偏好开关。保留路径、浏览器历史与按域懒加载，在路由元数据上补导航分组、父项、标题翻译键和可见条件，侧栏、面包屑、页标题共用。详情、回调、二次确认不占菜单项。

| 外壳 | 导航顺序与首要任务 |
|---|---|
| 公开 | 站点首页 · 模型 · 批量生图指南 · 用量自查，右端登录及允许时注册。`/` 仍转 `/login`，品牌指向 `/home`。仅管理模式收起公开入口并尊重服务端发布范围 |
| 用户 | **工作台** 概览、模型、密钥、对话、图像任务、用量。**费用** 钱包、订阅、购买、兑换、返佣。**个人** 资料、安全、应用授权。订单入口按第 3 节限制 |
| 管理 | **运行** 总览、流量、监测、告警、审计。**接入** 账号、代理、分组、渠道、定价。**经营** 用户、订阅、订单、复核、财务、券码。**配置** 站点、计费、网关。只显示有可用子项的分组 |
| 收银 | 订单标识、帮助与安全返回。去除控制台侧栏及密度开关，语言和主题仍可用，保留付款上下文 |
| 安装 | 独立单列，仅提供部署指引和返回登录。当前无安装写接口，不收集部署材料 |

用户与管理共用顶栏，左侧为品牌、当前工作区及切换，右侧为消息、外观、语言、个人菜单。只在可进入两个区时显示切换。`/admin` 现转 `/admin/ops`，受限成员改以首个可读页为目标。分组筛选属于具体页面，不伪造全局租户切换。模型目录共用一个公开地址，从工作台进入时保留返回路径。

**工作区布局**　页面标题在左，说明或数据时间紧随，右侧保留一个主操作。下方依次是范围与筛选、主体、翻页或结果。宽屏列表选中后在右侧展示快速详情，复杂编辑与独立可刷新的详情使用已有地址。返回恢复清洁的筛选、焦点行与滚动位置。行已消失时焦点落到列表标题。未知地址给出可达首页，不盲跳管理区。

## 3. 页面清单与接口落点

按入口列出目标布局。操作名对应 [OpenAPI 生成索引](../web/src/api/generated/endpoints.ts)，同一行可含按需展开的二级功能。**空页**表示路由组件当前直接返回空，**共用**表示已有多个入口落在同一实现，**待契约**表示本次不开放相应能力。其余为设计落点，不代表所有操作都已接线。

### 3.1 安装、公开与身份 · auth / usage / jobs

| 地址 | 从上到下的内容与操作 | 接口和限制 |
|---|---|---|
| `/setup` · 空页 | 部署说明、返回登录 | 安装向导待契约 |
| `/home` | 站名与联系渠道 → 模型、指南、自查 → 已发布文档 | `publicSite`、`publicContent`。按 `admin_only`、`registration_open` 收敛入口 |
| `/login` | 单列登录框 → 验证步骤，条款就近展示，外部方式按可用性出现 | `integrationOptions`、`createSession`、`verifySession`、`startAuthorization`。条款修订变更后重新同意 |
| `/register`、`/recovery` | 分步填写、邮件确认、完成。恢复页省略邀请和优惠 | `requestEmail`、`confirmEmail` 按用途区分。注册可用 `checkInvitation`、`checkPromotion` |
| `/auth/callback`、`/auth/oauth/callback` · 共用 | 核验状态 → 补验证或已登录身份 → 返回允许的站内页 | `currentUser`、`linkedIdentities`。回调参数只作流程线索，不展示原文 |
| `/auth/bind` · 空页 | 显示待绑定主体、用途、确认与取消 | 已登录者可从资料页发起绑定。独立 `bind`、`complete_profile` 的续接动作待契约，未支持时引导重新登录 |
| `/legal/:id`、`/pages/:id` · 空页 | 阅读列、文档标题、返回来源 | `publicContent.documents` 仅有标题、正文、发布位。首页内联阅读，稳定深链待文档 ID，禁止用数组下标代替 |
| `/models` | 搜索与平台筛选 → 价格行 → 展开能力或对比 → 前往对话或创建密钥 | 公开读 `publicContent.prices`。登录后用 `getWorkspace` 选组，按组和操作读 `capabilities`。匿名不请求私有数据 |
| `/key-usage` | 单次输入 → 截至时间、累计额、限额窗口及重置时刻 | 独立调用 `/v1/usage`，不携带控制台会话，不缓存或回填输入 |
| `/batch-image`、`/docs/batch-image` · 共用 | 适用条件、创建和领取步骤、进入任务 | 共用本地化指南，目录仅保留一个入口。真正创建走 `/jobs/new` |

**目录布局**　公开表按平台、模型、计量维度和分母展示，缺价标「未提供」。登录后的能力区单列组、操作、协议、传输、可计费性及限制。证据不足时分开显示，不按同名模型合并。桌面最多并排三项，手机逐指标上下对照，仅同单位同分母可直接比价。选中项只存当前页。

### 3.2 用户工作区 · usage / keys / jobs / auth

| 地址 | 页面骨架与主操作 | 数据 |
|---|---|---|
| `/dashboard` · 共用 | 可用与冻结余额、近七日调用与扣费 → 日趋势和模型分布 → 最近调用。消息、公告、可用性置次栏，首次使用给「创建密钥」 | `getWorkspace`、`getWallet`、`listUsage`。按需读 `inbox`、`announcements`、`availability`，`readAnnouncement` 确认已读 |
| `/usage`、`/calls/:id` | 将共用的概览拆出明细视图。时间、模型、交付、结算、金额 → 调用详情的计量项与时间。失败记录单独切页签 | `listUsage` → `getCall`，`userFailures` → `myFailure`。不给用户管理诊断或私有成本 |
| `/keys`、`/keys/:id` | 名称、组、状态、额度、到期 → 新建或编辑 → 接入指引。撤销单独确认 | `listKeys`、`getWorkspace`、`getKey`、`createKey`、`updateKey`、`revokeKey`。新建交付仅在当次响应存在时临时展示，离开清除，重查只显示元数据 |
| `/chat` | 模型和流式选项 → 本轮输入、输出 → 发送或停止。错误保留已收到的内容 | `capabilities` 和生成的输入约束限定选项，发送走 `/v1/chat/completions`。停止后提示到账单核对，禁止自动重发 |
| `/jobs`、`/jobs/new`、`/jobs/:id` | 批次列表 → 选可用授权与模型、填写任务 → 批次进度及逐项领取。取消、删除分别确认 | `listKeys`、`capabilities` → `createImages` → `listImages`。详情共用列表并以批次过滤，`changeImages`、`downloadImages` 区分批次和单项 |
| `/profile`、`/security` | 资料、组织与通知地址、已绑定身份。安全页分登录方式、验证器、通行密钥、退出全部设备 | `currentUser`、`updateProfile`、`bindEmail`、`linkedIdentities`、`unlinkIdentity`、`authenticator`、`configureAuthenticator`、`changePassword`、`endAllSessions`。单次退出用 `endSession` |
| `/mcp`、`/mcp/authorize` | 已连接应用与撤销 → 独立同意页显示申请方、范围、敏感权限、允许与拒绝 | 浏览器专用 `me/mcp`、`me/mcp/consent`，授权完成后只采用服务端核定的目标 |

### 3.3 费用与收银 · subscriptions / orders / checkout

| 地址 | 页面骨架与主操作 | 数据 |
|---|---|---|
| `/wallet`、`/subscriptions`、`/redeem` | 钱包分可用、已入账、冻结和通知。订阅按组列有效期、时区、用量窗口。兑换后回显结果与历史 | `getWallet`、`listNotices`、`listSubscriptions`、`redeemVoucher`、`myRedemptions`。兑换后按结果刷新钱包或订阅 |
| `/referrals` · 空页 | 返佣摘要、记录与查询、可转金额和确认 | `myReferrals`，`transferRebate` 写入前需先解决第 4 节请求头缺口 |
| `/purchase` | 商品、到账、赠送、费用、有效时间和方式总额，确认所选报价后下单 | `integrationOptions.methods` → `createOrder`，提交商品修订和方式。价格变化后重新选择，不读管理员商品目录 |
| `/orders` · 空页、`/orders/:id` | 列表待契约，先隐藏菜单。已知本人订单从下单和回跳直达，详情保留现有转收银行为 | `getOrder` 仅按 ID 查询。没有用户订单列表，不使用管理列表或本机历史补全 |
| `/orders/:id/refund` · 空页 | 原订单、申请额、原因、提交确认与申请回执 | `getOrder` → `requestRefund`。当前处理器只接受 USD 且精度为 2。可退额和资格由后端裁定 |
| `/checkout/:id` | 单列核对 → 总额、订单、到期时间、付款动作 → 核验结果、权益状态与返回 | `getOrder`，按条件用 `authorizePayment`、`confirmOrder`、`cancelOrder`。取消与付款分区 |
| `/checkout/return`、`/payment/wechat/callback` · 共用 | 恢复原订单，缺标识给安全返回。未知状态保留手动核验 | 仅用订单标识重新 `getOrder`，返回页不再次下单，不把跳转参数或渠道弹窗当付款凭证 |

**收银状态**　`createOrder` 的 201 和 202 均返回订单。订单处于 `pending` 时按 `next_action` 提供二维码、受控跳转、渠道组件、微信授权或桥接。动作缺失或仍在等待则只提供核验。倒计时结束先重读。已付后分别显示 `fulfillment` 的待发放、暂停、已发放、失败或复核，禁止再次付款。取消、过期、迟到、复核均停止原付款动作。申请退款成功只展示申请编号。

### 3.4 管理 · accounts / routing / pricing / billing / ops / settings

下表地址均含 `/admin` 前缀。二级任务由所属页的页签、行操作或详情进入，分别延迟加载和鉴权。写入以第 4 节的契约检查为开放条件。

| 地址 | 布局、操作与约束 | 控制面操作 |
|---|---|---|
| `/admin/accounts` | 账号表 → 选中项工具栏 → 详情分基本、容量、授权、模型。新建按平台与接入方式渐进展开 | `listAccounts`、`getAccount`、`createAccount`、`updateAccount`、`previewAccounts`、`changeAccounts`。授权用 `startAuthorization`、`authorizationStatus`、`checkAccount`、`refreshAccount`、`refreshAccounts`、`disconnectAccount` |
| `/admin/proxies` · 共用 | 从账号页分出代理目录，列名称、传输、回退、到期。编辑和移除在详情内确认 | `proxyDirectory`、`saveProxy`、`removeProxy` |
| `/admin/monitor` · 共用 | 从账号页分出健康工作区，按需显示所选账号的探测样本、新鲜度、暂停、目录差异与模板影响 | `accountMonitor`、`setAccountPolicy`、`applyModelDirectory`、`clearModelLimit`。模板用 `probeTemplates`、`saveProbeTemplate`、`probeImpact`、`applyProbeTemplate` |
| `/admin/groups` | 组列表 → 新建或查看成员、平台与模型 → 成员倍率。只开放已有写动作 | `listGroups`、`createGroup`、`setMemberFactors` |
| `/admin/channels` · 共用 | 从组页分出按组的调度规则、容差、候选与选路预览。展示命中规则及排除原因，无独立渠道 CRUD | `getDispatch`、`setDispatch`、`scopedCandidates`、`previewRoute`、`rebuildCandidates` |
| `/admin/pricing` | 左选组、模型和计量阶梯，右列预览条件、价格来源与结果。分时配置单列。变更后重新预览 | `listGroups`、`previewPrice`、`createPrice`、`getTariff`、`saveTariff`。无价格全量列表，不能承诺历史回滚 |
| `/admin/users` | 用户检索 → 详情分组、限流、外部身份、权限范围和自定义资料。批量变更复核目标 | `searchUsers`、`createMember`、`renameMember`、`deleteMember`、`changeMembers`、`setUserStatus`、`setGroupRpm`、`memberIdentities`、`setPermissions`、`profiles`、`saveProfiles` |
| `/admin/subscriptions` | 按组和用户筛选 → 窗口与有效期 → 授予或调整 | `adminSubscriptions`、`grantSubscription`、`setSubscription` |
| `/admin/orders` · 空页 | 订单、商品、金额、支付、交付、创建时间 → 展开该行。仅符合条件时重试发放。商品发布另设页签 | `listAdminOrders`、`retryFulfillment`、`listProducts`、`publishProduct`。不把本人订单接口当管理详情 |
| `/admin/refunds/:id` · 空页 | 设计为原订单与申请证据并排、理由和审批。读侧待契约，隐藏入口与提交 | `approveRefund` 需订单和申请两个标识，缺少可核对金额、归属和状态的申请查询，禁止手填盲批 |
| `/admin/reviews` | 待复核队列 → 调用证据、计量差异、理由与裁决 | `listReviews`、`diagnoseCall`、`resolveReview`。复核记录与退款申请分开 |
| `/admin/billing` | 余额、窗口差异列表 → 详情与调整。限额、返佣、重建归档分区，修复前展示目标并二次确认 | `reconcile`、`reconcileWindows`、`adjustBalance`、`createLimit`、`rebuildWallet`、`rebuildWindow`、`archiveOperations`、`affiliates`、`setAffiliates`、`recordPayout` |
| `/admin/vouchers` | 券状态与计数、发放和撤销。优惠活动页签展示规则和使用记录 | `listVouchers`、`issueVoucher`、`editVouchers`、`voucherCounts`、`revokeVoucher`、`listPromotions`、`getPromotion`、`createPromotion`、`editPromotion`、`retirePromotion`、`promotionUses` |
| `/admin/ops` | 入口状态、占用和失败 → 繁忙账号与当日收付 → 事件。维护任务单独进入 | `getOperations`、`getIngress`、`operatingMetrics`、`systemEvents`。当日账号最多 100 个，收付按币种分开 |
| `/admin/usage`、`/admin/calls/:id` | 聚合趋势与近期调用分区 → 命中规则、排除项、尝试、交付和结算时间线。复核链接带回原列表 | `traffic`、`trafficMinutes`、`diagnoseCall`。错误可见性与聚合重建分别用 `showFailures`、`rebuildMinutes` |
| `/admin/alerts` | 事件收件箱 → 规则、阈值、静默与处理结果。报表订阅独立页签 | `listAlerts`、`setAlert`、`acknowledgeAlert`、`removeAlertRule`、`reports`、`subscribeReports`、`testReport` |
| `/admin/audit` | 合规提示与版本 → 时间、操作者、动作、对象 → 只读详情 | `getCompliance`、`confirmCompliance`、`listAudit`、`getAudit`。只确认当前展示版本 |
| `/admin/settings/:section` | 现页固定展示站名、模板和存储。目标按区加载、独立保存，脏表单离开前确认 | `getSettings`、`updateSettings` 只处理 `site.title`、`billing.orders_open`、`gateway.admission_open`。每次一个字段，只有标题可清空恢复默认 |

**二级工具归属**　相同入口内按下列职责拆模块，禁止一次挂载所有查询或混合提交。未获相应权限的工具不请求数据。

| 入口 | 任务顺序 | 独立操作 |
|---|---|---|
| 站点设置 | 公告草稿 → 发布 → 修改或撤下 | `publishedAnnouncements`、`publishAnnouncement`、`editAnnouncement`、`withdrawAnnouncement` |
| 站点设置 | 邮件模板 → 预览或试发 → 保存或恢复。域名检查与图像存储各自成表 | `mailTemplate`、`previewTemplate`、`testSubmission`、`saveTemplate`、`restoreTemplate`、`emailDomain`、`listImageStores`、`checkImageStore`、`setImageStore` |
| 网关设置 | 检测策略 → 关键词预览、试验与发布 → 事件复查 | `moderationStatus`、`previewKeywords`、`testDetector`、`publishModeration`、`moderationEvents`、`reviewModeration` |
| 运行总览 | 运维策略、临时日志级别、清理预览与任务状态 | `opsPolicy`、`saveOpsPolicy`、`logLevel`、`setLogLevel`、`previewCleanup`、`cleanupUsage`、`cleanupTasks`、`cancelCleanup` |

## 4. 控制面接入与失败恢复

### 4.1 先核对契约，再决定按钮

[ControlApi](../crates/nextapi/src/http/control.rs) 和 [HTTP 注册](../crates/nextapi/src/http/mod.rs) → `export-contract` → [生成脚本](../web/scripts/generate.mjs) → `schema.ts`、`endpoints.ts`、`profiles.ts`。基线 OpenAPI 3.1.0 含 `/api/v2` 下 141 条路径、179 个操作，其中 74 个 GET，另有 7 组输入约束。在 `web/` 执行 `bun run generate --check` 已通过。生成一致只能证明客户端跟上了导出，仍需对照实际 handler。

| 现场差异 | 发布条件 |
|---|---|
| [增长](../crates/nextapi/src/http/control/growth.rs)、[审核](../crates/nextapi/src/http/control/moderation.rs)、[运维](../crates/nextapi/src/http/control/operations.rs)共 16 个写操作调用 [command](../crates/nextapi/src/http/common.rs) 要求幂等头，导出却未声明 | 暂停相关写入口。补齐声明、重新生成、验证同一意图重试后再启用。 |
| [浏览器专用路由](../crates/nextapi/src/http/mod.rs)有通行密钥、组织、通知地址、MCP 同意及外部身份回调，并非全部进入导出 | 已有流程沿用独立适配器，校验返回结构与错误。能走生成操作的优先走生成操作。二进制下载、推理流、实时指标各有传输边界，不走通用 JSON 解析 |
| `ListQuery`、`Selection`、`Section` 等类型比实现接受的范围大 | 各域明确列出可用筛选、选择及编辑能力。未实现的参数不发送，不能仅按类型自动生成管理表单 |

**待补幂等声明的操作清单**

| 处理器 | 操作 |
|---|---|
| 增长 | `transferRebate`、`setAffiliates`、`recordPayout`、`saveProfiles`、`saveTariff` |
| 审核 | `publishModeration`、`reviewModeration` |
| 运维 | `rebuildMinutes`、`saveOpsPolicy`、`setLogLevel`、`subscribeReports`、`testReport`、`cleanupUsage`、`cancelCleanup`、`saveProbeTemplate`、`applyProbeTemplate` |

### 4.2 身份、权限与缓存

- 私有页先解析会话。匿名只加载公开投影。`challenge`、`verify` 等中间态只展示下一步，`authenticated` 后再请求私有数据。登录过期时合并并发 `refreshSession`，最多一次，失败则清场回登录。登录失败、公开自查和推理鉴权错误各自处理。
- [Me 的生成](../crates/nextapi/src/http/control/identity.rs)区分 `actions`、`delegated_actions` 和资源范围。现有 `handle.actions` 只是提示，普通用户也有 `list`。按[控制台动作表](../crates/access/src/console.rs)和处理器区分管理员专属、受托、本人。例：订单列表看 `read_orders` 与订单实例，调用诊断看 `read_reviews` 与复核组，设置读写分看 `read_settings`、`settings` 与分区，批改看 `batch` 与组。管理员按后端规则放行。无权限不展示，暂时不满足条件才禁用并说明。
- 授予批改不等于可列出全部账号，授权复核不等于可看全站流量。若缺少合规的目标列表，保留可读子任务，不扩大查询范围。直达、刷新、确认时均以后端授权为准。403 移除失权数据，404 不披露对象存在性。
- [边界组件](../web/src/app/boundaries.tsx)仍为空，[useRead](../web/src/api/useRead.ts)实用键仅含操作和参数。按[已有类型](../web/src/api/query-client.ts)将私有缓存统一为主体、权限修订、会话代次、操作与规范参数。退出、切换主体或权限收窄时取消请求和流、清缓存、选择、草稿与交付内容，丢弃旧代次迟到响应。
- 地址只放公开可分享的业务筛选。游标、选择、返回行位置留在当前导航上下文。身份回调只消费必要参数，随即清理。凭据、一次性交付、支付动作、表单原文不进持久化、埋点、错误详情或截图。

### 4.3 写入与反馈

[HTTP 适配层](../web/src/api/http.ts)的 `request` 保留结构化结果，`api` 会把错误缩成错误码。需要字段定位、冲突处理或核验结果时必须保留前者的状态、错误和响应元数据。业务组件不自行拼地址。

| 结果 | UI 决策 |
|---|---|
| 提交与成功 | 一次提交锁定一个意图，按操作声明携带 `Idempotency-Key`。同主体、目标、正文和前置条件完全相同才复用。改动后先核清旧结果。按响应处理 200、201、202、204，只刷新相关列表、详情和摘要 |
| 参数或范围不符 | `field_errors` 按 `row_id`、`field` 定位，显示页首摘要和字段错误，保留有效草稿。未知错误给本地化建议及可复制的 `request_id`。限流按 `retry_after_ms` 提示 |
| 修订不匹配或缺失 | 有前置条件的操作保留原始 ETag，按契约传 `If-Match`。冲突后重读，对照原值、当前值和本人草稿，重新确认。不得把权限修订当资源版本或静默覆盖 |
| 断网、取消或超时 | 区分未发送与结果未知。未知时显示「正在核对结果」，禁止自动重发。已登记命令用 `getOperation` 按原操作号及后端动作查证，如下单对应 `place`、批改对应 `batch`。查到提交后重读资源，查不到不推断失败。无查证路径则提供刷新与人工核对 |

`getOperation` 返回提交记录，不代表已经付款或发放。投递材料丢失时不能从详情重新拼出。长任务按资源状态回读，页面隐藏时暂停非必要刷新，回前台先重读，达到终态即停止。

## 5. 组件生产与维护

保留 Bun、React 19、严格 TypeScript、Vite 7、Tailwind 4、React Router、i18next 和 TanStack Query / Table / Form。**首批基础件用 shadcn CLI 生成**。团队持有源码，Radix 负责复杂交互，现有 `shared/ui` 继续作为业务调用边界。MUI 与 React Hook Form 仅保留在对照构建。

### 5.1 首批生成顺序

1. **初始化**　在现有 `web/` 的隔离副本中固定 [CLI](https://ui.shadcn.com/docs/cli) 版本，Bun 调用 `shadcn init --base radix`，按[现有 Vite 项目](https://ui.shadcn.com/docs/installation/vite)配置 TSX、Zinc、CSS variables、Lucide，关闭 RSC。先统一 TS 与 Vite 的 `@` 指向 `src`，保留当前测量模式别名。[components.json](https://ui.shadcn.com/docs/components-json) 的 UI 目录指向 `@/shared/ui/primitives`，工具指向 `@/shared/lib/utils`，CSS 入口指向 `src/shared/theme/index.css`，Tailwind 4 配置路径留空。
2. **预览和生成**　用 [add 的预览选项](https://ui.shadcn.com/docs/changelog/2026-03-cli-v4)分别看 `--dry-run`、`--view`、`--diff`。首批 `button`、`input`、`label`、`badge`、`separator`、`skeleton`、`table`、`checkbox`、`dialog`、`alert-dialog`、`dropdown-menu`、`sheet`、`switch`。按页再取 `tabs`、`select`、`tooltip`。不用全量安装或覆盖现有文件。先在账号页试接，生成文件不自动进入公共入口。
3. **收敛依赖**　合并 CSS 差异，保留项目的主题、密度、触控和强制色规则。若初始化加入 `shadcn/tailwind.css`，在可回退副本审阅后用 `shadcn eject` 内联所需样式并移除该依赖。此步骤不可自动逆转，后续共享样式也需复核。生产不依赖 shadcn 包。生成件和现有封装统一 Radix 导入来源，核对锁文件与产物，避免重复模块。
4. **升级**　记录 CLI 版本、预设、组件清单、引入依赖和本地差异。上游更新先看差异，按组件合并，复测键盘、明暗、中文和包体。业务文案、权限与请求不写进生成件，不向页面散发样式补丁。

### 5.2 模块边界

| 层 | 负责 | 约束 |
|---|---|---|
| `app` | 五个外壳、会话边界、导航、偏好、路由错误 | 路由通过各域入口懒加载，禁止直接依赖另一个域的页面实现 |
| `api` | 生成类型、请求、查询键、会话、流与下载 | DTO 保持生成来源。协议差异在适配层消化，功能域负责映射到视图 |
| `shared/theme`、`shared/ui/primitives` | 角色令牌、生成基础件和 [Radix 行为](https://www.radix-ui.com/primitives/docs/overview/accessibility) | 不依赖业务域。原生输入和表格语义优先，同一弹层只有一个焦点管理器 |
| `shared/ui` | `Button` 保留意图与忙碌态，`Field` 关联提示与错误，`Dialog` 和 `ActionMenu` 统一返回焦点，`DataTable` 组合表格外观与 TanStack 行模型 | 沿用现有接口逐个换内部件。只有跨域重复的页头、筛选条、状态、数值、空态和确认交互下沉 |
| `features/<域>` | 页面组装、列定义、查询与变更、表单规则、状态文案、权限条件 | 域间通过公开入口或路由协作。账号监测提供按需加载的面板，运维页不再直接导出整个账号列表 |

简单表单保留原生字段和 `CommandForm`，动态数组、条件字段、阶梯定价使用 TanStack Form。集合行以稳定标识关联错误，切换平台后隐藏字段不提交。补丁区分不变、设置和清除，严格按字段允许的操作显示。可分享的筛选由 URL 持有，服务端数据由 Query 持有，未提交编辑由表单持有，避免复制一份全局业务状态。

### 5.3 代码质量与抽象边界

依赖方向为 `app → features → shared`，请求经 `features → api`。会话边界可调用会话适配器。基础件不认识用户、订单或权限。域的公开入口只导出需要共享的类型、查询选项或按需挂载的面板，禁止跨域深层导入、循环依赖和聚合导出所有页面。沿用现有目录，小功能就近放置，出现独立变化点再拆文件。

| 评审项 | 可检查的约束 |
|---|---|
| 页面与组件 | 页面只决定展示顺序、当前选择及面板开合。列、表单、详情各在所属域组合。组件接收最小数据和意图回调，不把整个查询对象、路由器或全局权限表逐层透传 |
| 抽象时机 | 首个场景保留局部实现。第二个场景出现后比较语义、状态转移和无障碍需求。相同才提取，差异交给组合插槽或类型化参数。若共享表格需要判断订单、账号或路由名，分支退回业务域 |
| 类型与规则 | 从生成的请求和响应推导类型，边界外部数据先校验。金额、时间桶、权限判定、可执行动作以纯函数表达。已知联合类型穷尽处理，运行时未知状态保留只读详情、禁写并提示刷新。禁止手抄 DTO、宽泛类型断言或跳过严格检查 |
| 异步与副作用 | 查询键、请求和失效范围由域集中定义。写入只能由明确用户意图或协议要求的续接触发。重复挂载不得重复写入。定时器、订阅、下载资源、焦点恢复各由创建者清理 |
| 可维护性 | 自有组件样式使用语义角色与有限变体。用户文案经翻译键和参数插值，错误码映射与状态文案归域。公共接口变更须列出调用方、替换路径和回归用例，完成迁移后删除旧入口 |

**用两条变更检验拆分。** 账号批改由账号域维护选择与修订、预览有效性、提交和行结果。改变可批改字段只应改该域及对应契约测试，表格只暴露稳定行标识和选择事件。订单核验由订单域提供查询与状态判定，收银域负责渠道交互和回跳。新增付款方式只扩展渠道适配与呈现，订单列表无需引入渠道 SDK。两者可以共用确认弹层和请求结果提示，各自保留业务状态机。

## 6. Zinc 视觉规范

### 6.1 一个色源，两套主题

[现有 tokens.css](../web/src/shared/theme/tokens.css) 管色值，[index.css](../web/src/shared/theme/index.css) 用 [Tailwind 4 的内联主题映射](https://tailwindcss.com/docs/theme)向组件提供 [shadcn 角色](https://ui.shadcn.com/docs/theming)。以下为建议实色，按相同顺序对应，不叠全局透明度或亮度滤镜。

| 角色 | 浅色 | 深色 | 用途 |
|---|---|---|---|
| background / card | `#FFFFFF` / `#FFFFFF` | `#09090B` / `#18181B` | 画布、面板。浮层使用面板色 |
| muted / accent | `#F4F4F5` | `#27272A` | 工具条、次级底、行悬停。选中另加标记 |
| foreground / muted-foreground | `#18181B` / `#52525B` | `#FAFAFA` / `#A1A1AA` | 正文、说明 |
| border / input | `#E4E4E7` / `#71717A` | `#3F3F46` / `#8B8B94` | 1 px 装饰分隔线、可操作控件边界 |
| primary / primary-foreground | `#18181B` / `#FFFFFF` | `#FAFAFA` / `#18181B` | 唯一高强调按钮 |
| primary-hover | `#27272A` | `#E4E4E7` | 悬停保持主按钮文字色 |
| ring / info | `#1D4ED8` | `#93C5FD` | 独立焦点环、信息文字 |
| success / warning | `#166534` / `#92400E` | `#86EFAC` / `#FCD34D` | 成功、待处理 |
| destructive / destructive-foreground | `#B91C1C` / `#FFFFFF` | `#FCA5A5` / `#18181B` | 危险文字、确认按钮底与字 |
| chart-1 / chart-2 | `#1D4ED8` / `#6D28D9` | `#93C5FD` / `#C4B5FD` | 系列同时区分线型与点形 |

现有 `text-primary` 表示正文、`text-secondary` 表示说明，shadcn 的同名角色用于操作和容器。接入时先将旧文本类改映到 `foreground`、`muted-foreground`，再启用生成件。次按钮使用 muted 底和正文色，正文链接下划线。旧 `action`、`on-action` 仅作过渡别名。Portal、表单和图表从根节点读取同一组变量。

按 WCAG 相对亮度计算，上述正文、说明和状态文字在画布、面板、次级底上最低 **5.81∶1**，主按钮含悬停最低 **13.96∶1**，控件边界最低 **4.40∶1**，焦点色最低 **6.10∶1**。装饰边线不能单独指示输入、选中或错误。数值仅覆盖指定实色配对，需对最终渲染另验。

### 6.2 排版、间距与偏好

- 首屏用系统无衬线与本机中文字体。需要统一西文时优先试 [Inter](https://rsms.me/inter/) 的等宽数字，[Geist](https://vercel.com/font) 为备选。只选一种，自托管并另测字重和加载位移。数字右对齐，标识用系统等宽。[Lucide](https://lucide.dev/guide/react) 按名导入，行内 16 px、导航 18 px、工具 20 px，装饰图标从读屏树隐藏。
- 字号与行高依次为页题 24/32、小节 18/26、正文和输入 16/24、表格 14/20、辅助 12/18，实施用 rem。间距 4、8、12、16、24、32 px。控件圆角 8、面板 10、浮层 12 px，明暗一致。面板靠留白与 1 px 边线，阴影只给浮层，避免卡片套卡片。
- 默认跟随系统。外观菜单提供跟随、浅色、深色，手动选择持久化。首绘前解析偏好并同步根节点 `data-theme`、`color-scheme` 和生成件所用暗色选择器。仅跟随模式监听系统变化。保持现有中英、标准与紧凑偏好，存储不可用时仍可在本页切换。

## 7. 页面布局与交互验收

### 7.1 三个关键页面

| 页面 | 首屏排布 | 异常与窄屏行为 |
|---|---|---|
| 用户概览 | 标题、数据截至时间、创建密钥 → 横排可用余额、调用数、已结算和扣费 → 日趋势占 8 列、模型分布 4 列 → 最近调用与全部用量链接 | 手机指标两列，长金额独占一行。余额获取失败不抹去用量。零调用显示接入指引，缺数据保留未知态 |
| 账号管理 | 标题、账号数、新增账号 → 搜索、平台、启用状态 → 名称与平台、分组、接入方式、配置状态、容量、操作。勾选后原位替换为批改栏 | 详情在有空间时占 360–440 px。窄屏保留名称、启用和配置状态，展开看其余信息。健康与监测按需查，避免每行同时发两次请求 |
| 移动收银 | 安全返回与站名 → 应付总额、币种、订单标识、到期 → 选定方式的下一步 → 核验与交付反馈 | 选择方式在购买页完成。二维码含静区，浅底且不反色。软键盘弹出时按钮回文档流，底部留安全区。回跳失败仍能定位原订单 |

### 7.2 表格与批改

复用 [DataTable](../web/src/shared/ui/DataTable.tsx) 的受控状态、原生 table 和 [TanStack 选择模型](https://tanstack.com/table/v8/docs/guide/row-selection)。按[分场景组合](https://ui.shadcn.com/docs/components/radix/data-table)传列和单元格，不建万能配置表。行标识用资源 ID。查看与勾选各有控件，排序只在实际支持的列上显示。

| 数据源 | 生效的查询与交互 |
|---|---|
| [本人用量](../crates/nextapi/src/http/control/usage.rs) | `from` 含、`to` 不含，另支持组、模型、状态。服务端按时间和 ID 倒序。每页 1–100，默认 50。用 `next_cursor` 续读，修改条件、数量或权限后从头读取，禁跳页和伪总数 |
| [管理订单](../crates/nextapi/src/http/control/commerce.rs) | 同样支持时段和游标，状态筛选只送 `paid` 或 `pending`，不送组或模型。行内仍按实际订单状态渲染 |
| 审计、用户、订阅 | 审计用 `before` 和 `limit`，用户检索用 `before`、组和名称，订阅用 `cursor`。每个接口适配自己的续读参数 |
| [账号与组](../crates/nextapi/src/http/control/catalog.rs)、密钥、复核 | 当前读处理器未消费通用列表条件，返回集合本地搜索、排序、分段展示，标注「当前结果」。不发送虚假服务端筛选或排序 |

**批改路径**　显式勾选 1–100 个账号并保存各自 ID 与修订 → 只选择启停、容量或两者 → `previewAccounts` 核对影响数和到期时间 → 确认后将同一改动、预览快照和修订交给 `changeAccounts` → 按返回行展示结果并刷新。已选项跨本地页保留，表头全选仅作用当前页。切换筛选前提示清除选择。过期、改动或冲突须重新预览。现有处理器拒绝快照全选输入，[旧施工单](05-implementation/frontend/tables.md)的「全部匹配减排除」暂不开放。

**列表反馈**　首次加载占位，后台刷新保留可见行并标记时间，数据过期禁写。无记录给首个合法动作，无匹配给清除筛选，依赖失败就地重试，失权立即清除。重读失败不能把旧数据呈现为最新。

### 7.3 图表与数值口径

- **概览**　[Workspace](../crates/nextapi/src/http/control/overview.rs) 为 UTC 当日及前六天。只取日、模型均空的汇总行做指标，日桶按时间正序画柱，模型桶按调用数画横条。三类桶不能相加。币种标签与 `as_of` 常显，跳转明细沿用同一 UTC 区间。
- **运行**　`traffic.hours` 的请求量与失败量用柱，延迟分位用独立毫秒折线。细查走[分钟聚合](../crates/storage/src/pg/telemetry.rs)，明确主动探测或被动流量、维度和粒度。区间最多 31 天，最多 1,000 行，触顶提示缩小范围。没有分位数据时不把最大耗时当 P95。筛选若只影响图表，列表标题要明确仍是近期样本。
- **展示**　优先沿用 [Summary](../web/src/features/usage/Summary.tsx) 的文本和 CSS 条形，折线可用轻量 SVG。图旁给结论、单位、同源表格，悬浮提示也支持焦点和触摸。缺桶断线，零值落零点。确需刷选、缩放时再按路由评估 [Recharts](https://ui.shadcn.com/docs/components/radix/chart)。
- **精度**　`Money.amount`、用量及钱包十进制文本保持精确，`Tender.minor_units` 按 `scale` 定位小数点。不要先转浮点再求和。图形比例可近似，标签与明细保留原值和单位。不同币种不合计。扣费未知、冻结、释放和已结算分开，重试次数不计作独立账单。

### 7.4 响应式与无障碍

| 可用宽度，CSS px | 导航、栅格与详情 |
|---|---|
| ≥1280 | 顶栏 56，侧栏 232，内容区最多 1440，内边距 24，12 列。并列后主列表不足 720 时切换为覆盖式详情 |
| 768–1279 | 8 列，内边距 20，折叠侧栏或菜单面板。筛选可换行，详情用单个抽屉，长编辑进入整页 |
| 320–767 | 4 列，边距 16，单列阅读。导航与筛选分别用 Sheet，复杂详情整页返回。对比表保留带名称的局部横向滚动区，页面整体不横滚 |

- 以 [WCAG 2.2 AA](https://www.w3.org/TR/WCAG22/) 为目标。普通文字 4.5∶1，大字与关键非文本 3∶1。标准行高 40、紧凑 32 px，内容可增高。鼠标目标至少 24×24，触控目标至少 44×44，粗指针优先于紧凑设置。字放大 200% 和 1280 宽下 400% 缩放都能操作。
- 跳至主体、语义导航、当前页标记、单一主标题。切页定位标题，弹层圈定焦点，Escape 关闭后归还触发点。破坏性确认默认聚焦取消。焦点轮廓 2 px、外距 2 px，固定栏不得遮挡。跟随强制色和减少动态效果设置。
- [原生表格](https://www.w3.org/WAI/ARIA/apg/patterns/table/)提供标题、列头、排序方向和具名行选择。异步状态温和播报，失败摘要可聚焦，流式输出按段或完成播报。登录允许粘贴和密码管理器，验证步骤支持键盘，中文输入法合成中不触发提交。中英长文案、单手触控、读屏分别人工验收。

## 8. 包体与落地顺序

### 8.1 入口预算

按[现行验收口径](05-implementation/frontend/quality.md)和[测量脚本](../web/scripts/measure.mjs)，复核本地已有 `target/m0/web/production.json` 与 `web/dist`。冷缓存实际加载的 JS 逐文件 gzip 9 去重求和，包含首屏预取块。下表为改版前的记录，单位 KiB，桌面为中文浅色 1280×800，手机为英文深色 320×740。

| 首屏 | 桌面 JS | 手机 JS | JS 上限 | 冷启动不得引入 |
|---|---:|---:|---:|---|
| 登录 | 149.81 | 147.13 | 150 | 管理布局、表格、管理表单、收银模块 |
| 收银 | 147.67 | 147.40 | 150 | 管理模块、未选择的渠道组件与 SDK |
| 账号 | 147.63 | 146.09 | 350 | 收银、设置、图表、未打开的编辑表单 |

六组首屏 CSS 各 4.84 KiB，字体为 0。**桌面登录只余 191 字节**。先检查根布局、共享依赖和翻译块，后迁移首屏。把偏好面板、外部登录增强、账号编辑和渠道组件放到实际交互边界加载。主按钮、必要输入和可读错误随当前路由到达。生成基础件允许按入口选用，简单控件保留原生语义。

后续执行 `bun run measure` 分别留存生产、组件对照和表单对照。对照模式仅替换部分实现。比较时固定同一提交、数据、浏览器与操作路径。另报 CSS、字体、第三方请求、打开弹层后的增量、解析执行、可交互时间和内嵌产物总增量。首屏超限先找新增依赖路径，不能通过延后必要动作、改统计口径或提高上限过关。

### 8.2 按可验证任务交付

| 顺序 | 最小交付 | 验收重点 |
|---|---|---|
| 1 · 立边界 | 核对命令声明、会话隔离、路由守卫、令牌映射和基础件 | 生成检查、严格类型检查、依赖方向、切换主体无残留、直达无权页无私有请求 |
| 2 · 验证三类入口 | 同一版打通登录、账号筛选与批改预览、移动收银核验 | 六组包体达标。键盘完成登录，过期预览不能写，回跳刷新不重复下单。未通过前不批量迁移 |
| 3 · 打通用户链路 | 模型 → 密钥 → 调用或图像任务 → 用量与钱包，购买 → 付款 → 权益 | 匿名价格与组能力分开，断流不重发，金额和时间桶与明细一致，普通用户不可见私有成本 |
| 4 · 展开管理能力 | 监测 → 调用诊断 → 复核 → 审计，逐步接入配置与经营页 | 受托范围、并发冲突、未知结果、筛选恢复可复现。缺读侧或声明的入口继续隐藏 |

**合入检查**　按锁文件冻结安装。先运行 `bun run generate --check`、`bun run typecheck` 和 `bun run build`。域规则覆盖金额、时区、权限、状态转移及未知枚举。组件测试覆盖焦点返回、行错误与保持选择。浏览器分别跑 `bun run test:ui` 和 [集成用例](../web/tests/integrations.spec.ts)，另验内嵌产物深链、刷新和切版恢复。现有测量的 axe 子集没有覆盖全部 WCAG 2.2 AA，仍需交叉验证中英文、明暗、密度、触控、读屏、强制色与错误态。仅用合成数据，敏感步骤关闭录制。
