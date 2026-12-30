# 08 · 客户端适配与指纹行为对照

[功能取舍](03-feature-matrix.md) · [协议边界](04-technical-design.md#compat) · [缺口计划](06-gap-plan.md) · [现有集成](07-integrations.md) · [接入契约](#ports) · [实施计划](09-client-adaptation-plan.md) · [回归判据](#checks)

## 1. 结论与证据范围

最容易误判的是「关闭后还剩什么」。同一条请求上，客户端识别、出站标识、对话归属、正文改写和传输各有决策点。按下表分别验收，单看 UA 或最终 JSON 无法判断走了哪条分支。

| 问题 | sub2api | CLIProxyAPI（CPA） | NextAPI 设计结论 |
|---|---|---|---|
| 认可入站客户端后会原样转发吗 | Claude 可跳过系统提示重建，仍可能改元数据、日期和头。Codex 准入与出站统一分开 | Claude 原生判定可跳过 cloak，身份、Beta、设备、签名各自决策 | 来自客户端的信号只说明协议需求，不能扩大权限 |
| 关闭指纹后会保留原标识吗 | Codex 关闭收敛仍有账号隔离，Claude 关闭设备头统一仍可改会话 | Codex 关闭末次覆盖仍可能已有默认 UA。Claude 关设备固定仍有默认头 | 会话归属独立于客户端外观，不允许配置关掉隔离 |
| 谁改变用户可见语义 | 可能搬移系统指令、替换 instructions、删除孤立工具结果及改写回包工具名 | 可能重建系统块、固定会话日期、补回缺失调用、按规则替换正文 | 保留角色与顺序。按配置执行可逆名称映射和日期句规范化 |
| 什么叫签名 | Claude 的 CCH 开关已空转，归因版本后缀仍更新。推理签名另有路径 | 部分 Claude 生成路径仍在最终序列化后签名。推理签名另按来源处理 | 请求签名使用部署方密钥，推理元数据仍由原生协议和历史归属约束 |
| 使用何种粒度 | 服务配置、动态设置、账号类型与扩展、模型、入口、当前尝试 | 服务配置、授权种类与属性、单条配置、源与目标协议、会话、传输 | 部署限定能力，提供方选择公开协议，模型与操作只能收窄 |

**取证方式。** 2026-12-30 UTC 本地只读快照。下文按该快照的文件与行号定位。连续引用省略重复的仓库或目录前缀。按调用方、最终写入点和配置读取点判断行为。未运行参考网关、未发起上游请求，不推断服务商的检测、接纳、额度或缓存命中效果。

| 前缀 | 仓库与修订 | 相对根目录 |
|---|---|---|
| S | sub2api `f535c28b7c0d` | `backend/internal/service/`，`../` 回到 `internal/` |
| C | CLIProxyAPI `d7cf8b619c3f` | `internal/runtime/executor/`，`helps/` 为其子目录 |
| C根 | 同一 CPA 修订 | 仓库根目录，含 `internal/`、`sdk/` 和 `config.example.yaml` |
| N | nextapi `7e9961e81b1c` | `crates/` |

参考仓库根许可分别为 LGPL v3 与 MIT。第 2–5 节归纳可观察分支和状态边界，未移植源码、官方客户端提示文本、签名常量、设备样本或握手模板。第 6 节起为独立设计。沿用 03 的 Q21–Q25、Q28–Q29、R14 和 04 §6，N19、R15 已恢复，Q26 继续关闭。历史快照与当前实现的差异见下文。

## 2. OpenAI 兼容入口与 Codex

### 2.1 sub2api 的三次判断

**第一，账号是否接受请求。** `S/openai_gateway_forward.go:62–83` 在转换前调用识别器。`S/openai_client_restriction_detector.go:83–174` 的顺序直接影响结果。

1. 账号未要求 `codex_cli_only` 时跳过。全局 `gateway.force_codex_cli` 可提前放行，在名单判断之前。
2. 限制生效后先查拒绝名单，再由官方 UA、来源声明、允许名单或 App Server 资格选候选。App Server 资格可来自全局或账号。
3. 官方候选检查可解析版本及上下界。所选必需引擎信号按与关系匹配，空集不设该门槛，允许名单条目可声明跳过信号检查。版本、名单与请求体信号来自动态设置。此处判断分类，不提供调用者身份证明。

**第二，哪些标识需要隔离。** `S/openai_codex_account_identity.go:23–110,135–188,269` 按本次选中的上游身份解析命名空间，覆盖共享授权来源的本地账号行。会话值再受下游调用身份约束。转发时先保留客户原有会话线索，再处理账号作用域，最后才应用可选收敛。因此换号应重新计算，而同一上游身份的多个本地引用不必天然分裂。见 `S/openai_gateway_forward.go:624–671,1750–1806`。

**第三，是否主动合并不同客户端的可见标识。** 账号 `extra.codex_fingerprint_mode` 只有显式合法选项才生效，缺少系统管理的稳定种子时跳过。创建、修改、局部更新分别保护种子。见 `S/openai_codex_fingerprint.go:66–205,227–355`。

| 模式 | 安装标识 | 上游 session / thread | turn、window 与请求体 |
|---|---|---|---|
| 缺省、非法、`off` | 不额外收敛 | 保留前一步的隔离结果 | 不执行本层改写 |
| `device` | 账号稳定 | 不在此层合并 | 同步安装字段及已有嵌套元数据 |
| `session` | 同上 | session 账号稳定，thread 随原客户端会话区分，缺失时回到 session | 每轮新 turn 与开始时间，window 跟随 thread |
| `full` | 同上 | thread 与统一的 session 相同 | 不同会话失去该层 thread 区分，每轮仍有新 turn |

一组标识在同次尝试中计算一次，正文、嵌套轮次元数据和请求头共享。仅当捕获到原正文会话且 `prompt_cache_key` 与其完全相同，后两种模式才联动该缓存键。独立业务缓存键不满足此条件。重新选中关闭收敛的账号要清掉前次暂存。普通 HTTP、透传与 WebSocket 均有接入点，连接池也读取模式。见 `S/openai_codex_fingerprint.go:19–61,357–439,475–586`、`openai_gateway_passthrough.go:196,713–722`、`openai_ws_forwarder_payload.go:147–148`、`openai_ws_pool.go:2396–2402`。

### 2.2 出站头与版本

| 阶段 | sub2api | CPA |
|---|---|---|
| 基线 | 普通 Responses 和透传有独立白名单。语言、会话、来源、轮次等按名单取，透传另含 Accept。放行客户端超时头有独立开关 | Codex 执行器逐字段选取，部分字段保留多值。根据流式与否确定 Accept，单独处理上游账号信息 |
| 组合 | 保护轮次状态归属，构造目标协议的 Beta、来源、隔离会话和 compact 相关字段。按账号 UA、强制 CLI、账号隔离、可选收敛、Codex 身份统一的次序写入 | HTTP 常规路径先选 UA 和来源，再应用授权属性自定义头，最后检查是否强制覆盖 UA 和 Originator。专用 SIWC 分支应用自己的头后提前返回 |
| 最终统一 | Codex 通道在具备来源字段时才进入统一逻辑。默认将 UA、Originator、Version 一起确定。关闭强制统一仍会配对 UA 与来源，必要时回退并抬高过低版本 | 有配置且未禁用时写一对 UA 和来源。这里未像 S 一样联动重建 Version。关闭只跳过最后一层，前面设置的头仍在 |
| 例外 | 透传仍有白名单、账号隔离、UA 和会话处理。普通 API 也有账号覆写路径，需先判断目标是否使用 Codex 协议 | WS 额外管握手 Beta、session、多值字段。原生且禁用 cloaking 时另处理来访会话头。API Key 分支不读 OAuth 的 UA 默认值，仍须单独判断最终覆盖 |

证据为 `S/openai_gateway_service.go:75–108`、`openai_gateway_forward.go:1720–1827`、`openai_gateway_passthrough.go:625–735`、`openai_codex_identity.go:205–252`、`C/codex_executor_request.go:707–776,849–879`、`codex_websockets_request.go:120–195,344–348`。

- **S 版本来源。** 动态 `openai_codex_client_version` 优先于同步值，再回退内置版本。`openai_codex_user_agent` 提供外观字段，规范版本独立解析，自定义 UA 解析失败也保留已选版本。账号覆盖还受出口的版本重建约束。`gateway.force_codex_cli`、`gateway.disable_codex_identity_enforcement` 和 `gateway.openai_passthrough_allow_timeout_headers` 默认均为关。前两个方向相反，均独立于账号收敛模式。见 `S/setting_gateway_runtime.go:345–401,508–527`、`S/../config/config.go:1124–1152,2618–2623`。
- **C 开关优先级。** 可解析的授权属性优先，其次匹配的单条 `disable-codex-cloaking`，最后 `upstream.codex.disable-codex-cloaking`，默认 false。单条显式 false 有别于未设置。`oauth.providers.codex.header-defaults` 提供 OAuth 默认值。进入 API Key 视图时剔除仅限 OAuth 的覆盖。见 `C/codex_executor_request.go:849–879`、`C根/internal/config/config_v8.go:36,98–110`、`oauth_scope.go:9–27`。

### 2.3 正文、提示与工具

**S 的请求侧。** `S/openai_codex_transform.go:190–386,502–562,1350–1540,1786–1956` 区分 compact 与生成。常规 OAuth 转换约束存储和流式标志，清理不支持的参数，转换旧函数定义和选择方式，约束工具名、调用编号与引用。部分分支把 system 放入 developer，另一些提取到 instructions。缺指令才进入一般默认补全，模型和图像能力还会触发专用提示或工具裁剪。顶层参数保持相同不保证最终输入消息相同。

- **Messages 转 Codex 有独立模板。** `S/openai_gateway_messages.go:265–301` 要求保留工具编号并跳过通用默认指令，取已有指令或从输入抽取，连同原始、规范、计费、上游模型交给模板。`gateway.forced_codex_instructions_template_file` 启动时读入，缺省为空。非空渲染结果直接赋给 instructions，保留原指令取决于模板是否引用。不能按配置注释推定总是追加。见 `S/../config/config.go:2108–2115,2845`、`openai_codex_instructions_template.go:18–55`。
- **孤立结果清理。** Codex 请求无前序响应引用时扫描整组 input，依据调用编号和 item 引用保留配对项。无编号但具名的独立函数输出有例外，其余失配结果可能被移除。有前序响应引用时此清理跳过。见 `S/openai_gateway_forward.go:801–813`、`openai_responses_input_compat.go:9–75`。它不从别的请求取回原调用。
- **回包有两种不同变换。** 请求时记录的反向表用于还原名称，见 `S/openai_codex_tool_names.go:315–342`。另有针对特定客户端的工具词表和参数修正，例如把补丁工具改为编辑工具、规范工作目录和文件路径参数。普通 JSON、SSE 和 WS 皆存在调用点。词表改名无法证明新旧工具的参数意义相同。见 `S/openai_tool_corrector.go:15–41,78–134,161–306`、`openai_gateway_response_handling.go:715,1293`、`openai_ws_forwarder_v2.go:661`、`openai_ws_http_bridge.go:895`。

**C 的请求侧。** 原生识别影响缺省 instructions 的填充。非原生且缺失或为 null 时可补空串。Responses 转 Codex 还会规范内置工具及其选择项。无调用编号的结果先尝试与本次输入中先前未闭合的调用配对，剩余独立输出可降为用户消息，委派输出有专门判断。此行为和 S 的删除策略有不同的可见后果。见 `C/codex_executor_request.go:880–901`、`C根/internal/translator/codex/openai/responses/codex_openai-responses_request.go:27–98,405–445`、`internal/translator/common/responses.go:192–330`。

### 2.4 CPA 有三份用途不同的状态

| 状态 | 来源、边界和生命周期 | 对请求的影响 |
|---|---|---|
| Codex 提示缓存标识 | `C/codex_executor_request.go:245–287`。Claude 来源先找其提示缓存记录，再按源格式取显式缓存键、提供方会话、可用的会话头。Chat 另有调用身份级兜底 | 选择缓存路由线索，不证明请求引用了哪个工具结果 |
| 显式会话指令 | `C/helps/codex_session_instructions.go:20–25,59–158,246–361`。Responses 的 `client_metadata.cpa_session_instructions` 支持 `start`、`reuse`。要求有调用者作用域和无歧义会话。内存表 512 项、24 小时、单份 32 KiB，另有 KV 路径 | 首份基线先到先得。完整轮把基线放到首条 developer，当前指令相同则去重，变化部分保留。增量轮核对父响应、会话及基线摘要。缺失或不一致按分支报错，发送前还有最终结构检查 |
| WS 工具配对 | 下游连接从客户端请求标识、轮次元数据中的 session、会话头变体依次取键。调用与结果分两个内存表，每表每会话最多 256 项，TTL 30 分钟，最后一个引用释放时主动清理 | 在处理器需要重建历史的分支按 session 与 call ID 查对端。这里的键构造函数本身未加入租户、模型和上游账号维度，不能拿它充当资源归属证明 |

WS 细节见 `C根/sdk/api/handlers/openai/openai_responses_websocket_toolcall_repair.go:16–38,152–172,212–238,319–416,498–617` 与同目录 `openai_responses_websocket.go:678–679,811,1238–1246,1567–1596`。原生直通有分支，不能把下面的算法套用到所有 WS 帧。

1. 无会话键则只做本轮去重。可修复时先扫描当前批次，分别记下已有调用与输出。无法解析的负载保留原值。
2. 有前序响应引用时，带编号的单边项可保留给上游解析。无此引用时，缺调用就在输出前插入缓存调用，缺输出就在调用后补缓存结果。避免重复插入，最后去重。
3. 找不到对端可能删除单边项。无编号的具名独立函数结果例外保留。回退分支有本轮暂存，转发错误分支跳过提交。**风险**是两个不同对话复用客户端给出的同一标识，或静默补回已经过时的工具输出。仅靠 TTL 无法消除歧义。

## 3. Claude Messages

### 3.1 sub2api 的识别、请求体和头分支

`S/claude_code_validator.go:87–162,186–255,314–338` 对 UA、系统提示特征、客户端头、Beta、协议版本和结构化用户元数据做组合判断。计数、探测类请求有单独条件。识别结果及提取版本进入请求上下文，入口的可接受版本上下界另行检查，见 `S/../handler/gateway_handler.go:207–210,2418`。原生 Messages 转发层还可借已有用户元数据与归因块识别被代理的来访请求，避免重复重建前缀。这个后置判断不能追溯改变已执行的入口检查。

| 步骤 | 实际行为与边界 | S 锚点 |
|---|---|---|
| 决定是否模拟 | 主线对 OAuth 类账号且未识别为 Claude Code 的请求进入模拟分支。这里的 `IsOAuth` 包括 SetupToken。Chat、Responses 转 Messages 有独立调用点 | `account.go:275–276`、`gateway_forward.go:250–320`、`gateway_forward_as_chat_completions.go:130`、`gateway_forward_as_responses.go:130` |
| 重建 system | 开启提示注入才替换系统块。配置块构建失败尝试内置方案。符合条件的原始系统文本移到消息开头，配一轮用户与助手消息。已有特定前缀或相同文本会跳过搬移，指令角色可能改变 | `gateway_claude_oauth_body.go:717–751,819–884,913–997` |
| 规范正文 | 按条件补齐工具数组、用户元数据、采样、输出上限、思考相关上下文管理，清理不兼容的工具选择。关闭提示注入仍可执行这些步骤 | `gateway_claude_oauth_body.go:194–328,385–447` |
| 缓存与工具 | 消息断点重写有独立开关。工具别名变换与工具末项断点另行处理，反向表交给回包及流式还原。后续还有限制断点数量、TTL 顺序与压缩请求例外 | `gateway_forward.go:295–327`、`gateway_messages_cache.go:20–110`、`gateway_tool_rewrite.go:358–417`、`gateway_tool_rewrite_stream.go:44`、`gateway_claude_oauth_body.go:1079–1426` |
| 生成上游请求 | 解析设备与元数据，更新归因块。先算最终 Beta，包括策略过滤、允许的账号覆写和模型限制，再按可用 Beta 清理依赖字段。非模拟分支筛选来访头，模拟 OAuth 分支跳过这轮复制 | `gateway_upstream_request.go:99–169,198–223,627` |
| 最终写头 | 应用设备头、内容与协议默认值、OAuth 默认头、模拟专用头。重设 Beta，已有会话头按最终用户元数据对齐，执行允许的账号覆写后再做模型限制 | `gateway_upstream_request.go:224–265,1011`。计数构造器另见 `gateway_count_tokens.go:561–636` |

**头的大小写与覆盖。** `S/gateway_service.go:494` 定义入站白名单。`header_util.go:87–113` 为已知字段选择线上的名字写法，覆盖时删除规范形式和已知变体，追加与覆盖分开。无需据此推断 HTTP/2 仍保留大小写。账号 `header_override_enabled` 与 `header_overrides` 受平台及授权种类限制。在本文三个主平台中，Anthropic、OpenAI 的 API Key 账号可用，Claude OAuth 与原生 Gemini 不在这两个分支。覆写按大小写无关去重，受限变量可引用请求上下文。逐跳头、目标主机、长度、认证、压缩、部分会话与 WS 字段被封锁。见 `S/account_header_override.go:12–98,168–203,269`、`account_header_override_vars.go:195–286`。

### 3.2 sub2api 的状态与开关

设备、调用身份和用户会话是三组不同数据。

- **账号设备。** `S/identity_service.go:63–161,213–396` 过滤来访 UA 的格式、长度、第三方标记和明显异常的主版本。首见取合格字段与缺省值，命中时处理旧缓存污染、较新版本和版本下限。设备集合包含 UA、SDK 语言、包、系统、架构、运行时及其版本。Redis 按账号保存 7 天，正常命中超过 24 小时可懒续期。缓存更新失败仍可能使用当前内存结果。见 `S/../repository/identity_cache.go:15–17,51–74`。
- **用户元数据。** `S/identity_service.go:399–452` 解析旧格式及 JSON 格式的 `metadata.user_id`，取账号设备、上游账号标识及按账号隔离的原会话，按 UA 版本选输出格式。既有字段不可解析时常规改写保留原值。模拟分支另有缺失补全路径，见 `S/gateway_claude_oauth_body.go:329–383,448–533`。
- **会话掩码。** `S/identity_service.go:453–532` 在上述改写之后按账号复用一个短期 session，写入时续期 15 分钟。不同调用者可能因此共享可见标识。读取失败退回常规改写结果。关闭设备头统一不阻止获取设备对象，元数据改写是否执行还取决于透传开关、账号字段及实际请求。
- **版本与归因。** `S/setting_gateway_runtime.go:413–485` 按人工版本、同步版本、内置版本回退。模拟时同次请求复用已选默认 UA，其他分支可取账号设备 UA 或经清理的回退值。`S/gateway_billing_header.go:21–101` 只处理 system 数组中具有归因前缀的文本块，同步版本和已识别的版本指纹后缀，OAuth 还清理部分第三方入口声明。该字段虽名为 header，实际位于正文。

| 粒度 | 字段及缺省行为 | 约束与反例 |
|---|---|---|
| 动态全局 | `enable_fingerprint_unification` 开，`enable_metadata_passthrough` 关 | 两次决策。前者影响设备头应用，后者影响用户元数据补全和改写。两者均不能单独关闭整个模拟分支 |
| 动态全局 | `enable_claude_oauth_system_prompt_injection` 开，配 `claude_oauth_system_prompt`、`claude_oauth_system_prompt_blocks` | 文本、块布局和缓存标记分开。只关此项仍可改工具和采样 |
| 动态全局 | `rewrite_message_cache_control` 关，`enable_anthropic_cache_ttl_1h_injection` 关 | 前者针对消息断点，后者受 Anthropic OAuth / SetupToken 限制。两项关闭仍可能做数量和顺序约束 |
| 动态全局 | `enable_client_dateline_normalization` 开，`enable_cch_signing` 默认关且已废弃 | 日期受平台及授权限制。CCH 字段仍存取，普通与计数构造器均丢弃第三个返回值，不据旧注释认定仍在签名 |
| 动态全局 | `min_claude_code_version`、`max_claude_code_version` 管来访版本。`claude_code_client_version` 管出站，`claude_code_version_auto_sync_enabled` 与 `openai_codex_version_auto_sync_enabled` 初始化为开 | 自动同步提供候选，手工版本优先。运行时缓存与数据库读取失败的默认值会影响实际结果 |
| 账号 extra | `session_id_masking_enabled`、`enable_tls_fingerprint` 均缺省关 | 只对 Anthropic OAuth / SetupToken 账号生效。两个开关互不替代 |

默认值、故障回退与废弃证据见 `S/setting_parse.go:244–252,891–936`、`setting_gateway_runtime.go:867–1023`、`setting_update.go:828–830`、`account.go:2715–2752,2787–2800`、`domain_constants.go:692–695`、`gateway_upstream_request.go:99–135`、`gateway_count_tokens.go:561–587`。其中转发设置批量读取失败时，设备统一、系统注入和日期归一化仍按开处理。

### 3.3 CPA 的四层判断

| 层 | 触发和优先级 | 影响范围 |
|---|---|---|
| 原生识别 | `C/helps/claude_client_detection.go:70–89,168–198`。入口类别与强信号组合。普通请求看应用标记、UA 合理性、Beta 和用户元数据，计数放宽元数据要求，辅助请求有专用判断 | `C/claude_executor_cloaking.go:3453–3460` 还处理显式 never 时的形态识别和反向清理时取消确认 |
| 身份档案 | `C/claude_fingerprint_policy.go:64–119,142`。OAuth 走 CLI 档案，普通 API Key 缺省保留调用方档案。可由授权属性、元数据或匹配条目的 `fingerprint-profile` 选择 `claude-code-cli`，旧别名 `oauth-cli` 归一 | 分开给出是否使用 OAuth 风格 Beta、是否写 CLI 身份、是否合成身份、MCP 别名、诊断与取消能力。选档案不会改变真实授权种类。规范化与管理写入校验见 `C根/internal/config/claude_fingerprint_profile.go:13–44` |
| 正文策略 | `C/claude_executor_cloaking.go:3561–3663`。缺省 auto，全局 `disable-claude-cloak-mode` 改变默认，授权属性和解析出的单条 cloak 配置继续覆盖。确认的原生请求先返回，连 always 也跳过正文模拟 | auto 需要 CLI 档案或有效配置且来访未确认。非 CLI 档案显式 never 或 uncloak 可走反向清理。CLI 档案关掉正文模拟，档案本身仍可作用 |
| 设备与实际头 | `C/claude_executor_request.go:1502–1566,1796–1810,2020–2068`。默认按来访可信程度选默认或经验证的字段，显式 never 且确认原生另有保留分支。固定设备还需开启 `stabilize-device-profile` | 最终头依请求摘要和模型选择 Beta，配置先 strip 再 append。授权属性可覆盖部分头，第一方端点会再次写回已算出的 Beta。流式、计数、辅助请求及线程分支继续约束能力 |

设备固定默认关。开启后，确认原生请求才可能学习设备，其他请求使用默认档案。缓存区分授权身份与子客户端，候选经过版本和基线检查，本地有效记录按访问刷新 7 天，升级有比较条件。Home 模式有共享 KV 路径，要求解析设备的调用点会传回错误。见 `C/helps/claude_device_profile.go:28,132–137,230–247,405–447,485–552,714–761`。协议会话另由 `helps/claude_credential_identity.go:46–142` 解析，日期固定另取逻辑会话，不应把设备缓存命中当作会话延续。

**提示处理有语义差异。** `C/claude_executor_cloaking.go:1511–1600,3702–3848` 在模拟分支重建归因、身份与可选前缀。严格模式直接结束原系统块转发。常规模式依工具历史与策略把可转发块留在 system 或搬到第一条用户消息的提醒区。Advisor 分支与 `caller-system-as-reminder` 分支有优先次序。显式缓存模式改变断点处理，探测、辅助与子任务有专用逻辑。敏感词或模式替换会改变输入，不能在审计时归入纯头处理。

**工具续接有失败语义。** `C/claude_executor_tool_state.go:12–64,97–182` 的进程内表最多 1024 个索引，按上一条和当前消息标识关联反向别名。启用相应路径且 thread 续接省略工具列表时必须取回旧别名，未命中返回请求级 404。与 2.4 的补齐调用内容不同，此处取回的是名称映射。重启或淘汰后，不能用另一条线程的映射代替。

### 3.4 四类常被混称为「签名」的处理

| 对象 | sub2api | CPA |
|---|---|---|
| 协议版本与请求日期 | 协议版本头有默认值，来访 CLI 版本另由上下界限制 | 协议版本、SDK 版本、来访最低版本分开解析。协议版本日期不取会话的本地日期 |
| 正文中的日期句 | `S/../pkg/anthropicfp/dateline.go:55–108,147–196,261` 只统一匹配句的撇号和日期分隔符，保留年月日。范围是 system 字符串、文本块及消息文本中成对的系统提醒区。普通用户正文、工具入参和结果不扫描 | 模拟分支可在首个用户轮清理、重排或插入日期提醒。命中已固定日期时可跨午夜维持原值。既改变文本也改变缓存前缀 |
| 客户端计费归因与 CCH | 归因的版本后缀可能重算。CCH 开关可存取，当前主线无签名写入 | `C/claude_signing.go:299–314` 与 `claude_executor_execute.go:41,263–321` 表明生成主线的 OAuth、以及满足第一方端点条件的 CLI 档案仍有签名路径。不能从判断函数里出现的其他枚举推断每个执行器都接入 |
| 模型返回的推理元数据 | 影响后续重放与错误恢复，按映射后模型、账号类型和入口决定是否可修正 | 请求侧识别已签思考块及其模型绑定。另有兼容模型的重放缓存，按会话与模型范围分开。不能用客户端计费签名替代模型输出 |

**日期实际作用域。** S 的 `gateway_claude_oauth_body.go:1428–1448` 约束为 Anthropic OAuth / SetupToken，`gateway_forward.go:320` 在是否模拟的分支之外调用。此快照未见 Chat、Responses 转入或计数构造器调用同一日期归一化函数。C 的 `claude_executor_cloaking.go:2852–2886,3005–3018,3134–3155,3173–3220,3731–3798` 从授权时区、提供方时区、本地时区依次取有效值。可保留的既有固定日期优先，首次可从首条用户消息的特定日期提醒取值，再回退到候选本地日。辅助请求有独立分支。

C 的 `upstream.claude.session-date-pin-days` 在纯内存模式缺省 7 天，显式 0 退回较短的连续性记录，仍可能固定日期。启用本地或 Home KV 时独立会话日期持久保存，不按该天数过期。会话日期与当前授权的轮次连续性有不同的键，换号未必改日期。见 `C/helps/claude_diagnostics.go:107–117,178–187,253–284,395–501`、`C根/internal/config/config_types.go:187–199`、`config.example.yaml:607–613`。

**生成与计数的分歧。**

- C 的普通和流式生成依次处理翻译、推理、系统块、缓存、工具映射与身份，必要时调整归因块并预留签名位置。执行用户 payload 规则后再序列化、排列字段、按条件签名、只读验证及构造头。对照 `C/claude_executor_execute.go:65–145,222–345`、`claude_executor_stream.go:49,131,240–334`。生成路径的签名判断独立于正文 cloak 是否开启。
- `C/claude_executor_tokens.go:22–95,149–154,207–285` 区分第一方可用上游计数和本地计数。上游计数复用部分系统指令搬移、敏感词、缓存、工具与规则终结步骤，跳过完整生成模拟。S 计数有自己的设备、归因和 Beta 构造。不能用计数请求的字节快照代替生成快照。

**推理签名错误按入口处理。**

- `S/gateway_upstream_response.go:109–134` 先检查模型是否可修正。常规路径看总开关与 `thinking_signature_enabled`，API Key 路径另看 `apikey_signature_enabled` 与特征词。默认总开关、思考修正开，API Key 专项关，见 `settings_view.go:525–542`。主转发命中对应 400 后可先处理思考块，符合二次错误分类和时间预算时再处理工具敏感块。部分处理会把原块转成文本，改变角色含义。见 `gateway_forward.go:477–634`、`gateway_request.go:865–889,1406–1421`。
- `S/gateway_forward_as_chat_completions.go:176–195` 对已重放且可删除的思考块存在独立的一次重试路径，判断不依赖上述三个开关。全局关闭不能据此承诺所有入口都会原样返回错误。
- `C/claude_thinking_replay.go:22–55,122–144` 的该项缓存要求 Claude 来源、Claude API Key 类型和兼容模型，缺少会话则禁用。它与 CLI 身份无关。`claude_executor_execute.go:52–58,291,500` 负责读取、部分失败清理与成功写回，`claude_executor_request.go:427–527` 另行处理模型与已有思考块绑定。

## 4. Gemini、Vertex 与 Antigravity

### 4.1 sub2api

| 路径 | 请求构造与修正 | S 锚点 |
|---|---|---|
| 原生 Gemini | 先过滤空的内容块，再校验动作并解析目标模型。API Key 走 Gemini 公共接口，服务账号有 Vertex 分支。OAuth 有项目且非计数时走带项目、模型和内层请求的 CLI 通路并指定 UA。无项目时走另一条公共接口分支 | `gemini_messages_compat_service.go:1106–1268` |
| 生成与计数 | 带项目的 OAuth 非流生成可向上游请求流，再向下游聚合。原生计数将该 OAuth 分支导向 AI Studio，不复用项目包装 | 同文件 `1152–1165,1196–1265,2963–3014` |
| Claude 转 Gemini | 历史思考签名作为相邻 part 的临时关联，工具块自身有签名时优先，用后清理临时状态。缺失时有兼容占位策略 | 同文件 `534–699,3727,3875–3965` |
| 会话换号 | 原生处理器检测粘性账号改变，或带签名却找不到已有绑定。按本次映射模型决定是否在本次副本上清理，Claude 目标排除。另有非 Claude 函数调用缺签名的补位 | `../handler/gemini_v1beta_handler.go:659–677,769–770`、`gemini_native_signature_cleaner.go:12–79`、`gemini_messages_compat_service.go:1144–1146,3592–3631` |
| Antigravity 的 Gemini 动作 | 处理系统身份表述、缺失时前置默认提示，再清理字段、调和混合工具、补关联编号，按模型处理签名。特定 400 还要求开启签名修正、命中相应错误、正文带签名且非 Claude，才进入另一次清理重试 | `antigravity_gateway_gemini.go:128–154,238–267`、`antigravity_gateway_service.go:695–750` |

**全局提示开关的例外。** `enable_identity_patch` 缺省开，`identity_patch_prompt` 提供配置文本。通用选项构造会读设置，但 Claude 和部分兼容入口重新置为开，Gemini 原生分支直接执行自己的默认补丁函数。关闭全局开关不等价于所有路由停止注入。Antigravity 的 UA 版本另由后台合法值、环境默认、内置默认依次解析，独立于 Gemini CLI 使用的 UA。见 `S/setting_parse.go:808–813`、`antigravity_gateway_service.go:598–599`、`antigravity_gateway_claude.go:96`、`antigravity_gateway_compat.go:359`、`wire.go:835`、`setting_gateway_runtime.go:241–280`、`../pkg/antigravity/oauth.go:81–152`。

### 4.2 CPA

1. **原生 Gemini。** `C/gemini_executor.go:156–220,353–390,1179,1464–1470` 做协议翻译、图像参数与输出边界处理、签名整理、角色修正、条件式重放和最终 payload 规则。通用 Gemini 头助手调用授权属性覆写，未在这里统一成 Gemini CLI。Interactions 另补专属请求头与修订信息，见同文件 `890–903,983–996`。
2. **角色边界。** `C/helps/gemini_content_turns.go:8–49,84–140` 检测首轮为 model 或 assistant 时可前置空用户轮。尾部模型轮有补空用户轮逻辑，一般保留末尾函数响应，嵌套媒体存在例外。生成主线跳过对计数动作的尾轮补齐。即使没有「身份提示」开关，消息数组仍可能变化。
3. **签名来源。** `C/gemini_executor.go:1354–1381` 中 `allow_vertex_signatures` 先看授权属性，再看布尔元数据，缺省关。外部配置拼作 `allow-vertex-signatures`，见 `C根/config.example.yaml:739,799`。Vertex 执行器另用其目标策略，见 `gemini_vertex_executor.go:521–555`。`C根/internal/signature/gemini_sanitize.go:34–58,81–106,261–353` 依目标、块类型、是否首个函数调用选择保留、替换或移除，兼顾字段拼写规范。重放改变请求后还要再检查签名。某些兼容替换属于旧实现的容错，NextAPI 不接受占位签名作为归属证据。
4. **Antigravity。** `C/antigravity_executor_request.go:388–408,722–728,810–888,1328–1378,1860–1886` 先统一会话字段与包装，再按目标处理工具 schema 和重放。出站 UA 有授权级取值，缺失时可用配置的平台信息和内置逻辑。头处理包含项目归属、受限原生头、附加头与授权属性，`helps/antigravity_headers.go:32` 仅接收指定的请求理由和共享类型字段。回退与续接在同文件 `524,634` 有各自的规则终结点。

## 5. 横向机制与错判排查

### 5.1 配置粒度与最后写入者

| 观察点 | 生效方式 | 排查时应比较的两个阶段 |
|---|---|---|
| S 的 Anthropic Beta | `S/settings_view.go:545–584`、`gateway_upstream_request.go:781–842,883–915,963`。按全局或授权类别、特性、模型白名单和未命中回退动作，允许通过、过滤、阻断。规则过滤还要合并内置删除集合 | 入口请求的能力集合与最终出站集合。被删除能力若仍有依赖字段，会触发正文清理 |
| S 的特殊目标会话 | `S/openai_opencode_session.go:66–158`。转换前保留已验证的会话线索。满足目标条件时优先调用者头，再看原正文缓存键或用户元数据、已有覆写，缺失才使用临时标识 | 原协议会话来源与最终目标所需头。不要把该专用行为外推到所有上游 |
| C 的通用 OpenAI 兼容端点 | `C/openai_compat_executor.go:43–47,118–205` 优先使用已有或可取的 UA，再有兼容端点缺省值及自定义头。它与 Codex 的最终强制覆盖分属不同执行器 | 目标执行器与来访协议。相同 Responses 输入可以走不同出口 |
| C 的通用头覆写 | `C根/internal/util/header_helpers.go:46–84,147–224`。授权属性可用静态值、来访头取值和内部会话变量。特殊主机字段还会写到请求对象。提供方后续强制字段仍可覆盖 | 调用助手后的值与真正发送前的值。不能把「支持自定义头」推论成「管理员拥有最终写权限」 |
| C 的配置作用域 | `C根/internal/config/config_v8.go:36–63,98–110`、`oauth_scope.go:9–27`。区分共享 upstream、OAuth 专属配置与单条 API Key。API Key 使用剔除 OAuth 专属项的局部视图 | 配置文件层级和当前授权类型的有效视图，尤其注意未设置与显式 false |
| C 的 Claude 细粒度设置 | `C根/config.example.yaml:607–679,963–985,1032–1045`。提供方有 `cloak`、`header-defaults`，条目有档案、模式、严格处理、敏感词等。入口、系统前缀、缓存时间、诊断、时区和设备固定分别决策 | `C/claude_signing.go:653–697` 先取实际条目，再看 `claude_executor_cloaking.go:3561–3663` 如何与公共值合并。不能仅看示例默认值 |

### 5.2 CPA 的用户规则与发送边界

`C/helps/payload_helpers.go:183,277–315,606–755` 及 `C根/config.example.yaml:339–436` 支持由模型候选、源和目标协议、头与字段条件选规则。按以下顺序理解冲突。

1. default、default-raw 对缺失目标补值，同字段先写者优先。执行器还传入原始翻译视图，不能只看改写后的正文判断用户是否已提供字段。
2. override、override-raw 按顺序覆盖，后写者优先。
3. replace 按选定文本位置或路径替换。filter 最后移除字段。原始 JSON 类型与字符串值有区别。
4. 某些执行器追踪被规则触碰的路径，供后续结构检查或头协商使用。以普通、流式、WS、计数、回退各自的最终业务正文为单位核查。重复执行文本替换可能放大内容，签名后再改业务字段则使先前计算失去对应关系。

### 5.3 TLS 层

- S 的 `tls_fingerprint_profile_id` 为正时查指定模板，-1 走随机选择，启用但无法取得模板会回到内置档案。关闭时返回空选择。见 `S/tls_fingerprint_profile_service.go:137–197`、`../pkg/tlsfingerprint/dialer.go:20–60`、`../repository/http_upstream.go:246`、`gateway_forward_as_responses.go:159`。
- C 的 `helps/utls_client.go:339–394,491–531` 按实际目标站点选传输，Anthropic 有专用握手与头顺序，ChatGPT HTTPS 有另一条传输路径，其余回到一般传输。调用点包括 `claude_executor_execute.go:363`、`claude_executor_tokens.go:306`、`codex_executor_execute.go:356`。不能从同一个客户端构造函数推断所有目标都采用同一握手，也不能据 HTTP 路径推断 WS 拨号。
- 头、正文、传输的开关作用域不同。排查顺序应为入口与目标、授权类别、操作与传输、有效策略、正文变化、尝试绑定、最终头和响应还原。没有独立依据时，不把服务商拒绝归因给某个外观字段。

<a id="ports"></a>

## 6. NextAPI 的适配接口

普通下游应用继续提交现有请求。模板、身份与签名均由部署方在受限集成配置中决定。缺省无新模拟字段，保留原有 UA、授权方式、版本、Beta、计费与输出语义。新配置无需修改数据库。

### 6.1 从入口到一次尝试

| 落点 | 保证 |
|---|---|
| [HTTP 边界](../crates/nextapi/src/http/boundary.rs) 与 [Intent](../crates/providers/src/adaptation/intent.rs) | 单值拒绝重复，能力列表按特性解析，忽略 Connection 点名的扩展头。只接收版本、有限能力集合、会话摘要和传输信息。UA、来源声明、代理与认证不由此决定 |
| [路由](../crates/nextapi/src/http/inference/routing.rs)、[连接器](../crates/providers/src/connector.rs) | 先恢复有归属的历史，再按目标协议与冻结的模型策略规划。组合池的每个候选都须能表达原输入。预算与模型在认领前确定 |
| [规划与绑定](../crates/providers/src/adaptation/mod.rs) | `ClientAdaptation` 由 `Protocol` 静态实现。`plan` 从 RequestFacts 和 EffectivePolicy 得出 AdaptationPlan，`bind` 以本次 AttemptFacts 和冻结的正文生成 AttemptProfile。纯决策不接收授权材料或目的地址 |
| [凭据检查](../crates/nextapi/src/integrations.rs) 与 [中继](../crates/nextapi/src/http/inference/relay.rs) | 认领后重验授权，以用户、授权及修订、组、路由及修订、选中账号、授权根账号、代次和提供方派生隔离域。构造一次性出站请求，检查取消和期限后标记已发。绑定失败为未发送 |
| [计数](../crates/nextapi/src/http/inference/models.rs) | 与生成共用策略、历史与字段转换。远端计数从自己的已验证上下文绑定。本地估算使用准备后的计数正文并标记 estimated。计数不创建生成预扣 |
| [线协议](../crates/wire/src/adaptation.rs) 和 [响应](../crates/providers/src/transport.rs) | 工具声明与历史调用同步编码。按尝试交给 JSON、SSE 解码器做结构化逆映射。继续校验名称、编号、参数、顺序、用量与 EOF。丢弃尝试即释放状态 |
| [执行器](../crates/gateway/src/chat/execution.rs) | 只有首次明确拒绝、尚未输出且另有候选时按既有规则换号。重绑从原计划开始，不追加提示、不删历史。未知受理、断流、取消和本地失败不重放 |

### 6.2 配置与优先级

在 [集成文件](07-integrations.md) 顶层加入可选的 `client_adaptation`。以下片段只定义上限与一个示例模板，单独配置不会启用模拟。

```json
{
  "client_adaptation": {
    "revision": 1,
    "protocol_versions": ["v1", "2023-06-01", "v1beta"],
    "identities": ["codex", "claude_code", "gemini_cli"],
    "tls_profiles": {
      "desktop": {"cipher_suites": [4865, 4867, 4866], "groups": [29, 23], "tls13_only": true, "http2": true}
    }
  }
}
```

部署的 `protocol_versions`、`identities`、`beta_policy` 为可选上限。省略时使用实现支持范围，显式空集不允许相应选项。修订号为非负整数，默认 0，变更时由部署方递增。各提供方在 `oauth.<名称>.adaptation` 配置下表字段，只有 OpenAI、Claude、Gemini 可用。所有选项可省略。

| 字段 | 行为 |
|---|---|
| `protocol_version` | 默认 inherit。分别支持 OpenAI v1、Claude 2023-06-01、Gemini v1beta，必须匹配目标。版本与模拟客户端发行号独立 |
| `beta_policy` | inherit 或批准的特性数组。OpenAI 和 Claude 可配置，默认无新增特性。发送提供方与模型选定的集合，入站要求必须是其子集。至多 16 个，每个 1–64 字节，只含 ASCII 字母、数字、点、下划线和连字符。旧 `anthropic_beta` 不与新策略并用，原值仍用于原有授权检查 |
| `tool_mapping` | 默认 strict。仅对限制标识符的出口启用 reversible，将声明及调用名称中的连字符编码为下划线。碰撞在发送前拒绝。工具编号、参数、结果和文本不变 |
| `continuation`、`reasoning_metadata` | 仅 request_only、supported_only。未登记 verified_parent。原有本地加密历史仍须通过身份、期限、模型、协议和账号代次检查，不补造思考签名 |
| `identity`、`client_version` | 同时设置或同时省略。分别选 codex、claude_code、gemini_cli。客户端版本由部署方指定，以数字开头并符合上述受限字符集。无需下游伪造 UA 或提供设备号 |
| `fingerprint` | 仅 codex。支持 off、device、session、full，选择 codex 后默认 device |
| `normalize_dates` | 仅 Claude，默认 false。适用范围见下文 |
| `tls_profile` | 命名模板，必须存在。无引用时保留标准出口 |
| `signing` | 可选对象。包含受限标识 `key_id` 和由部署方注入的 `key`，后者为独立随机 32–64 字节的标准 Base64 编码。禁止复用授权或封存材料 |

`oauth.<名称>.models.<别名>.adaptation` 可配置 `operations` 和 `beta_policy`。操作须为原有操作的非空子集，Beta 可为空。越界、策略冲突、平台不匹配和未知字段在启动时失败。未批准的能力在认领前拒绝，不能通过下游请求扩大范围。旧配置中的账号头覆盖继续生效，显式身份档案对同名 UA 具有最终写入权。

### 6.3 N19 和 R15 的生效范围

**TLS 模板**。在 `tls_profiles` 集合按名称查阅、新增或替换模板。删除前解除引用。每次变更先用 `nextapi preflight` 检查候选配置，再按既有部署流程替换实例。最多 16 个模板。套件与密钥交换组使用有序、非空、无重复的 IANA 数字编号，只选当前 rustls 后端支持的安全项，必须含 TLS 1.3 套件。仅启用 TLS 1.3 时不接受 TLS 1.2 套件。默认两个布尔值均关闭。启用 http2 后 ALPN 优先 h2，仍可协商 HTTP/1.1。每个模板为直连和各指定代理分别建池。保持证书与域名校验、DNS 限制、禁自动重试、禁跳转和禁环境代理。无任意握手字节或自定义信任入口。

**OpenAI 与 Codex**。Chat、Responses、compact 与相应计数使用既有端点。下游 WS 复用 HTTP 出站。UA、Originator、Version 配对生成。off 仍隔离会话，device 增加稳定安装号。session 在隔离域中收敛会话，线程按原会话区分。full 让线程与会话一致。后两种模式按调用派生轮次。Responses 生成时头和 client_metadata 使用同一组值。可提交 `client_metadata.session_id` 和 `prompt_cache_key`。仅正文明确给出相同值时缓存键跟随会话，其余业务键独立派生并在本域稳定。不同授权、组、账号或代次不会共享这些值。

**Claude Messages**。模拟 CLI 时设置 UA、应用与运行环境头，生成正文中的 `metadata.user_id` 含与头一致的会话及设备标识。可将来访 `metadata.user_id` 作为不透明提示。三个会话头 `session_id`、`x-session-id`、`x-claude-code-session-id` 和正文提示必须无歧义，限 1–128 个不含逗号的可见 ASCII 字符。缺省以本次调用区分。日期规范化仅处理 system 中的英文日期句及消息文本中完整 system-reminder 标签对内的英文日期句。日期须为有效的 YYYY-MM-DD 或 YYYY/MM/DD，句首 Today 不能嵌在单词中。只统一撇号与日期分隔符，保留原年月日。普通文本、工具参数、结果、思考块不变。生成与计数使用相同的日期和工具转换。

**Gemini**。Gemini CLI 档案设置 UA、X-Goog-Api-Client 和每次请求的标识。兼容 Chat、可表达的 Responses 仍走兼容端点，拒绝兼容 Responses 输入计数。原生生成、流式和计数保留原生角色与文本顺序。带纯文本 systemInstruction 时计数使用含实际模型的 generateContentRequest。显式缓存引用不能同时提交系统指令。未提供跨平台签名补位或角色修补。

**请求签名**。仅对已约定的接收端启用。按 RFC 9530 对最终正文逐字节做 SHA-256 摘要，再按 RFC 9421 使用 HMAC-SHA256，标签为 client，依次覆盖方法、目标 URI、User-Agent 和 Content-Digest，附创建时间、尝试相关 nonce 与密钥编号。签后不重写正文。该契约与专有 CCH 及模型思考签名分开，不承诺通过第三方私有校验。

授权交换、刷新、探测、登录、目录、媒体、搜索及批处理不使用新身份和签名。已有授权检查仍会独立装配原有协议头。日志只记录有限决策信息，不记录原始头、提示、工具参数、签名、账号或会话标识。Q26 继续禁止跨对话补全工具与隐式注入。

<a id="checks"></a>

## 7. 可复核的测试与后续接入顺序

### 7.1 阅读参考实现时的反例

以下为参考仓库已有测试定位，本次仅静态核对。测试用来找反例，NextAPI 应自行构造输入和预期。

| 待证伪的判断 | 对照点 |
|---|---|
| S 透传且 off 后会话原样出站 | `S/openai_codex_fingerprint_test.go:895` 检查关闭后仍有隔离 |
| S 任何日期字符串都改 | `S/../pkg/anthropicfp/dateline_test.go:160,241` 检查提醒区和多个提醒区，结合实现检查区外不变 |
| C 设了 OAuth UA 仍无条件使用内置值 | `C/codex_oauth_cloaking_headers_issue9167_test.go:12` 对照 `codex_websockets_executor_test.go:1752` 的默认分支 |
| C 的 WS 修复缓存收到一帧就永久生效 | `C根/sdk/api/handlers/openai/openai_responses_websocket_replay_sanitize_test.go:126` 对照同目录 `openai_responses_websocket_test.go:7017` 的修复后去重 |
| C 所有 Claude 请求都重建同样的提示 | `C/claude_cloaked_date_pin_test.go:737` 与 `claude_prompt_cache_options_test.go:864` 分看续轮日期和计数断点 |
| Gemini 平行工具的签名处理完全相同 | `C根/internal/signature/gemini_sanitize_test.go:75,705` 分看首项和 Vertex 目标 |

### 7.2 NextAPI 契约样本

所有样本使用独立生成的非敏感输入与本地接收器。只比较有业务意义的字段、归属证明和事件顺序，绝不依赖参考服务在线运行。

| 编号 | 变量与操作 | 必须观察到的结果 |
|---|---|---|
| A01 | 旧配置分别请求 Chat、Responses、Messages、GeminiChat，普通和 SSE 成对验证 | 路径、业务字段、真实 UA、协议版本、现有 Beta、媒体协商、用量均与既有基线一致。未声明能力仍拒绝 |
| A02 | 同一输入更换 UA、大小写、重复头、来源声明及未获准的转发头 | 不改变账号资格、价格、模型、指令、工具和目标地址。相冲突的受支持单值拒绝，未授权字段不上行 |
| A03 | 必需 Beta 被禁、两个配置源冲突、向不支持的目标声明版本、未登记的策略值 | 分别在配置或规划阶段失败，零上游请求。已有单独的 Claude Beta 配置仍按原契约工作 |
| A04 | 同一组显式工具并行调用，结果逆序返回，名称编码发生碰撞 | 合法编号按关联还原，工具结果不串位，碰撞拒绝。SSE 分片与非流聚合得到同一调用序列 |
| A05 | 结果缺编号、重复编号、历史未闭合、前一请求恰有同名工具 | 不拼接、不补参、不转普通文本。保持 `Chat::valid_history` 的拒绝行为 |
| A06 | 相同会话提示分别由两个调用主体、两个组、两个账号代次提交 | 不共享内容、反向映射、缓存归属或前序响应。保留现有持久化历史的逐维错配、过期、撤销和缺记录拒绝 |
| A07 | 同一输入跨午夜或时区，包含日期、提醒样式文本、角色声明、工具字符串 | 缺省不改日期。显式启用后仅规范有效日期句的标点与分隔符。无系统前缀或合成对话 |
| A08 | 带来源的推理元数据面对不同的模型族、账号和协议方向 | 不支持的必需能力在发送前失败，不填占位、不跨账号重放，不将思考块或工具结果转成普通用户文本 |
| A09 | 计数与生成使用相同历史，覆盖并行工具、前缀和显式指令 | 交集字段等价。GeminiChat 不伪造原生计数，授权检查与探测不携带模型会话信息 |
| A10 | 首次明确拒绝后安全换号，另测已输出、未知受理、取消与本地绑定失败 | 合法换号只重建本次绑定，禁止重复注入或跨号沿用。其他分支无额外发送。校验既有结算及释放路径 |
| A11 | 请求中途配置变更、授权撤销、流被取消 | 策略快照不漂移，授权不能靠旧快照延长。释放尝试状态，日志与指标不含输入内容和身份值 |
| A12 | 来访声明传输偏好、重定向或代理意图，混用下游 WS 与上游 HTTP | 仍受原有出口策略约束。下游传输不授予未实现的上游协议，也不产生透传握手 |

### 7.3 接入顺序与复验入口

1. A01、A04、A05、A09 由 [旧配置回归](../tools/m1/inference.py) 与 wire 测试核对四类文本协议、计数、并行结果及流终态。
2. A02、A03、A07、A08 由 [策略测试](../crates/providers/src/adaptation/tests.rs)、[字段转换](../crates/wire/src/adaptation.rs) 和 [生产二进制回归](../tools/m1/adaptation.py) 核对配置、声明、日期、签名与不支持的组合。
3. A06、A10–A12 结合上述回环脚本、[历史归属与过期](../tools/m1/continuity.py)、[TLS 代理握手](../crates/providers/src/transport/tests.rs) 与 [重放条件](../crates/gateway/src/chat.rs) 核对归属、换号、撤销、流中断、连接和释放。配置为启动快照，滚动替换时各进程沿用各自快照。
4. [功能取舍](03-feature-matrix.md)、[协议承诺](04-technical-design.md#compat) 与[排程](06-gap-plan.md)同步记录 N19、R15 和 Q26。以上测试不使用生产凭据或参考仓库的运行实例。

按[集成复验步骤](07-integrations.md)安装依赖，设置 PG_BIN 和 REDIS_BIN 后在仓库根目录运行。P2 检查内嵌页面，最后一次构建须启用 embed-web。回环样本创建临时数据库与服务，签名和授权材料在运行时生成。

```sh
set -e
export PYTHONPATH="$PWD/tools/m0:$PWD/tools/m1"
cargo test --locked --workspace
python3 tools/m0/postgres.py
(cd web && bun run build)
cargo build --locked -p nextapi --features embed-web
for suite in integrations inference p2 adaptation continuity; do
  python3 "tools/m1/$suite.py"
done
```

<a id="p2-a-config"></a>

## 8. P2-A 平台、会话与搜索

### 8.1 配置与授权边界

先按[启动边界](07-integrations.md#启动边界)配置生产集成文件，数据库迁移到 0076。以下按[24 项复验清单](06-gap-plan.md#p2-a)接入，每种模式使用独立的 `oauth` 条目。下文 `{provider}` 指条目名，`platform` 指平台，`{group}` 指分组编号。

1. **登记模型。** 在条目的 `models` 中以公开别名为键，指定 `upstream` 和正整数 `context_tokens`。同一平台的不同条目不能复用一个别名。显式 `operations` 是该别名允许的全部操作，不能为空。普通文本默认使用平台支持的 `chat`、`responses`、`messages`。OpenCode 和 Antigravity 的默认选择见下表。搜索、缓存、交互、Gemini 原生生成和媒体都需显式开启，Antigravity 的模型族默认值除外。
2. **创建分组与账号。** 管理员依次 POST 到 `/api/v2/admin/groups` 和 `/api/v2/admin/accounts`，分组指定 `platform`、`models`、`member_ids` 和 `mixed`，账号通过 `group_ids` 加入组。账号平台须与实际承载该别名的平台一致。按下述授权方式绑定，探测通过后才能参与调度。
3. **配置价格和调用权限。** 向 `/api/v2/admin/prices` 按分组、别名和计价维度分别发布有效价格，见第 8.4 节。给组内成员签发调用授权。管理员 POST `/api/v2/admin/routes/preview` 核对价格与候选。成员 GET `/api/v2/capabilities`，传 `group_id` 和 `operation` 核对 `required_fields`、`limits` 与 `billable`。搜索与媒体按各自操作查询，文本模型目录不列出仅有这些能力的别名。

`resource_url` 用于授权核验，须支持 GET 并返回不含 `error` 字段的 JSON 对象。需要独立推理源时，运营方提供无查询串的根地址 `api_url`。目录与额度地址须与这两个配置源之一同源。公网仅接受 HTTPS，回环部署仅访问回环。请求端不能选择上游地址或附加认证头。模型映射、能力、分组、定价、账号授权与出口在调用时分别检查。

- 委托授权使用 `access_mode=oauth`，沿用[授权配置](07-integrations.md#授权)的 `POST /api/v2/oauth/{provider}/start` 账号用途、一次性回调、加密封存、刷新租约和撤销流程。Antigravity 必须使用委托授权并配置授权对应的 `project`。Grok 可用委托或直连。其余七个新增平台必须直连。
- 直连设置 `direct=true` 和账号 `access_mode=direct`，省略委托的授权、换码、客户端与范围字段。管理员向 `PUT /api/v2/admin/accounts/{id}/authorization` 提交 `provider` 和 `material`。材料含 `access_token` 与 RFC 3339 格式的 `expires_at`，剩余有效期须超过两分钟。Bedrock 另有 `aws_id` 和按需提供的 `aws_session`。通过该账号出口校验后才替换旧授权。直连刷新只重查有效性。Gemini 和 Claude 的直连分别使用各自原生认证头。
- 创建分组时须有对应基础平台的集成条目。普通组用 `mixed=false`，混合组用 `mixed=true` 和非空 `adapters`。映射键必须是本组的模型别名。Claude 分组可逐模型指定 `antigravity` 或 `bedrock`，Gemini 分组可指定 `antigravity`。每个别名只走一个确定的平台，复用原账号与容量。分组的 `display_upstream` 列表只改变文本或生成回复的模型展示。计价与响应模型核验仍按冻结的映射执行。见 F04、Q16、R27。

**目录与额度观察。** 管理员在 `/api/v2/admin/accounts/{id}` 下 POST `/health` 主动探测，POST `/refresh` 强制刷新，GET `/monitor` 查看结果。通过 `PUT /api/v2/admin/accounts/policy` 的 `seconds` 设置 60–600 秒探测间隔，未指定时按 600 秒安排，临近到期可提前。`models_url` 默认接收 GET，目录是 `data`、`models` 或 `modelSummaries` 数组，按 `id`、`name` 或 `modelId` 匹配上游模型。Antigravity 改用含 `project` 的 POST，按 `models` 对象的键匹配。带下一页标记的部分目录不能覆盖现有范围。先看 `proposed` 和 `sampled`，确认后将 `models` 和同次 `sampled` 提交到该账号的 `PUT /models`。实际生效范围见 `applied`。目录只提出已配置别名，不能自动开放新能力。

`quota_url` 使用已授权的 GET，可用于 OpenAI、Grok、Kimi、智谱、DeepSeek、MiniMax、Ollama Cloud 和 OpenCode。监控样本中的 `at`、`fresh`、`quota_source`、`quota_unit`、`quota_value`、`remaining_percent` 和 `resets_at` 一起读取。样本达到十分钟或复位时间后失效。多窗口取剩余比例最低的有效窗口，余额不折算成百分比。缺少接口、无授权、网页、缺少必需字段或无有效窗口时按未知处理。

<a id="p2-a-platforms"></a>

### 8.2 平台对照

| 矩阵项 | 平台和模式 | 推理与观察规则 |
| --- | --- | --- |
| F04、F28、Q16 | `antigravity` | 缺省按 `upstream` 的 `claude`、`gemini` 前缀分别选择 `messages`、`generateContent`。专属入口为 `/antigravity/models`，以及 `/antigravity` 下的 `/v1/models`、`/v1/messages`、`/v1/messages/count_tokens`、`/v1/usage` 和 `/v1beta/models` 的列举、详情、生成、流式生成及计数。只选本平台账号。函数结果按原调用 ID 关联，不补造思考签名。额外积分缺省关闭，仅模型配置 `allow_ai_credits` 后发送许可，记录到具体尝试。缺少上游消费证据时 `consumed` 保持空值。 |
| F05、F29、F31 | `grok` | Chat、Responses、Web、X 与媒体分别列入 `operations`。团队只保存摘要，同团队同模型共享限流冷却。远端窗口读取 `remaining`、`limit`、`reset_at`。媒体默认关闭，重新授权后须复核。账号策略和计量见第 8.4 节。 |
| F06、F32 | `kimi` 的 `payg`、`coding` | Chat、Responses、Messages。按量从 `data.available_balance` 读取人民币余额。Coding 使用 `/coding/v1`，从 `limits[].detail` 或 `usage` 读取 `limit`、`remaining` 与 `resetTime`。 |
| F07、F32 | `zhipu` 的 `payg`、`coding` | Chat 分别用 `/api/paas/v4`、`/api/coding/paas/v4`，Messages 用 `/api/anthropic/v1`。不提供 Responses。Coding 从 `data.limits` 的令牌和积分窗口读取 `percentage` 和 `nextResetTime`。按量余额未知。Coding 的 429 复位时间按 UTC+8 解析，最多向后 35 天。 |
| F08、F32 | `deepseek` | 按量 Chat、原生 `/responses`、Messages。Chat 可往返 `reasoning_content`，不能把它当成其他协议的签名块。按 `balance_infos` 中的 `currency` 取 `total_balance`，优先人民币、其次美元。 |
| F09、F32 | `minimax` 的 `payg`、`coding` | Chat、Responses、Messages。Coding 读取 `model_remains` 中 `model_name` 为 `general` 的当前周期和周窗口。按量余额未知。 |
| F10、F35 | `opencode_go` 的 `go`、`zen` | 分别使用 `/zen/go/v1`、`/zen/v1`。每个别名只允许一个操作。显式配置优先。默认 GPT、Grok、Muse Spark 走 Responses，Go 的 MiniMax、Zen 的 Claude 以及 Qwen 走 Messages，Zen 的 qwen3.8-max 和其余模型走 Chat。从 `usage`、`data` 或根对象读取 `rolling`、`session`、`weekly`、`monthly` 的 `used_percent` 或 `percent`，按已用比例换算。 |
| F14、F33 | `ollama_cloud` 的 `legacy`、`credits` | 按入站协议选 Chat、Messages 或无状态 Responses。拒绝续接、保留和压缩。旧制与 OpenCode 共用窗口读取规则，积分制读 `credits_remaining`。无价格不得推理。 |
| F16、R27 | `bedrock` | `region` 必填。控制面与推理域名不同时分别配置 `resource_url` 和 `api_url`。Messages 映射到部署方指定的模型或推理配置 ID。返回模型与该 ID 不同时显式配置 `response_model`。按实际请求体签名，事件流逐帧验证前导和整帧 CRC、消息类型、大小与结束边界，再交给 Messages 验证工具、终态和累计用量。 |

**只读对照范围。** Sub2API 的 `backend/internal/service/` 下核对了 `provider_profile.go`、`opencode_go.go`、`cn_provider_quota_service.go`、`cn_provider_balance_service.go`、`ratelimit_cn_zhipu_quota_reset.go`、`grok_team_rate_limit.go`、`grok_audio.go`、`bedrock_request.go`、`bedrock_signer.go`、`bedrock_stream.go` 和 `antigravity_credits_overages.go`。路由和搜索见 `server/routes/gateway.go`、`service/openai_alpha_search.go`、`handler/gateway_web_search.go` 和 `service/gateway_websearch_emulation.go`。CPA 对照 `sdk/api/handlers/gemini/interactions_handlers.go`、`sdk/cliproxy/auth/antigravity_request_ownership.go`、`antigravity_credits.go` 及第 4 节的执行器。CPA 区分模型与智能体、流与非流请求，NextAPI 本批只接入模型的非流式文本交互。

### 8.3 会话、缓存和搜索

#### Gemini（Q13、Q14）

- `interactions` 对应 `POST /v1beta/interactions`。提交 `model`、文本 `input` 和可选的 `system_instruction`，续接时将上次返回的本地 `id` 填入 `previous_interaction_id`。拒绝流式请求及 `store=false`。关联最多保留 30 天，上游可能提前失效。仅完成的文本结果按输入、输出和思考令牌之和核算，已缓存令牌包含在输入内。
- `cachedContents` 对应 `/v1beta/cachedContents`。POST 创建时提供 `model` 和纯文本 `contents`，可选 `displayName`、`systemInstruction`、`ttl`。TTL 用带 `s` 后缀的正整数秒，默认 3600 秒，最多 86400 秒。GET 列举使用 `pageSize`（1–100，默认 50）和上页的 `nextPageToken` 作为 `pageToken`。列表只读本地可见对象。
- 在返回的本地名称前加 `/v1beta/` 后可 GET、PATCH、DELETE。PATCH 只选 `ttl` 或 `expireTime`，指定 `updateMask` 时须与字段一致。生成请求另开 `generateContent`，`cachedContent` 填本地名称。远端名称加密保存。引用须匹配用户、授权及修订、分组、模型映射、原账号与授权代次。
- 按确认的令牌数乘创建 TTL 或新增存续秒数收费。读取、删除或缩短的最终存储用量为零，仍需通过预留检查。创建时以 `context_tokens` 估算最高令牌数，续期按已知令牌数计算。乘积超过 4,294,967,295 时拒绝预留。并发写以对象版本和调用编号互斥。结果不明时暂停使用，核对为拒绝后解除占用，人工确认收费但缺少可信远端到期信息时停用本地引用。

#### 搜索（Q17–20、R27）

| 操作 | 请求与成功条件 |
| --- | --- |
| `alpha_search` | OpenAI 的 `POST /alpha/search`、`/v1/alpha/search` 或 `/backend-api/codex/alpha/search`。传 `model` 和搜索内容。直连使用上游 `/v1/alpha/search`，委托使用 `/backend-api/codex/alpha/search`。须有非空文本输出或非空结果数组 |
| `web_search`、`x_search` | POST 到同名根路径或 `/v1` 下的同名路径，传 `model`、`query`（也接受 `input`）和可选 `max_results`（1–20，默认 5）。Web 支持 OpenAI 和 Grok，X 只允许 Grok 原生操作。独立查询从工具来源与引用中提取链接、去重并截取 |
| Responses 内的原生搜索 | `POST /v1/responses` 使用字符串 `input` 和仅含一个上述 Web 或 X 工具的 `tools`。不允许流式和保存，指定 `tool_choice` 时只能为 `required`。Web 可在 `include` 请求 `web_search_call.action.sources`。原生搜索要求响应与对应类型的工具调用均已完成，返回原生结果 |
| `proxy_search` | 在独立 Web 查询中显式传 `connector=true`。模型允许此操作、提供方配置连接器且调用分组获准时才可用。连接器收到查询和数量上限，使用单独授权。X 搜索和 Responses 原生工具均不走连接器 |

提供方条目的 `search` 是独立对象，字段为 `url`、`authorization`、`groups`（非空的正整数分组编号数组）和 `quota`（每组每周期的正整数上限）。授权内容由受限配置注入。健康检查 GET 同一地址，要求 JSON 对象的 `status` 为 `ok`。POST 查询返回 `results` 数组，条目为 HTTP(S) 地址或含 `url` 的对象。有效的空数组表示查询成功且没有结果。

管理员在 `/api/v2/admin/search/{provider}/{group}` 通过 GET 读取 `quota` 和 `used`，POST 发起健康检查，DELETE 携带 `Idempotency-Key` 重置该提供方在该分组的本地周期。运行、等待和待核对调用占用额度，`used` 只含当期成功调用。重置不改历史结算或上游额度。独立查询与对话工具分别记录，每次成功请求计一次，与链接数无关。

### 8.4 价格和 Grok 媒体（E13、F05、F31）

定价使用 `dimension` 和 `unit` 组合。`price.amount` 填以美元计的单价，`denominator` 使用正整数字符串。例如搜索按千次报价时填每千次金额，分母填 `1000`。同一别名可按不同维度分别定价。

| 模型操作 | dimension | unit | 结算依据 |
| --- | --- | --- | --- |
| 文本、`generateContent`、`interactions` | `total_tokens` | `token` | 可信终态的实际用量 |
| `cachedContents` | `cache_storage` | `token_second` | 第 8.3 节的存储增量 |
| 四种搜索操作 | `search_success` | `request` | 上游成功执行一次 |
| `images` | `images` | `image` | 已完成的图片。Grok 仅生成，允许接收 JPEG 并转为 PNG，OpenAI 输出和编辑上传仍限 PNG |
| `tts` | `speech` | `character` | `POST /v1/tts` 的 `text` 按 Unicode 字符计，最多 10000 个。另传 `model`、`voice_id`，可选 `language` |
| `stt` | `audio` | `millisecond` | `POST /v1/stt` 以 multipart 提交 `model`、`file` 和可选 `language`。以上游确认的时长向上取整 |
| `realtime` | `realtime_audio` | `millisecond` | WebSocket 连接 `/v1/realtime`，查询参数指定 `model`。每连接一个回合，收到完成终态后按 24 kHz 单声道 PCM16 双向合计字节数除以 48，向上取整一次 |
| `video` | `video` | `millisecond` | `POST /v1/videos/generations` 提交 `model`、`prompt` 和 1–15 秒的 `duration`。原账号轮询完成且有产物后按确认时长收费 |

Grok 媒体须同时满足模型操作、价格和账号 `media` 开关，仍受统一 120 秒调用期限约束。管理员 GET `/api/v2/admin/accounts/{id}/grok` 查看本地策略和用量，PUT 同一路径携带 `Idempotency-Key` 全量写入。`free_calls` 为空时不设本地上限，零表示没有可用次数。`team` 读取时仅返回是否配置，写回时提供实际团队标识。运行中和待核对的尝试占用名额，拒绝后释放。成功次数归属已确认的执行账号，含图片和人工核定的尝试。`reset=true` 重新开始本地统计。`quota_url` 观察远端窗口，两者独立。

以上为代码和配置契约。合并前仍需按平台执行有权模型、拒绝、授权撤销、断流、并发与计量核对，验收记录回填到[逐项清单](06-gap-plan.md#p2-a)。
