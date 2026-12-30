# 07 · 集成配置与本地核验

[优先级与范围](06-gap-plan.md) · [回环实验](../tools/m1/integrations.py) · [HTTP 路由](../crates/nextapi/src/http/mod.rs)

## 启动边界

默认构建只接受 `NEXTAPI_MODE=integration`。设置 `NEXTAPI_INTEGRATIONS` 为受限 JSON 配置文件路径。数据库、Redis 和监听地址沿用 `NEXTAPI_DATABASE`、`NEXTAPI_REDIS`、`NEXTAPI_LISTEN`。监听仍限回环。先运行 `nextapi init` 检查 Redis 并应用截至 0041 的迁移，已有安装保留原用户，再运行 `nextapi serve`。首次安装按原 CLI 约定从标准输入接收账号。不要为已运行的仿真库接入真实资金。

文件仅挂载给服务进程。未知字段会拒绝启动。不要记录配置、授权回调查询串、收银跳转地址、订单组件引用、EasyPay 查单请求或原始报文。密钥由部署环境提供，不写入仓库。变更配置需重启。测试用例的 `Providers.config` 按需生成完整的临时结构。

| 顶层字段 | 内容 |
|---|---|
| `origin` | 规范化站点源，无路径或结尾斜线。HTTP 仅允许回环 IP，且所有服务端请求端点须为回环。公开站点用 HTTPS，运营方控制 DNS、网络出口及可信上游，禁止不受信任者写入配置 |
| `trusted_proxy` | 可选，受信任的直连代理 IP。配置后该代理须覆盖并提供唯一的 `X-Real-IP`，不能透传用户自带的值。默认只认 TCP 对端，反代后所有用户会共享该来源的限额 |
| `sealing_key` | 标准 Base64 编码的随机 32 字节密钥，用于加密待换码材料、账号授权和收银步骤。多副本必须一致。未提供在线重封装，直接替换将无法读取旧密文 |
| `oauth` | 名称到提供方的对象。名称由 1–40 个英文字母、数字、下划线或连字符组成。公开发现仅投影名称、平台、注册开关 |
| `payments` | 渠道数组。每种方式当前限一个配置，缺省禁用。模拟通知和模拟捕获在集成模式下关闭 |

## 授权

每个提供方配置 `platform`、`authorize_url`、`token_url`、`resource_url`、`client_id` 和 `scope`。有需要时注入 `client_secret`。授权 URL 不带查询串，实际回调需注册为站点源加 `/api/v2/oauth/{provider}/callback`。凭据来源由注册应用及其许可决定，禁止复用第三方 CLI 身份。令牌响应走 JSON，账号授权要求正整数有效秒数。资源端点配置为允许 GET、Bearer 鉴权、返回 JSON 的低成本接口，单次响应上限 512 KiB。

- 上游选 `openai`、`claude` 或 `gemini`，对应同名分组与账号平台。创建账号时 `access_mode` 为 `oauth`。Claude 可配 `anthropic_beta`。Gemini 请求离线访问。先由管理员建组、建账号，在账号页发起授权，或在 start 请求选择 account 并带字符串 account_id。
- 用户身份选 `github`、`google`、`linuxdo` 或 `userinfo`。GitHub 和 LinuxDo 取正整数 id，其他取稳定 sub。只接受来自已配置用户信息端点的主体。显式选择 `bind` 需本地会话。默认关闭新建，开启 `allow_registration` 后可选择 `register`，新用户没有管理权限和组。登录选 `login`。完整 OIDC 发现与 ID Token 验证在后续范围内。
- GET `/api/v2/public/integrations` 获取非敏感选项。POST `/api/v2/oauth/{provider}/start` 需要同源 Origin。一次流程有效 10 分钟，同一浏览器同一提供方同时只保留最新发起的绑定。浏览器使用返回的授权地址导航。回调只接受对应浏览器，消费后重试需重新发起。管理绑定再次检查原会话。更改应用或资源端点会改变授权命名空间，需先安排重新绑定。
- 管理员 POST `/api/v2/admin/accounts/{id}/health` 或 `/refresh` 核验、强制刷新。DELETE 同一账号下的 `/authorization` 断开本地授权，远端撤销需依提供方另行处理。后台每 30 秒扫描，检查前两分钟内到期的材料，成功后按到期时间与十分钟上限安排重查。已撤销的授权停止后台轮询。健康表示资源探测结果。模型调用还需要独立的模型映射、有效定价和预算。

## 推理接入

在对应上游的 OAuth 配置内增加 `models` 对象。键为组内公开模型名，每项有两个必填字段。名称只允许 1 到 128 个 ASCII 字母、数字及 `._:-`，同平台同公开名只能属于一个提供方。未配置映射的应用只能做授权和探测。进程不接受 `NEXTAPI_MODEL` 覆盖真实端点。

- `upstream` 填供应商实际接受并在响应中返回的模型名。建议使用明确的快照名。返回不同模型时按结果不明处理。下游只看公开名。
- `context_tokens` 填该模型单次输入和输出合计的硬上限，取正整数。生成前按这个总量预留，可信终帧按实收计量结算。上限由运营方根据供应商契约核实。配置过高会占用更多余额，配置过低可导致超界后转人工复核。客户端输出限制不能代替总量。

在控制面给组分配同平台账号、模型、成员和有效的 `total_tokens` 价格。为成员签发该组调用授权。探测成功后通过 `GET /v1/models` 和 `GET /v1/models/{model}` 核对可见集。两者不建调用单，条件查询先重验权限和实时可用性。可用性不保证当时的余额或并发槽位。账号停用、续期、授权过期或重查逾期时退出候选，要等新探测成功才恢复。

| 平台 | 客户端入口 | 供应商请求 |
|---|---|---|
| openai | Chat Completions，Responses 的文本和工具子集，含既有 Responses WS 入口 | POST `/v1/chat/completions` |
| gemini | 同上，须拥有兼容接口的调用权限 | POST `/v1beta/openai/chat/completions`，不代表原生 Gemini REST 或 Live |
| claude | Messages 文本和工具，输入计数 | POST `/v1/messages` 和 `/v1/messages/count_tokens` |

模型请求以 `resource_url` 的源为准，替换为表内固定路径。只用已登记应用获得的 OAuth 授权。授权方能返回用户资料或模型列表，不能证明授予了生成权限。部署前逐项确认应用资格、作用域、模型名和实际配额。用户提供的 Beta 请求头会被拒绝。Claude Beta 由运营方设置。计数只接受模型、消息、系统和工具字段，依赖同一组的授权和价格，不创建生成预扣。Chat 的两个输出上限字段只允许选一个。流式 Chat 强制请求计量，完整终帧和 EOF 缺一不可。缓存读取按输入子集计量，非零 Claude 缓存写入尚无独立费率，进入复核。

公开部署使用 HTTPS，服务直连时校验 IP 和实际 DNS 结果。私网、回环、链路本地和非公网地址受限。不跟随重定向，不使用环境代理，不自动重发 HTTP 请求。回环 HTTP 站点只接受回环 IP 作为端点。入口正文最多 256 KiB，不接收压缩体。推理响应累计最多 1 MiB，SSE 事件最多 64 KiB。每来源按分钟限流，登录和授权流程合计 60 次，公开读取 600 次，控制面 2400 次，输入计数 120 次，其余推理和 WS 握手 6000 次。连续窗口内达到 30 次未认证响应会暂时拒绝该来源，网关的授权、容量和费用约束另算。

## 付款与核对

渠道对象含 `merchant`、正整数 `revision`、不带路径的 `api_base`、`currency`、整数 `price_minor`、布尔 `accepts_new` 及 `channel` 对象。两位小数，固定商品为 USD 100 余额，渠道报价由运营方指定。CNY 成交与 USD 钱包分别记账。退款申请以 USD 分计，按原价比例必须能精确折算为渠道最小单位。旧配置只将 accepts_new 置为 false 可停止新单并继续查旧单。存在存量交易时不可直接替换商户、报价或版本，尚无多版本解析器。

| channel.kind | 方式与回调路径段 | 额外注入字段 |
|---|---|---|
| stripe | stripe，托管 Checkout | secret、webhook_secret。live 默认 false。connected_account 默认 false，启用时 merchant 必须是已配置的关联账户，独立商户由专属签名材料和元数据绑定 |
| alipay | alipay，CNY 扫码，mobile 可选移动端 | app_id、private_key、platform_key，merchant 为收款方标识 |
| wxpay | wxpay_native，CNY Native | app_id、serial、platform_serial、private_key、platform_key、api_key。使用平台公钥和对应标识，API v3 解密材料为 32 字节。未接通 JSAPI 支付授权 |
| easypay | easypay，CNY 经典兼容接口 | secret、payment_type，merchant 为 pid。按部署核对 submit.php 与 api.php、摘要和退款能力，成功通知必须再次查单 |
| airwallex | airwallex，Payment Intent 与前端组件 | client_id、api_key、webhook_secret、live。live 默认 false。merchant 为事件账户。SDK 只在用户主动打开支付时动态加载，回环验证不向 SDK 发送支付请求 |

支付宝和微信使用 PEM 格式 RSA 私钥和平台公钥，至少 2048 位。通知路径为 `/payments/{方式}/notify`，仅 EasyPay 同时允许 GET 和 POST。Stripe、微信和 Airwallex 校验五分钟时间窗。先验原始请求，再核对归属和金额，最后原子写入回执、过账和履约。验签或查询失败不发放。用户 POST `/api/v2/orders/{id}/confirm` 主动查单。创建响应丢失时不重发，若远端 ID 也缺失则需等已签通知或人工核对。退款结果不确定时保留占用，重试只查原退款，EasyPay 缺少可靠查退款能力时留待复核。

## 回归

安装 Rust、Bun、Playwright Chromium、PostgreSQL、Redis，Python 需 aiohttp、psycopg 和 cryptography。设置 `PG_BIN` 为 PostgreSQL 可执行目录、`REDIS_BIN` 为 Redis 服务端路径，使用可启动本地临时进程的环境。脚本创建隔离库，不读取线上业务数据。

```sh
cargo build -p nextapi
PYTHONPATH=tools/m0 python3 tools/m1/integrations.py
PYTHONPATH=tools/m0 python3 tools/m1/inference.py
python3 tools/m0/postgres.py
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd web
bun run generate --check
bun run typecheck
bun run build
bunx playwright test tests/ui.spec.ts tests/integrations.spec.ts
```

历史回环夹具需要显式 `cargo build -p nextapi --features fixtures`，只在独立测试库使用。默认二进制、生产 OpenAPI 与主页均不提供模拟收款或模型服务。

本地证据覆盖模型列表、三种推理出站、输入计数、真实 HTTP 流结束及断流处置、三家上游换码、手动及临期刷新、轮换、竞争、撤销后旧代拒写，三种身份及错绑、重放，五渠道创建和签名回调、篡改、Stripe 主动查单和部分退款、收银页面回读。未验证生产应用准入、真实收银页面或每种退款方言。测试脚本通过不等于完成 m5 签收。
