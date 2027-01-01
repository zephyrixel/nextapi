# 工具投影基线

[T1–T37 的名称、路径与入参](mcp.jsonl) 取自 v0.2.33 的 ToolCatalog，保留嵌套结构、必填、取值范围、长度、枚举、额外属性限制。按名称匹配，T 号只用于核对文档次序。下表是 NextAPI 交付上限，具体实现见[工具目录](../../../crates/nextapi/src/http/mcp/tools.rs)。用户工具以本人为边界，管理工具再与授权组、动作和委托范围求交集。列表只增加分页游标与统计时点。金额始终含币种。

所有工具统一拒绝无效输入、未认证、越权、限流和依赖不可用。跨主体详情同不存在处理。写操作还要求明确写许可，拒绝过期版本、缺少前提或同号异载。错误沿用控制面 ErrorCode，表中另列代表性分支。响应与错误均不得带出上游材料、内部网络详情和未经裁剪的原始报文。

| 引用 | 允许可见的业务列 | 代表性错误 |
|---|---|---|
| T1 | 本人编号、显示名、状态 | unauthenticated |
| T2 | 平台、限额、已用、重置点 | forbidden |
| T3 | 组号、名称、倍率 | forbidden |
| T4 | 公开渠道名、模型、能力 | forbidden |
| T5 | 调用身份号、名称、状态、组号、到期点 | invalid_input |
| T6 | T5、额度、已用、授权范围 | not_found |
| T7 | T6、新建时本人一次领取结果 | conflict |
| T8 | T6、修订号 | revision_mismatch |
| T9 | 编号、撤销时点 | not_found |
| T10 | 调用号、模型、时点、用量、应付 | invalid_input |
| T11 | 时间桶、请求数、用量、应付 | invalid_input |
| T12 | 本人余额、请求数、费用趋势 | unavailable |
| T13 | 订阅号、组、状态、截止点 | forbidden |
| T14 | 窗口、已用、剩余、下次重置 | not_found |
| T15 | 请求量、成功率、费用、统计水位 | forbidden |
| T16 | 用户号、名称、状态、可见组 | forbidden |
| T17 | T16、配额、订阅摘要 | not_found |
| T18 | 用户号、更新状态、修订号 | revision_mismatch |
| T19 | 调整号、用户号、净调整、期末余额 | conflict |
| T20 | 组号、名称、平台、状态 | forbidden |
| T21 | T20、倍率、限额、修订号 | not_found |
| T22 | T21 | conflict |
| T23 | T21 | revision_mismatch |
| T24 | 组号、停用结果 | unsatisfied |
| T25 | 账号号、名称、平台、状态、可调度性 | forbidden |
| T26 | T25、授权组、并发上限、修订号 | not_found |
| T27 | T26 | revision_mismatch |
| T28 | 账号号、可调度状态、修订号 | unsatisfied |
| T29 | 账号号、恢复状态、操作号 | precondition_required |
| T30 | T10、范围内用户号、组号 | forbidden |
| T31 | T11、分组维度、水位 | invalid_input |
| T32 | T13、范围内用户号 | forbidden |
| T33 | T32、窗口、已用、修订号 | not_found |
| T34 | 订阅号、受益人、组号、生效区间 | conflict |
| T35 | 订阅号、新截止点、修订号 | revision_mismatch |
| T36 | 订阅号、撤销时点、状态 | unsatisfied |
| T37 | 时间范围、健康状态、延迟分位、失败数、水位 | forbidden |
