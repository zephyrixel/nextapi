# wire · 边界编解码

[施工顺序](../README.md) · 1C、1D、3A · **直接依赖**　`core-types`、`inference`。

## 四次转换

| 调用者 | 设计签名 | 实现边界 |
|---|---|---|
| nextapi 入站 | `decode(head: RequestHead, body: BoundedBody) → Result<Input, DecodeError>` | 方法与路径已映射成端点。一次解析即检查重复关键字段、路径与正文模型冲突、深度与大小。媒体只接收已限量的部分及引用 |
| providers 出站 | `encode_request(target: &Target, input: &Prepared) → Result<Payload, EncodeError>` | 使用目标协议、已核准扩展和上游名编码。原生也检查路由、计费字段及可保留范围。授权和网络留给适配器 |
| providers 回读 | `Decoder::push(bytes) → Result<Events, DecodeError>`，`finish() → Result<Terminal, DecodeError>` | 每次尝试独占解析器，产出有界事件批或逐个拉取。结束检查残余字节与协议终态，终态只交付一次 |
| nextapi 下行 | `encode(plan: &ReplyPlan, event: &Event) → Result<Frames, EncodeError>`，`render_error(protocol, phase, fault) → ErrorReply` | 按入站协议还原事件或成品。写头前生成状态与安全错误，写头后仅允许协议错误帧或中断 |

`RequestHead`、`Payload`、`Frames` 是受限数据值。框架请求、套接字和定时器留在调用者。`ReplyPlan` 固定入站协议、展示名和允许的终止方式。`phase` 是写端可见的阶段，不能引入 gateway 的类型。

## 模块与增量实现

1. `chat/` 先让成品和 SSE 共享选择、工具、用量及结束判定。`sse/` 保留未完成字节与行状态，跨块识别回车换行，合并多行数据。注释只形成传输信号。超限在继续扩容前失败。
2. `responses/`、`messages/`、`gemini/` 各自维护合法事件序列与块索引。公共层只做解帧。`extensions/` 按来源、方向与字段声明保留、可略或拒绝。未知必需字段不落入通用透传。
3. `errors/` 将允许公开的分类映射到协议。`assemble/` 以成品预算折叠事件，保留多选项和工具关联。拼装成功仍由调用方检查计量及完成事务。

## 测试

以旧 `pkg/apicompat`、`handler/endpoint.go` 和 `service/gemini_messages_compat_service.go` 的行为为索引，独立编写输入、语义事件及期望帧。对每个合法样本做单块、逐字节、每个二分点和随机多分块，结果完全相同。补测坏 UTF-8、半个终帧、连续注释、参数越界、结束后业务事件、末段用量和工具索引错位。方向与终态见 [协议验收](../protocol.md)。
