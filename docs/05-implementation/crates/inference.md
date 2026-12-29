# inference · 推理语义与连接器契约

[施工顺序](../README.md) · 1C、1D、3A、3B · **直接依赖**　`core-types`。

## 数据从哪一侧进入

| 模块 | 值 | 责任 |
|---|---|---|
| `input` | `Input` 持有入站协议、公开模型、`Operation`、传输与受限扩展 | 生成使用有序消息和内容段。计数、向量、搜索、资源动作、媒体提交、实时轮次各有参数。不同操作用枚举分支隔离必填字段 |
| `content` | `Part` 区分文本、媒体引用、工具调用、工具结果及受源限制的元数据 | 工具关联用调用标识，流中另有选择、项目和块索引。参数片段完成后再校验完整结构。名称相同不合并 |
| `capability` | `Requirements`、`Capabilities`、`Bridge`、`Gap` | 必需语义与允许舍弃的展示项分列。能力精确到操作、入出方向、传输、接入方式、限制和计量覆盖 |
| `target` | `Target`、`Prepared` | 选定账号、共享容量、授权引用及版本、平台、接入方式、代理策略、出站协议和模型。Prepared 只带已校验的操作、转换方案与预算，保留原输入 |
| `event` | `Event`、`Exchange`、`Failure` | 业务元数据、分段增量、工具、计量、明确终态与失败分开。Exchange 区分有界事件源和已接受任务。Failure 只给受理证据、分类、安全提示与可选退避时间 |

## 接口

- `requirements(input: &Input) → Result<Requirements, InvalidInput>` 从内容推导工具关联、结构约束、续接、媒体与缓存要求。未知必需语义在此拒绝。
- `negotiate(need: &Requirements, offers: &Capabilities) → Result<Bridge, Gap>` 先匹配无损原生，再选已登记的方向。返回缺口含所需维度，不能以“支持文本”推断工具或状态支持。
- `prepare(input: &Input, target: &Target, bridge: Bridge) → Result<Prepared, Gap>` 对齐目标协议、尺寸和来源约束。调用方在准入前完成确定性检查。
- `Connector::open(target: Target, input: Prepared) → Result<Exchange, Failure>` 异步打开一次。`Acceptance` 只有 `NotSent`、`RejectedBeforeExecution`、`Accepted`、`Unknown`。是否可重试由 [gateway](gateway.md) 裁决。连接器以枚举或泛型注入，跨任务 future 满足 Send。

`MeterObservation` 必含维度、单位、数值、`Cumulative` 或 `Delta`、来源和可选可信序次。每次打开只归属本次尝试，由网关绑定尝试号。计量缺席与显式零分开。规格标明包含在总量中的缓存、推理或音频分量。领域不接收原始 HTTP 头、数据库行或价格。

## 交付与测试

1C 只启用 Chat 生成与完整终态，1D 增量和取消，3A 逐项加入 [方向表](../protocol.md)，3B 增加任务句柄和实时边界。先测需求提取，再用同一输入遍历能力集。删除一项必需能力后不得仍返回成功。原生私有元数据换源、同名并行工具失去编号、增量与累计混报、仅支持单次结果却请求实时轮次均有拒绝例。仿真事件源验证结束后不再产出事件。
