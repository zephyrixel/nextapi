# 推理协议 · 从入口到可发布组合

[总计划](README.md) · [语义](crates/inference.md) · [编解码](crates/wire.md) · [媒体与实时](media.md)

每个验收单位由 **03 编号、入站操作、出站协议、传输、能力组合、平台与接入方式** 确定。绑定成功、拒绝、终态、计量四类期望。1C 只开仿真 Chat 成品，1D 加 SSE，3A 逐方向放行，3B 单独放行有状态操作。平台上线不自动扩大协议范围。

## 注册表

入口按方法、静态路径、参数路径、升级类型确定操作。拒绝未知后缀。只解码一次，路径、正文、多段表单与实时会话中互相冲突的关键字段返回参数错误。`server/routes/gateway.go` 为旧注册对照，G 编号沿用 [03](../03-feature-matrix.md#area-3)。

| 入口 | 映射与附加检查 |
|---|---|
| G222–254 | POST `/v1/chat/completions`、`/v1/messages`、`/v1/responses` 映射生成。POST `/v1/messages/count_tokens` 区分精确计数与估计。子操作仅 POST `/v1/responses/compact`、`/v1/responses/input_tokens`。GET `/v1/responses` 仅允许 WS 升级 |
| G215、234–237、257 | GET `/v1/models`、单模型与 POST `/v1/embeddings` 共享可见范围。向量维度、输入顺序、计量独立。GET `/v1/usage`、`/v1/sub2api/billing` 是自查动作 |
| G355–376 | `/v1beta/models` 与单模型用 GET。POST 模型动作只认 generateContent、streamGenerateContent、countTokens。POST `/v1beta/interactions` 验会话归属。`/v1beta/cachedContents` 支持创建、列表和单项读改删，各自验权 |
| G226、249、336、344 | `/v1` 下 POST `/systemone` 只接非流。`/alpha/search`、`/web_search`、`/x_search` 分别建操作和成功标准，工具内搜索另记，来源保留 |
| G393–494 | 根路径逐个登记已存在的方法，例如 `/chat/completions`、`/messages/count_tokens`、`/responses`、`/models`。不能自动为每个版本路径去掉前缀。别名走相同限体、授权、用量与错误路径 |
| G404–415 | `/backend-api/codex` 下静态 GET `/models`、GET/POST `/responses` 及已列子操作、POST `/alpha/search`、POST `/realtime/calls`。最后才匹配 GET `/{call_id}` 侧通道并验已有会话。模型清单另验版本、固定项、退役与缓存校验 |
| G504–537 | GET `/antigravity/models`。`/antigravity/v1` 只映射 Messages、计数、模型列表与用量，`/antigravity/v1beta` 映射模型列表、详情和原生动作。专属前缀沿用公共选路 |

## 方向与事件

| 客户端入站 | Chat 上游 | Responses 上游 | Messages 上游 | Gemini 原生上游 |
|---|---|---|---|---|
| Chat | 原生 | 桥接 | 桥接 | 桥接 |
| Responses | 桥接 | 原生 | 桥接 | 桥接 |
| Messages | 桥接 | 桥接 | 原生 | 桥接 |
| Gemini 原生 | 关闭 | 关闭 | 关闭 | 原生 |

四条原生、九条桥接、三条关闭分别生成用例。桥接只承诺通过样本的文本、流及工具子集，回程编码不授予反向请求能力。先协商指令次序、角色与内容段、工具编号和并行索引、结构化约束、结束原因和计量，再处理有来源限制的思考信息、工具命名空间、缓存时长、媒体和续接。缺一项必需语义便在出站前拒绝。仅清单中纯展示项可略，不补写用户指令。

| 解析器 | 保留与绑定 | 终态断言 |
|---|---|---|
| Chat | 每个选择独立，角色或工具增量即绑定。参数按选择和工具索引拼接 | 结束原因、末段用量和 `[DONE]` 分开处理。重复终止不再下发 |
| Responses | 创建、输出项、内容段、增量使用原项目与序次 | 完成、失败、不完整各自闭合。失败与不完整不补成功 |
| Messages | 消息开始、块开始、增量、块关闭、消息增量、消息结束。按块索引组装工具 | 流内错误和内容拦截独立，缺块结束或关联错位拒绝 |
| Gemini | 按候选、部分和函数保留多段结构 | 由动作、完成原因和可信用量判定。两个同名并行调用若无法恢复结果关系则预先拒绝 |

**传输与计量。** 增量读取 UTF-8、跨块换行、空行和多行数据。注释心跳只推进写头状态，首业务事件与首文字分开打点。每流实验上限为 32 个待写事件且合计 256 KiB，单事件另限，全局预算另计。满则停读，写超时取消，续租独立。非流成品限量组装且不插入保活。媒体另设分片预算。累计 40、65、65 取 65，倒退转异常，增量按可信序次去重，缺用量不能当零。

**错误样本。** 头前缺能力，Chat 返回 400 参数错误，Messages 返回请求错误，Gemini 返回无效参数状态。容量、依赖与超时分别分类。已写头只发允许的错误或断开，已交付业务事件后禁止换源。对同一合法样本做全分割点、随机分块和慢读，再注入半帧、重复末帧、工具错序和发送后断线，核对输出来源、终态和 [结算](transactions.md#finish)。

<a id="platforms"></a>
## 接入批次与样本来源

| 范围 | 先验证的差异 |
|---|---|
| F01–F05 | Anthropic 缓存与内容拦截，OpenAI 目录与状态，Gemini 原生与 Vertex，Antigravity 双协议与额外积分，Grok 团队限额、媒体资格和搜索 |
| F06–F10 | Kimi、智谱、DeepSeek、MiniMax、OpenCode 分别验证按量与计划差异、复位、思考字段、按模型选协议。选一个复用 Chat 的接入验证扩展成本 |
| F11–F14 | TypeSafe / Jev 的 System One，Command Code 多协议，Cline 独立冷却，Ollama Cloud 非状态能力与缺价拒绝 |
| F15–F37 | 自定义出站、标准授权、服务身份、Bedrock 事件流和授权刷新分别验收。Composite 只选路。被删授权方式和客户端模拟不得通过旧别名回流 |

对照 `server/routes/gateway_test.go` 的子路径拒绝、`server/routes/gateway_codex_models_test.go` 的目录分派、`service/upstream_protocol_routing.go` 的选路与 `pkg/apicompat` 的转换场景。独立编写夹具。每项发布清单记录方向、已测字段、限制和替代入口。退役按 [迁移清单](migration.md) 逐消费者关闭。
