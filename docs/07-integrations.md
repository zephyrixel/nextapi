# 07 · 集成配置与本地核验

[功能范围](03-feature-matrix.md) · [客户端适配](08-client-adaptation.md#ports) · [扩展平台与搜索](08-client-adaptation.md#p2-a-config) · [回环实验](../tools/m1/integrations.py) · [HTTP 路由](../crates/nextapi/src/http/mod.rs)

## 启动边界

默认构建只接受 `NEXTAPI_MODE=integration`。设置 `NEXTAPI_INTEGRATIONS` 为受限 JSON 配置文件路径。数据库、Redis 和监听地址沿用 `NEXTAPI_DATABASE`、`NEXTAPI_REDIS`、`NEXTAPI_LISTEN`。监听仍限回环。先运行 `nextapi preflight` 只读检查配置、数据库和 Redis，确认空库或安装状态。再运行 `nextapi init` 应用截至 0076 的迁移，已有安装保留原用户，再运行 `nextapi serve`。首次安装按原 CLI 约定从标准输入接收账号。不要为已运行的仿真库接入真实资金。

文件仅挂载给服务进程。未知字段会拒绝启动。不要记录配置、授权回调查询串、收银跳转地址、订单组件引用、EasyPay 查单请求或原始报文。密钥由部署环境提供，不写入仓库。变更配置需重启。测试用例的 `Providers.config` 按需生成完整的临时结构。

| 顶层字段 | 内容 |
|---|---|
| `origin` | 规范化站点源，无路径或结尾斜线。HTTP 仅允许回环 IP，且所有服务端请求端点须为回环。公开站点用 HTTPS，运营方控制 DNS、网络出口及可信上游，禁止不受信任者写入配置 |
| `trusted_proxy` | 可选，受信任的直连代理 IP。配置后该代理须覆盖并提供唯一的 `X-Real-IP`，不能透传用户自带的值。默认只认 TCP 对端，反代后所有用户会共享该来源的限额 |
| `sealing_key` | 标准 Base64 编码的随机 32 字节密钥，用于加密待换码材料、账号授权、收银步骤、待投递邮件和排队图片请求。多副本必须一致。未提供在线重封装，直接替换将无法读取旧密文 |
| `oauth` | 名称到提供方的对象。名称由 1–40 个英文字母、数字、下划线或连字符组成。公开发现仅投影名称、平台、注册开关 |
| `compliance_notice` | 可选，当前管理员须知的非空纯文本，最多 16384 字节。所有副本须部署相同内容 |
| `payments` | 渠道数组。每种方式的版本号唯一。同一方式可发布多个商品，同款同报价可有多个收款版本。缺省禁用。模拟通知和模拟捕获在集成模式下关闭 |
| `exempt_admin_control` | 默认关闭。开启时仅豁免已验证管理员的个人控制面及重操作计数。来源、登录、调用凭证与结算限制仍生效 |
| `email` | 可选，配置见下文。未配置时不提供邮件注册与恢复 |

升级前停止旧副本，备份数据库与受限配置。0045 将数据库授权函数改为强制接收来源 IP，旧二进制不能继续调用。0051 以前的二进制也不能识别新增的支付步骤和后台任务。回退须使用兼容的数据库和进程版本，并核对切换期间的支付、退款和调用状态。

顶层可选 `publication` 配置首页和登录策略。`documents` 只展示已发布条目，`public_groups` 仅列出允许匿名公开价格的组号。后台模式 `admin_only` 关闭注册和公开文档、价格。配置 `login_terms` 后，客户端从 `/api/v2/public/content` 获取正文与版本，使用当前版本确认登录。`external_group` 和 `first_binding_group` 分别用于外部注册和首次绑定，须指向已有组。

## 授权

委托授权的提供方配置 `platform`、`authorize_url`、`token_url`、`resource_url`、`client_id` 和 `scope`。有需要时注入 `client_secret`。授权 URL 不带查询串，实际回调需注册为站点源加 `/api/v2/oauth/{provider}/callback`。启用 `callback_alias` 则改用 `/api/v2/auth/callback/{provider}`，每个委托提供方只接受所配置的路径。外部登录 start 查询参数 `return_to` 仅可选 `/auth/callback`、`/profile`、`/dashboard` 或 `/purchase`，账户授权固定回管理页。凭据来源由注册应用及其许可决定，禁止复用第三方 CLI 身份。令牌响应走 JSON，账号授权要求正整数有效秒数。资源端点配置为允许 GET、Bearer 鉴权、返回 JSON 的低成本接口，单次响应上限 512 KiB。

- 基础上游 `openai`、`claude`、`gemini` 对应同名分组与账号平台。委托授权建号时 `access_mode` 为 `oauth`。Claude 可配 `anthropic_beta`。Gemini 请求离线访问。先由管理员建组、建账号，在账号页发起授权，或在 start 请求选择 account 并带字符串 account_id。
- 用户身份选 `github`、`google`、`linuxdo`、`userinfo` 或 `oidc`。GitHub 和 LinuxDo 取正整数 id，其他取稳定 sub。只接受来自已配置用户信息端点的主体。显式选择 `bind` 需本地会话。默认关闭新建，开启 `allow_registration` 后可选择 `register`，新用户没有管理权限和组。登录选 `login`。外部注册与邮箱注册独立配置。要求所有新用户经过邮箱邀请、协议或站点挑战时，须关闭外部注册。
- `oidc` 要求 `issuer` 和含 `openid` 的 `scope`。发现文档中的签发方、授权、换码和用户信息端点须与配置一致。每次回调取当前 JWKS，用唯一匹配的 RSA 签名公钥校验 RS256，核对签发方、受众、授权方、有效期、nonce 和 UserInfo 主体。普通 `userinfo` 不做这项验签。
- GET `/api/v2/public/integrations` 获取非敏感选项。POST `/api/v2/oauth/{provider}/start` 需要同源 Origin。一次流程有效 10 分钟，同一浏览器同一提供方同时只保留最新发起的绑定。浏览器使用返回的授权地址导航。回调只接受对应浏览器，消费后重试需重新发起。主会话 Cookie 保持 SameSite=Strict，流程 Cookie 使用 SameSite=Lax 且仅发送给对应回调路径。跨站顶层 GET 可省略主会话 Cookie。账号授权和身份绑定须通过服务端原会话校验，显式携带其他会话、空值、重名 Cookie 或已退出均拒绝。写入前重验用户、会话版本和有效期。GET `/api/v2/me/identities` 仅返回本人已绑定且当前配置可用的登录提供方名称。更改应用或资源端点会改变授权命名空间，需先安排重新绑定。
- 管理员 POST `/api/v2/admin/accounts/{id}/health` 或 `/refresh` 核验、强制刷新。DELETE 同一账号下的 `/authorization` 断开本地授权，远端撤销需依提供方另行处理。后台每 30 秒扫描，检查两分钟内到期的材料，成功后按到期时间与配置周期安排重查，默认周期为十分钟。已撤销的授权停止后台轮询。健康表示资源探测结果。模型调用还需要独立的模型映射、有效定价和预算。

## 邮箱与会话

`email` 使用 Resend 兼容的事务邮件 HTTP API。配置 `endpoint`、`api_key` 和 `sender`，正式环境要求 HTTPS 和已验证发件人。API 应支持按请求幂等键去重，并只在接受投递后返回 2xx。配置和密钥不得出现在前端或访问日志。

- `registration_open`、`confirm_login` 缺省关闭。后者对已有验证邮箱的本地密码登录增加邮件确认。已启用动态口令的用户先走 TOTP 挑战，在 `/api/v2/sessions/verify` 完成后才发会话。动态口令配置入口为 `/api/v2/me/authenticator`，启停使原会话失效。
- 通过 `/api/v2/me/email` 请求和确认新邮箱。请求要求验证当前密码，已启用动态口令时另需再验证。确认后注销旧会话，原登录名为旧邮箱时跟随更新。
- `allowed_domains`、`blocked_domains`、`plus_domains` 均为小写域名数组。默认允许所有域，拒绝列表优先。只在明确支持加号别名的域中去掉加号后缀。收件地址折叠为 ASCII 小写并投递到规范地址。修改规范化规则前须核对存量账号。
- 可选正数 `domain_limit` 约束同域注册总人数，含停用账户。可选 `default_group_id` 指向已有分组，仅在邮箱注册事务中发放一次。恢复密码不受新注册域名名单限制。
- `require_invitation` 默认关闭。管理员在 `/admin/vouchers` 签发注册专用兑换码，不指定受益人。匿名 POST 到 `/api/v2/email/invitations/check` 只返回有效邀请的 USD 金额。申请邮件时校验邀请，确认注册时在同一事务创建用户、核销、记账、记录同意版本及分组。预检不占用名额，期间失效的邀请无法入账。普通余额兑换与注册邀请不能混用。
- 注册优惠独立于邀请。`/api/v2/admin/promotions` 管理有效期、域名、赠额与次数，`/api/v2/email/promotions/check` 只做预检。确认注册时在同一事务复核、记账并保存使用版本，退役保留历史。交付值仅首次创建返回。
- `registration_terms` 可配置 1 至 32768 字节的非空白纯文本。`/api/v2/public/integrations` 提供正文及其 UTF-8 SHA-256 摘要 `terms_revision`。用户勾选同意后，确认注册须提交该版本。页面刷新到新版本时取消旧勾选，版本不符需重新阅读确认。所有副本保持内容一致，运营方留存每版正文，数据库只存用户、版本和同意时间。
- 一个站点最多选择一种注册挑战。腾讯或阿里在 `email.captcha` 选择 `provider`，与 `turnstile` 互斥，使用公网 HTTPS 站点。浏览器仅获得挂件所需的公开字段，邮件注册仍经同一接口提交一次性 `challenge`。拒绝后须重新完成挑战。后台与浏览器都需允许所选服务商的网络访问。
  - `tencent` 使用 `app_id`、`app_secret_key`、`secret_id` 和 `secret_key`。使用腾讯 Web 验证码，在反向代理后按本站受信代理配置提供真实客户端地址。后端仅接受核查业务码 1。
  - `aliyun` 使用 `region`（`cn` 或 `sgp`）、`prefix`、`scene_id`、`access_key_id` 和 `access_key_secret`。前后端地域、验证场景与控制台保持一致。服务端调用 VerifyIntelligentCaptcha，要求 API 和挑战均成功。
- `turnstile` 可选，含 `site_key` 和 `secret`。仅公开站点标识。正式站点固定使用 Cloudflare Siteverify，需允许浏览器加载其验证组件。回环站点须另设仅回环的 `verify_url`。POST 到 `/api/v2/email/requests` 时提交一次性 `challenge`，服务端须收到成功结果、匹配站点主机及 `register` 动作才会排队，成功响应为空的 202。失败后重新完成挑战。恢复密码不要求邀请、协议或注册挑战。
- 通过 `/register`、`/recovery` 输入邮件码，十分钟有效，同邮箱同用途一分钟内不重发。队列在数据库中仅存校验摘要和加密待发正文，发送确认后移除密文。每两秒最多领取八条，失败退避，最多五次。旧领取者不能清除新任务。未经验证不会建号。改密、重置与退出全部设备会使旧会话、旧密码校验结果和待确认登录失效。
- `/profile` 可改显示名和解绑。只剩一个可用外部登录且没有本地密码时拒绝解绑。停用普通用户会撤销全部会话、停用现有调用凭证，恢复用户不自动恢复这些凭证。管理员不能通过此入口停用管理员。

## 管理员确认与审计

管理员从登录后的工作台进入 `/admin/audit`。GET `/api/v2/admin/compliance` 返回须知、内容版本及本人的确认时间。未配置时返回 404，页面仍可查看审计。POST 到同一路径时只提交所读版本。版本已变更返回 412，页面要求重新阅读。重复确认返回 204，每位管理员每个版本只新增一条审计记录。此操作只记录确认，不阻断其他入口。

GET `/api/v2/admin/audit` 按事件编号倒序分页，支持 `before` 和 1–100 的 `limit`。详情在同路径追加事件编号。列表和详情仅含编号、操作者、动作、对象、时间。

管理员可在 `/admin/audit` 设置审计保留天数。新装和升级默认永久保留。GET `/api/v2/admin/audit/retention` 返回 `revision` 和 `retention_days`。PUT 到同一路径须携带幂等键和这两个字段，使用读取到的版本，过期版本返回 412。保留期为 30–3650 个整天，页面留空或显式传 `null` 可停止清理。变更记录为 `audit_retention`。

策略对已有记录生效。维护进程每 10 秒检查一次，按数据库时间从最旧记录开始，每批最多删除 1000 条已超过保留期的事件。每个非空批次在同一事务写入 `audit_expired`，操作者为空，对象为删除数量。无即时清空入口。延长或关闭保留期无法恢复已删除的事件。合规确认、业务账本及运维数据各自留存。

运维页 `/admin/ops` 读取 `/api/v2/admin/ingress`，统计本进程启动以来的入口拒绝数和当前依赖就绪状态。重启会重置计数。

## 推理接入

直连授权、九个扩展平台、混合分组、Gemini 会话与缓存、搜索和 Grok 媒体按 [P2-A 配置说明](08-client-adaptation.md#p2-a-config)接入。下文介绍基础平台的常规配置。

在对应上游的 OAuth 配置内增加 `models` 对象。键为组内公开模型名，每项有两个必填字段。名称只允许 1 到 128 个 ASCII 字母、数字及 `._:-`，同平台同公开名只能属于一个提供方。未配置映射的应用只能做授权和探测。进程不接受 `NEXTAPI_MODEL` 覆盖真实端点。

- `upstream` 填供应商实际接受并在响应中返回的模型名。建议使用明确的快照名。返回不同模型时按结果不明处理。下游只看公开名。
- `context_tokens` 填该模型单次输入和输出合计的硬上限，取正整数。生成前按这个总量预留，可信终帧按实收计量结算。上限由运营方根据供应商契约核实。配置过高会占用更多余额，配置过低可导致超界后转人工复核。客户端输出限制不能代替总量。
- 可选 `operations` 显式缩小模型能力。OpenAI 与 Gemini 兼容入口支持 `chat`、`responses`，Claude 支持 `messages`。空列表或不支持的操作会拒绝启动。OpenAI 的 `embeddings`、`images` 和 Gemini 的 `generateContent` 须显式列出。显式列表替换平台默认值。

在控制面给组分配同平台账号、模型、成员和有效的 `total_tokens` 价格。为成员签发该组调用授权。探测成功后通过 `GET /v1/models` 和 `GET /v1/models/{model}` 核对可见集。两者不建调用单，条件查询先重验权限和实时可用性。可用性不保证当时的余额或并发槽位。账号停用、续期、授权过期或重查逾期时退出候选，要等新探测成功才恢复。

| 平台 | 客户端入口 | 供应商请求 |
|---|---|---|
| openai | Chat Completions、原生 Responses 文本与工具子集、Responses WS、输入计数及原生压缩 | POST `/v1/chat/completions`、`/v1/responses`、`/v1/responses/input_tokens`、`/v1/responses/compact` |
| gemini | Chat、Responses 经兼容接口转换，不支持 Responses 输入计数 | POST `/v1beta/openai/chat/completions`，另可单独启用原生文本 REST，不含 Live |
| claude | Messages 文本和工具，输入计数 | POST `/v1/messages` 和 `/v1/messages/count_tokens` |

模型请求以 `resource_url` 的源为准，替换为表内固定路径。按提供方使用已登记应用的 OAuth 授权或已验证的直连材料。授权方能返回用户资料或模型列表，不能证明授予了生成权限。部署前逐项确认应用资格、作用域、模型名和实际配额。默认拒绝客户端 Beta 请求。显式配置[适配策略](08-client-adaptation.md#ports)后只允许已批准子集，旧 Claude Beta 配置保持独立。Claude 计数复用消息、系统、工具与缓存字段，依赖同一组的授权和价格，不创建生成预扣。Chat 的两个输出上限字段只允许选一个。流式 Chat 强制请求计量，完整终帧和 EOF 缺一不可。缓存读取按输入子集计量，非零 Claude 缓存写入尚无独立费率，进入复核。

公开部署使用 HTTPS，服务直连时校验 IP 和实际 DNS 结果。私网、回环、链路本地和非公网地址受限。不跟随重定向，不使用环境代理，不自动重发 HTTP 请求。回环 HTTP 站点只接受回环 IP 作为端点。入口正文最多 256 KiB。推理 POST 允许单一 gzip 编码，压缩前后均限 256 KiB，读取上限 10 秒，同时最多 32 个解压任务。控制面和支付回调仍要求未压缩原文。推理响应累计最多 1 MiB，SSE 事件最多 64 KiB。每来源按分钟限流，登录、邮件与授权流程合计 60 次，公开读取 600 次，控制面 2400 次，输入计数 120 次，其余推理和 WS 握手 6000 次。连续窗口内达到 30 次未认证响应会暂时拒绝该来源，网关的授权、容量和费用约束另算。

### 会话历史与计数

- 同协议、非流式、无工具的 Responses 或 Messages 请求可显式设置 `retain_history`。仅保留经校验的加密历史，时限一小时，密文上限 1 MiB。续接分别使用 `previous_response_id` 或 `previous_message_id`，服务校验原调用归属、模型和可用账号。
- `POST /v1/responses/compact` 接收模型名与已留存的上一响应编号，压缩按调用结算，结果可继续使用。输入计数不产生生成扣费。Messages 计数默认请求上游，请求头 `X-NextAPI-Count` 取 `local` 时返回带估算标识的本地结果。
- Messages 可传递带时长的请求和工具缓存标志，缓存读写分别记录在输入用量内。带签名思考内容通过已留存的历史续接。

### 原生文本与来源控制

`POST /v1/embeddings` 支持单个字符串或最多 64 项的文本数组，编码为 float，可指定 1–4096 维。回包按索引排序并检查位置唯一、维度一致、模型和计量。按实际输入词元结算。

Gemini 原生目录使用 `GET /v1beta/models` 及同路径下的模型名。生成通过 `POST /v1beta/models/{model}:generateContent`，流式使用 `:streamGenerateContent?alt=sse`，计数使用 `:countTokens`。调用身份放在请求头。支持文本 parts、可选的纯文本 `systemInstruction` 和 `generationConfig.maxOutputTokens`，计数只接收 contents。流式生成要求完整计量终帧和 EOF，缺失转复核。模型版本须与登记的 upstream 一致。未返回用量的向量、非文本内容和未知终止语义不能作为成功结算凭据。

`/keys` 的 `address_policy` 是最多 64 项的 IPv4 或 IPv6 主机或规范 CIDR 白名单，空数组允许所有来源。带主机位的网段会被拒绝。直连使用 TCP 对端，反代只认唯一可信对端覆盖的地址。每次请求和 WS 每轮都通过 PostgreSQL 实时过滤，修改策略会递增授权版本。Redis 只存限速计数及等待信号。按分钟另限每用户控制面 1200 次、重操作 60 次、密码尝试 20 次。每调用身份生成 3000 次、目录与用量合计 300 次、输入计数 60 次、WS 握手 60 次。

### 分组分派与跨组回退

管理员在 `/admin/channels` 选组，通过 `/api/v2/admin/groups/{id}/dispatch` 读取和按修订整体保存策略。变更随组修订生效。复制分组会保留分派限制，成员、调用授权、价格和账号需另行配置。

- `oauth_only` 排除直连账号，共享账号视图按实际授权来源判定。`privacy_providers` 填已完成隐私审查的上游配置名，不能重复，最多 128 个。该字段须显式提供。关闭限制传 `null`，启用后留空表示全部拒绝。两项同时启用时必须同时满足。
- `antigravity_only` 只允许 Antigravity 专用入口和该平台的候选。开启前应确认组内已配置对应平台或适配器。普通入口的目录、用量和调用均不可用。
- 默认按当前授权固定分组。HTTP Chat、Messages 和 Responses 的无历史文本请求可显式附带一份备用授权。只有原组未声明所请求的模型或别名时才尝试一次，原组的显式模型与已配置的 `default` 映射均优先。备用授权须属于同一用户的另一组，重新检查来源、授权、入口、限额和价格，按实际使用的组记账。协议无效、历史引用、粘性约束、缺价、无候选和上游错误均不会触发换组。调用行为见 [boundaries](../tools/m1/boundaries.py)。
- `rules` 配置可公开的失败原因映射。仅允许 422、429、502、503、504，429 和 503 可设置 1–3600 秒重试提示。移除条目后恢复默认映射。原始诊断不向调用者返回。

### 调用凭证自查

GET `/v1/usage` 使用和推理相同的调用凭证，不接受查询参数。返回 UTC 当日按调用创建时间统计的已结算笔数和金额、统计起点、快照时间、当前个人倍率和当前凭证的限额。金额为 USD 十进制字符串。单独的总额度标记为 `charge`，其他周期为 `5h`、`day`、`week`，起止点按各规则锚点计算。每项分列上限、已用、冻结、剩余与结束时间。尚未产生调用的周期按零使用量计算，读取不产生调用、额度行或扣款。空列表表示没有凭证自身限额。共享钱包、订阅和平台约束仍会影响实际准入。

### 停机交接

收到终止信号后停止接流，拒绝新工作，空闲 WebSocket 发送 1001。已转发的调用最多继续等待 15 秒，结果不明的进入复核。HTTP 排空上限为 20 秒，之后后台任务最多再等待 15 秒，最后最多用 2 秒核对未完成数。部署的终止宽限时间应覆盖这些阶段。复核前不要重发结果未知的请求。

## 付款与核对

商品列表取自 `GET /api/v2/public/integrations` 的 methods。下单使用返回的 product_id、product_revision 和 method，不能用本地推算的版本。停用 billing 后不再发布商品，新建订单在事务内再次检查。请求重放只恢复原订单，不重发渠道创建请求。

渠道对象含 `merchant`、正整数 `revision`、不带路径的 `api_base`、`currency`、整数 `price_minor`、布尔 `accepts_new` 及 `channel` 对象。两位小数。未指定 product 时保留 USD 100 余额商品，报价版本沿用渠道 revision。CNY 成交与 USD 钱包分别记账。退款申请以 USD 分计，按原价比例必须能精确折算为渠道最小单位。轮换时将旧版本的 `accepts_new` 设为 false，保留其商户、报价和验签材料，新增不同版本供新单使用。旧单查单和退款继续按原实例执行。

| channel.kind | 方式与回调路径段 | 额外注入字段 |
|---|---|---|
| stripe | stripe，托管 Checkout | secret、webhook_secret。live 默认 false。connected_account 默认 false，启用时 merchant 必须是已配置的关联账户，独立商户由专属签名材料和元数据绑定 |
| alipay | alipay，CNY 扫码，mobile 可选移动端 | app_id、private_key、platform_key，merchant 为收款方标识 |
| wxpay | wxpay_native，CNY Native | app_id、serial、platform_serial、private_key、platform_key、api_key。使用平台公钥和对应标识，API v3 解密材料为 32 字节。另配 jsapi 时为 wxpay_jsapi，使用独立的订单授权回调 |
| easypay | easypay，CNY 经典兼容接口 | secret、payment_type，merchant 为 pid。按部署核对 submit.php 与 api.php、摘要和退款能力，成功通知必须再次查单 |
| airwallex | airwallex，Payment Intent 与前端组件 | client_id、api_key、webhook_secret、live。live 默认 false。merchant 为事件账户。SDK 只在用户主动打开支付时动态加载，回环验证不向 SDK 发送支付请求 |

支付宝和微信使用 PEM 格式 RSA 私钥和平台公钥，至少 2048 位。通知路径为 `/payments/{方式}/{版本}/notify`，仅 EasyPay 同时允许 GET 和 POST。旧路径 `/payments/{方式}/notify` 仅在该方式只配置一个版本时可用。多个版本返回 409，部署前需先调整渠道通知地址。Stripe、微信和 Airwallex 校验五分钟时间窗。先验原始请求，再核对归属和金额，最后原子写入回执、过账和履约。验签或查询失败不发放。用户 POST `/api/v2/orders/{id}/confirm` 主动查单。创建响应丢失时不重发，若远端 ID 也缺失则需等已签通知或人工核对。退款结果不确定时保留占用，重试只查原退款，EasyPay 缺少可靠查退款能力时留待复核。

### 分档商品与微信支付

管理员通过 `/api/v2/admin/products` 列出和发布已有收款渠道对应的商品，可改标题、赠额和上架状态。发布绑定底层报价版本。下架或改价后旧报价不能再建单，已创建订单沿用原快照。新收款渠道及本金、币种仍通过部署配置管理。

可选 `product` 含 id、title、principal_minor、bonus_minor、rate_ppm、fee_bps、timeout_minutes。USD 到账分为本金加赠额，赠额不超过本金。rate_ppm 是每美元对应渠道货币单位数乘以一百万，USD 必须为一百万。手续费按基点计。先将本金分乘以 rate_ppm 和一万加 fee_bps 的和，再除以一百亿，只在最后向上取整一次。结果必须等于 price_minor。订单本地有效期为 1–1440 分钟，远端会话过期规则由各渠道决定。迟到支付仍按原交易入账并标记 late。退款以实际到账余额为分母按原成交比例折算，非整数最小单位拒绝。

同一支付方式和商品可绑定多个完全相同的有效报价。每个渠道版本的可选 `daily_limit_minor` 按 UTC 当天已下单金额约束，含取消未付订单，防止迟付突破限额。按已分配金额最少、版本号最小依次选择。每个方法的版本对应独立配置，改价、换商户和换实例都须新建版本。不要删除旧版或就地更改其冻结条款。

微信 `channel.jsapi` 含 authorize_url、token_url、app_secret，对应同一支付公众号的网页授权和换码接口。授权范围限定 snsapi_base。单独登记 `/api/v2/wechat/payment/callback` 和支付目录。授权绑定订单、浏览器、原会话，五分钟内单次使用。只在服务端临时使用付款人标识，不作为登录或绑定材料。预下单前持久化发送标记。结果不明时只查原单，不能重新发送。收银台使用微信内置支付桥，支付完成后以签名回调或查单为准。

### 工作台与运营

`/dashboard` 显示本人最近七个 UTC 自然日的用量、前 50 个模型、分组 RPM 和公告。管理员在 `/admin/ops` 查看全站用量、今日最多 100 个账号的当前占用、已结束尝试的 P95 耗时与按币种统计的实收及已退金额。过期探测结果显示未知。用户检索和分组 RPM 覆盖在 `/admin/users`，清除后恢复成员默认值，用户及账号自身的限制仍单独执行。

开放给管理员的 `/api/v2/admin/announcements` 管理纯文本公告，可指定单个分组，修改产生新版本并重新统计已读。`/api/v2/admin/vouchers` 签发或撤销单次 USD 余额兑换，支持限定领取人和到期时间。仅首次响应交付兑换内容。在 `/redeem` 兑换时锁定记录并经账本发放，重复操作不重复入账。管理写接口和幂等键见生成的 OpenAPI。

管理端 `/api/v2/admin/metrics` 提供全站或组内快照、历史和模型延迟分布，`/api/v2/admin/metrics/live` 推送实时快照。全站容量按账号去重。`/api/v2/admin/system-events` 可按网关、探测或维护筛选，并返回容量样本水位。用户错误详情受归属和可见性开关共同约束。

### 账号探测、图片和备份

- 目录 `models_url` 与受支持平台的 `quota_url` 需和 `resource_url` 或 `api_url` 同源。管理员先探测再应用目录，拉取失败保留上次应用结果。额度展示来源和采样时间，样本超过十分钟或超过重置时间按未知处理。OpenAI 可选 `personal_account`，要求匹配个人账户和套餐。账号页可设置 60 至 600 秒探测周期。
- 顶层 `proxies` 按名称配置 `url`、授权组数组 `groups`、可选的 `expires_at` 与 `fallback`。仅绑定到全部关联组均获准的账号。主代理失效时只用获准且有效的指定备选代理，无可用备选则拒绝该出站。不要将代理交给不受信任的运营者。
- OpenAI 图片模型须在 `operations` 显式启用 `images` 并发布按张计价的价格。同步 `POST /v1/images/generations` 接受 1 张，超过等待期可返回 202 和任务编号。异步 `POST /v1/images/generations/async` 接受 1 至 4 张。两者均需幂等键，支持 1024×1024 PNG。批次取消只释放排队项，单项和 ZIP 下载沿用原授权。对象与入账在 PostgreSQL 同事务发布。保留期按新任务采用的存储配置计算，默认 24 小时，可设 1 至 720 小时。
- 图片编辑使用 `POST /v1/images/edits`，PNG 图片字段最多 8 MiB。Responses 的图片工具限单一图片调用。批次取消和归档使用批次编号，单图下载使用实际完成项编号。仍在使用或有对象的存储配置不能退役。
- 以非特权系统用户执行 `python3 tools/backup.py --directory <私有目录> <操作>`。源库使用 libpq 环境或服务文件，PostgreSQL 工具须在 PATH 内。用 `create` 立即备份，或以 `plan --at HH:MM --zone UTC --keep 7` 写入计划，由部署环境定期执行 `due`。用 `status`、`list` 查看状态和清单，`verify <编号>` 校验并在隔离实例恢复，`archive <编号>` 保护副本，`export <编号> <新目录>` 导出，`delete <编号>` 删除。发布前核对钱包、额度窗口和已完成图片的结算及产物。须另行保管配置和解密材料。

### 备份面板

管理员从 `/admin/ops` 的「维护任务 → 数据库备份」查看最近检查、面板申请编号、阶段和时间。GET `/api/v2/admin/ops/backup` 读取状态，POST 到同一路径提交空对象，受理后返回 202 和任务编号。只允许站点管理员操作。重复提交同一操作返回原编号，代理未在五分钟内上报或已有未完成任务时，新申请返回 409。受理后刷新查看结果，等待恢复核验通过后再使用副本。

代理部署需单独启用 [备份源和任务领取](../deploy/README.md#备份源)。面板仅显示本机安装对应来源的面板任务。原有定时备份、手工备份和副本管理仍使用运维工具。

## SMTP 试投

可在 `email.smtp` 配置 `host`、`username`、`password`、`from`、`recipient`。默认使用 465 端口的隐式 TLS，`port` 可指定其他隐式 TLS 端口，`ca_certificate` 可添加私有 CA 的 PEM 证书，仍校验服务名。管理员调用 `POST /api/v2/admin/mail/probe`，`deliver` 为假时只连通并认证，为真时向固定收件人发送一封测试邮件。试投独立于邮件队列，队列继续通过现有 HTTP 邮件服务投递。

## 回归

安装 Rust、Bun、Playwright Chromium、PostgreSQL、Redis，Python 依赖见 [requirements.txt](../tools/m0/requirements.txt)，SMTP 回环另需 OpenSSL。设置 `PG_BIN` 为 PostgreSQL 可执行目录、`REDIS_BIN` 为 Redis 服务端路径，使用可启动本地临时进程的环境。脚本创建隔离库，不读取线上业务数据。

```sh
set -e
export PG_BIN="$(pg_config --bindir)" REDIS_BIN="$(command -v redis-server)"
export PATH="$PG_BIN:$PATH" PYTHONPATH="$PWD/tools/m0"
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
python3 tools/m0/postgres.py
(
  cd web
  bun install --frozen-lockfile
  bun run generate --check
  bun run typecheck
  bun run build
  bunx playwright test tests/ui.spec.ts tests/integrations.spec.ts
  bun run measure production
)
cargo build --locked -p nextapi --features embed-web
for suite in integrations members p1 continuity inference boundaries backup submission workspace browser p2 adaptation p3; do
  python3 "tools/m1/$suite.py" || exit 1
done
```

生成前端契约会调用 Cargo 默认构建。先完成 Web 检查，再构建嵌入式服务。运行回环期间不要覆盖同一个 `target/debug/nextapi`。截至 browser 的用例对应 [P1](05-implementation/m5/p1.md)，p2 与 adaptation 覆盖 [P2](05-implementation/m5/p2.md)，p3 另验专项操作。容器检查见[部署说明](../deploy/README.md#容器和入口)。在可创建临时系统服务的 Linux 测试机另跑 `python3 tools/m1/deployment.py`，需 systemd、OpenSSL、Nginx，可用 `NGINX` 指定程序路径。`members.py` 跨动态口令时间步核对失效与重放，`p1.py` 等待实际调度和超时，`continuity.py` 核对历史归属与结算。`workspace.py` 和 `browser.py` 驱动嵌入页面，回读独立库核对注册、协议与赠额、工作台、调用凭证、分组账号、价格、订阅和兑换。注册挑战的成功与拒绝由 `integrations.py` 对回环 Siteverify 校验，浏览器另验外部组件不可加载时无法发信。

历史回环只在独立测试库使用。默认二进制、生产 OpenAPI 与主页均不提供模拟收款或模型服务。等上面的嵌入版测试结束后再切换构件。网络分区用例另需 `socat`，旧版迁移与 304 项矩阵比对见 [M5 复验步骤](05-implementation/m5/README.md#304-项核验)。

```sh
set -e
cargo build --locked -p nextapi --features fixtures
for suite in verify reservation streams protocol segments media finance operations collections_lab long_stream failover; do
  python3 "tools/m1/$suite.py"
done
python3 tools/m1/failover.py --partition
cargo build --locked -p nextapi --features embed-web
```

本地证据覆盖授权跨站回调、合规确认、审计查询与自动保留期清理、调用凭证自查、停机交接、模型列表、原生 Responses、Chat 与 Messages、输入计数、真实 HTTP 流结束及断流处置、三家上游换码、手动及临期刷新、轮换、竞争、撤销后旧代拒写，三种身份及错绑、重放，五渠道创建和签名回调、篡改、Stripe 主动查单和部分退款、收银页面回读。未验证生产应用准入、真实收银页面或每种退款方言。测试脚本通过不等于完成 m5 签收。
