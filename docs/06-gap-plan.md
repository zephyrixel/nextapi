# 06 · 三方差异与补齐计划

[304 项决策](03-feature-matrix.md) · [逐项正反例与已有证据](05-implementation/m5/cases.md) · [原施工包](05-implementation/coverage.md)

[首批已实现的集成与复验步骤](07-integrations.md) · [本轮交接记录](../HANDOFF.md)

## 工作树增量

基于 `47f855a` 的未提交实现与验收见 [接入说明](07-integrations.md) 及 [交接](../HANDOFF.md)。下表保留历史基线。本轮新增 I10、I11、I15、J01、J02、O11、Z18、W07、Q10 的局部回环证据。推理覆盖 Q02、Q05、Q08、Q24、Q25、R04、R16、R25、R28、F01–03、I08、J11–13 的部分场景。使用 `tools/m1/integrations.py` 和 `tools/m1/inference.py` 在默认构建、独立数据库和回环服务上复验。供应商准入与 m5 逐项签收仍需独立验证。

## 审计口径

本次核查以 NextAPI `main d45ce83` 为起点。对本地只读 Sub2API 用 `git show v0.2.33:<路径>` 读取标签 `efc24fdc0`，工作区 HEAD 比它多三次提交。旧端路径除前端外均相对 `backend/internal/`。旧端许可为 LGPL-3.0，CPA 主仓为 MIT。本次仅对照行为、公开文档和目录，独立实现。CPA 的证据为静态观察，未运行该项目，也未用真实账号或生产资金验证。

- [CPA 主仓结构](https://github.com/router-for-me/CLIProxyAPI/tree/d7cf8b619c3f) 取 main 树。另查得 release 标签 v8.1.40，二者没有假定为相同修订。
- [CPA 中文文档快照](https://github.com/router-for-me/CLIProxyAPIDocs/tree/a9f717ebab81/docs/cn) 重点看 `configuration/provider`、`configuration/options.md`、`management/apiv8.md`、`management/redis-usage-queue.md`。旧版管理接口单列，不混用版本。
- [CPA 管理面板](https://github.com/router-for-me/Cli-Proxy-API-Management-Center/tree/98adea3111c9/src/features) 独立仓。目录能证明有对应模块，无法证明每项操作均可用。
- NextAPI 按路由注册 → 处理器 → 存储或出站 → 可执行样本追踪。旧端复数路由归为一个行为。按标签重数 `server/routes`，admin 432、auth 59、user 66、payment 36、gateway 79 处直接注册及 42 处 rootRoute 调用。前端 routes 数组 66 个 path，另一次登录跳转不计。矩阵的 739 是注册位置，不能和新端操作数相除求完成率。

基线 `crates/nextapi/src/http/control.rs` 的 OpenAPI 有 51 个操作。Rust 有 44 处 `todo!()`，分布在 access 4、commerce 3、gateway 4、inference 3、nextapi 2、payments 7、pool 4、providers 5、storage 3、wire 9。Web 有 15 处明确抛出 Not implemented，features 中 63 行单独的 return null 仅作排查线索。研究开始时工作树已有未验收的 OAuth 草稿与 0039 迁移，编译检查暴露时间序列化特性缺失，均未计入基线。

## 真实差异

| 面向 | Sub2API v0.2.33 | CPA 结构与公开契约 | NextAPI 基线与实际缺口 |
|---|---|---|---|
| 用户和商业边界 | `server/routes/{auth,user,admin,payment}.go` 贯穿注册、用量、授权、订阅、返利、付款和后台处置 | 管理重点是上游凭据、代理、模型和用量队列。在所查目录和管理文档中未见可替代订单、钱包、退款的契约 | `storage/src/pg/{runs,ledger,orders,refunds}.rs` 已有预留、过账、作用域和恢复。保留现有事务，补外部事实入口。队列事件不能充当收款回执 |
| 上游 OAuth | `pkg/{openai,oauth,geminicli}/oauth.go`、`service/token_refresh_service.go` 有平台参数、会话、续期。Claude JSON 换码、Google 离线授权与 OpenAI 表单不同 | `internal/auth/{codex,claude,…}`、`sdk/cliproxy/auth/auto_refresh_loop.go`。Codex/Claude 文档有本机回调及无浏览器选项。v8 有发起、轮询、取消、回调匹配、手动刷新。v8 列出的内建 OAuth 登录方中未列 Gemini，不能由 Gemini 协议支持推断其登录方式 | `providers/src/auth.rs` 只有材料接口，`config.rs` 仅允许 simulation。先按注册应用回调做三家，配置限定端点和授权范围。独立检查应用资格，不能借用 CLI 的应用身份或假定能调用所有模型 |
| 外部登录 | `auth.go`、`handler/auth_*oauth*.go` 有 GitHub、Google、LinuxDo、微信、OIDC、钉钉及补注册、绑定 | 管理登录、上游登录和插件前端鉴权均不等价于本地用户生命周期 | `control/identity.rs` 已有本地会话和撤销，`federation.rs` 是空入口。用提供方命名空间及稳定 subject，区分登录、主动注册、已有会话绑定。普通 UserInfo 获取不宣称完整 OIDC |
| 交易和退款 | `payment/provider` 五个适配器均有创建、查单、通知和退款。EasyPay 另有确认，另外四家可见查退款。回调中仅 EasyPay 同时接受 GET/POST | 主仓未发现这些支付渠道的收银契约 | `0023_collections.sql` 七个名称共用模拟捕获，`payments/src/lib.rs` 宏体未实现。Y09–Y13 的证据为 `collections_lab.py`。订单与钱包限定 USD，外币实收须另存快照。退款审批会立即写模拟成功，必须与真实渠道隔离 |
| 协议和调度 | `gateway.go` 还有 count_tokens、embeddings、模型目录、Gemini REST、批图、编辑和视频等。平台、账号、协议分层 | `sdk/api/handlers/{claude,gemini,openai}` 与 `internal/translator/{openai,claude,gemini,interactions,…}` 分离。翻译器目录不保证任意双向保真 | `http/inference.rs`、`socket.rs`、`wire/src/{chat,messages,gemini}` 已有 Chat、Responses、Messages、部分 WS 文本与工具轮次、异步图片。出站 `providers/src/simulated.rs` 仅到回环。健康探测与真实模型调用分开验收。缺能力时预扣前明确拒绝 |
| 控制面和运行 | `admin.go`、`managementmcp/catalog.go` 覆盖用户、账号代理、路由、监控、风控和 37 个工具 | v8 管理面提供配置、凭据、重置冷却、日志、用量、插件。用量队列是消费接口 | `http/mod.rs` 已挂组、账号、调价、复核和权限。MCP 仅有目录类型，未挂载授权服务。控制动作需重新校验管理员权限、记录审计并支持失败恢复 |
| 前端 | Vue 路由涵盖站点、回调、用户、支付、运维和管理员操作 | 独立面板有 authFiles、oauth、providers、quota、routing、logs、plugins 等模块 | React 路由已分区，`web/src/api/http.ts` 有真实 fetch，但 `auth/public.tsx` 多处空组件、`auth/SignIn.tsx` 演示跳转、`accounts/pages.tsx` 样本行、`checkout/pages.tsx` 仅接受 demo。应先交付发现、发起、返回、失败、重试和服务端重读，之后补视图 |

## 分母、取舍与顺序

逐行读取 m5 索引末列。304 项中 68 项有局部脚本，236 项为“待补”。后者含保留 135、简化 81、删除 20，需补行为的为 216 项。68 项仍需要真实集成回归，尤其 Y09–Y13、Y17、Y20、I04、Q01/Q03/Q04、R18。原索引签收为零。这份排程不改变历史证据。

P0 先防错绑、错账和误转发，再打通可验证集成。P1 补用户可用路径和故障恢复，P2 扩展平台和经营工具，P3 做专用体验与交接。D 维持关闭，在对应功能上线前跑负例。下表每个 ID 只出现一次，区间含首尾。原工作包、旧路由与合成角色由同 ID 回查 m5。每组除了末列，还须逐项跑原正反例。

| 优先级 | 交付组 | 待补编号 | 数量 | 最低验收 |
|---|---|---|---:|---|
| P0 | 入口与出站边界 | B01 I08 J11–13 R25 R28 | 7 | 来源和授权限速、地址策略、请求上限、失效缓存。重放、重定向、停用身份均拒绝 |
| P0 | 上游授权生命周期 | F01–03 F15 F17 F20 F27 F36 N06–07 N20–21 | 12 | 三方授权、单写续期、状态观测。旧租约写回失败，禁用账号退出候选 |
| P0 | 外部主体 | I10–11 I15 I18 | 4 | 同主体可回登，不同主体不能凭同邮箱接管。绑定须有效会话 |
| P0 | 结算与支付配置 | Y03 Y08 Y15 Y19 | 4 | 冻结商品价与渠道价，退款回原实例，微信支付授权和普通登录隔离 |
| P0 | 协议正确性 | Q08 Q24 Q25 R04 R16 | 5 | 模型目录和实际可选集一致，错误保留重试语义，缺能力不计费 |
| P0 | 审计与交接 | J01–02 O11 O19 Z18 | 5 | 停接、互斥、脱敏审计和排空，两个副本不能重复执行 |
| P1 | 注册与账号安全 | I01–03 I05–06 I09 I13 I16 I19 | 9 | 注册策略、恢复、二次确认及 OIDC 验签，禁用主体不能续期 |
| P1 | 站点与工作台 | B05–07 B09 W01 W03–04 W06–08 W16 W19 W21 | 13 | 公开投影、工作台和管理检索。跨用户不可读、隐藏分组不可见 |
| P1 | 原生文本与发现 | Q02 Q05 Q07 Q09–12 Q23 Q27–29 F37 | 12 | 计数、向量、目录、流结束与工具顺序。断流不得合成成功 |
| P1 | 账号运营 | F21 F23 N08–10 N13–14 N16–17 | 9 | 额度来源及新鲜度、模型同步、受控代理和定时探测。超时显示未知 |
| P1 | 调度和价格 | R03 R07 R09–10 R12–13 R17 R19 R26 E08 E18 E30 | 12 | 并发、粘性、定价与不足提醒。换组和候选变更后重验 |
| P1 | 权益与经营 | E19 E22 E24–26 Y14 Y18 | 7 | 套餐、统计、订阅和兑换，撤销、并发兑换精确一次 |
| P1 | 任务与对象 | H01 H05–06 H19 E31 Z06 Z08 | 7 | 批次取消、归属、下载和保留期。清理后不可读取，冻结按产物释放 |
| P1 | 可观测性 | O01 O03–06 O10 O12–14 O16 | 10 | 错误归因、延迟和主动探测。原始载荷与密钥不进入日志 |
| P1 | 备份与通知 | Z02–04 Z07 Z09 | 5 | 模板、公告、备份校验和隔离恢复。失败不覆盖可用副本 |
| P2 | 联合身份扩展 | I07 I12 I14 I17 | 4 | 通行密钥、微信、钉钉、通知邮箱。组织范围及用户在场校验 |
| P2 | MCP | W12–15 | 4 | 发现、授权、撤销和工具清单。按 37 工具逐项验范围和写操作幂等 |
| P2 | 扩展供应商 | F04–10 F14 F16 F28–29 F31–33 F35 | 15 | 每平台至少一条有权模型及不支持能力负例。无额度接口时保持未知 |
| P2 | 账号和渠道治理 | N04–05 N11–12 N15 N18 N22 R02 R05–06 R08 R14 | 12 | 导入去敏、影子共享、复合选路及版本限制。不可绕开共享容量 |
| P2 | 协议与搜索 | Q13–14 Q16–20 R27 E13 | 9 | 会话、显式缓存和搜索。缓存跨账号拒绝，搜索按成功计量 |
| P2 | 音视频 | H07 H10–14 H16–18 E12 E29 | 11 | 生命周期、原账号回读、媒体落盘和超时核对。无产物不虚构产量 |
| P2 | 增长与运营 | W10–11 W17–18 W23 W27 E02 E09 Y24–25 | 10 | 返利、兑付、峰谷规则和聚合。冲正后余额及汇总一致 |
| P2 | 风控 | J04–10 J15 | 8 | 策略版本、审核事件、误判回退、最小化留存。敏感材料不可检索 |
| P2 | 维护与监控 | O02 O07–09 O15 O17–18 Z05 Z11 Z17 | 10 | 清理预览、被动视图、模板、告警与部署。回填不得双计 |
| P3 | 专用兼容与体验 | B08 B12 W25 Q15 H09 F11–13 F18 F24 Z15 Z19 | 12 | 专用适配、指引和离线预览。逐能力启用，缺少授权禁止上线 |
| D | 关闭旧授权与伪装入口 | W26 Q26 F19 F22 F25–26 F30 F34 N19 R15 Z20 | 11 | 无导入旧会话、代登或伪装入口，存量迁移后撤销旧权限 |
| D | 关闭资金和审计旁路 | E16 Y07 Y21 J03 | 4 | 匿名查单、绕过账本和清空审计均不可达，历史凭据可核对 |
| D | 关闭旧部署能力 | B04 Z10 Z12–14 | 5 | 旧入口无副作用，检查旧作业、离线备份和替代运维手册 |

合计 P0 37、P1 84、P2 83、P3 12、D 20，共 236 项。

## 真实集成的交付顺序

### 1. 授权与身份

1. 将 simulation 和 integration 显式分开。回环开发配置只准回环，正式端点由管理员配置并强制 HTTPS，拒绝跟随跳转。凭据通过受限配置注入，响应、日志、迁移和前端均不含长期材料。测试只用运行时随机值。
2. 首批补 F17、F20、F27、F36、N06、N07。先创建平台账号，管理员发起授权，浏览器回调校验 provider、会话、state 和时限，PKCE 换码。授权材料以账号和应用为上下文加密保存。刷新只允许一个写入者，刷新值轮换后保留新值，缺失则沿用旧值。到期前主动续期，探测区分撤销、权限不足、限流、临时失败与成功。断开本地绑定与远端撤销分开说明。
3. I10、I11、I15、I18 先接 GitHub、Google 和 LinuxDo 的稳定用户标识。已登录绑定和允许注册时的新建走独立分支，复用本地会话。回调重放、跨浏览器、注销后回调、禁用用户、同邮箱不同主体均有拒绝用例。后续 I13 需另验发现文档、issuer、audience、nonce、签名和密钥轮换。
4. 验收使用本地授权站及双连接 PostgreSQL。校验表单与 JSON、S256、失败后重试、双副本争抢、过期租约和旧代写回。账号卡片仅读配置状态、检查时间、失效时间和结果。任何授权成功都不能自动扩大可用模型集合。

参考 [RFC 9700](https://www.rfc-editor.org/rfc/rfc9700)、[Google 服务端 OAuth](https://developers.google.com/identity/protocols/oauth2/web-server)、[GitHub 授权](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps) 及 [CPA v8 管理接口](https://github.com/router-for-me/CLIProxyAPIDocs/blob/a9f717ebab81/docs/cn/management/apiv8.md)。平台专用应用的回调限制、授权范围和上线资格按运营方注册资料复核。

### 2. 五渠道与账务闭环

先补第一列各自真实报文，再串联原订单、验签、查单、回执及退款。所有回调先限制原始字节数，拒绝歧义字段。验签前不重排 JSON。回跳页面只能重读服务端状态。验签通过仍要核对商户、实例、业务订单、成交状态、币种和最小单位。重复事实只产生一次入账，异单同流水或同单不同流水拒绝。收款、履约、发件箱在同一事务成功后才给渠道成功应答。

| 渠道与公开依据 | 出站与回调 | 本地契约和失败样本 |
|---|---|---|
| [Stripe](https://docs.stripe.com/webhooks/signature) | Checkout Sessions 表单、幂等键、签名头时间戳与原文 HMAC-SHA256，处理多签名、延迟支付 | 过期、改动空格、未支付完成事件、实例不符、异步成功及退款查询 |
| [支付宝](https://opendocs.alipay.com/open/203/105286) | 开放平台网关 RSA2，区别请求与通知签名字段，响应按原始业务节点验签 | 重复键、错误应用或收款方、非法小数位、签名错误、退款业务号 |
| [微信支付](https://pay.weixin.qq.com/doc/v3/merchant/4012071382) | API v3 请求方法、路径、时间、随机数和原文签名，平台序列号验签，AES-GCM 解密资源 | 错序列号、坏标签、应用或商户不符。Native 先行，JSAPI 必须有独立支付授权绑定 |
| EasyPay | 选定商户部署的兼容协议，记录排序、空值、编码和摘要规则。默认再查原交易 | GET/POST、重复参数、非成功、二次查单冲突或超时。不同站点方言不自动降级 |
| [Airwallex](https://www.airwallex.com/docs/api) | 短期访问授权、Payment Intent、按请求号防重，时间头与原文 HMAC-SHA256 | 毫秒时间窗、账户及事件匹配、精确小数、退款关联、重放 |

- 下单一次性登记渠道、配置版本、商户、币种与成交价。USD 钱包和 CNY 收款分开，不用浮点折算。未配置报价或没有合格实例则拒绝。停接新单后仍可确认历史交易。审批先预留，退款超时保留待核对并查原操作，禁止把超时当成功或重复发起。
- 先验固定产品、扫码和托管或组件流程，再扩展移动端、JSAPI、活动、动态限额与实例切换。每个方言都要有独立本地签名方和至少一个篡改样本。拒收回调、过期后付款、断线及并发重复在数据库层核对回执数、余额、持有额和审计。

### 3. 协议、控制面与前端

- 先做可执行能力表，统一目录、预览和准入。按协议和授权方式明确支持集。先验同协议文本，再验工具顺序、缓存计量、模型别名、错误和流中断。无授权、超预算、模型不支持时不调用上游。扩展 Q11–Q14 前保留 WS 已有样本。
- 控制台首批交付登录入口、已绑定身份、账号授权和检查、真实收银恢复。OpenAPI 同步生成，使用现有请求层。Playwright 走本地服务，检查授权拒绝、过期重试、界面刷新后读回、已撤销权限、语言和移动布局。模拟数据仅保留在显式演示路径。
- 先处理真实入口触达的 Rust 占位。每处替换须有确定的输入输出、拒绝分支和可运行样本。尚缺业务前提的接口保留缺口，禁止以永远成功、空路由或固定错误冲抵完成数。

### 4. 验收、回退与后续批次

按上述顺序先交付 P0 的授权、渠道和高风险拒绝路径，然后按表中组推进。各组将样本链接回 m5 的 ID，记录修订、配置类别、是否本地、请求结果、持久影响、恢复证据和仍未验证部分。原有 68 个局部样本保留，禁止把“本地通过”改称供应商认证。20 个 D 项逐项留负例、存量处置和替代入口记录。

运行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`。数据库场景在独立回环实例执行，明确记录默认跳过项。Web 执行 `bun run generate --check`、`bun run typecheck`、`bun run build` 和相关浏览器用例。另核对差异中无凭据、真实回包或非预期版本变更。回退时先停新授权和新收款，保留存量配置与回调、查单和退款通路。未确认的外部结果继续核对，禁止切回模拟成功。只有作用域、权限、会计、恢复、交接证据均充分后才考虑放量。
