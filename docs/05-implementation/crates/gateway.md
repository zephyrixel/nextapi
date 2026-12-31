# gateway · 调用、尝试与交付

[施工顺序](../README.md) · 1C、1D、2B、3B · **直接依赖**　`core-types`、`inference`、`access`、`pool`、`ledger`。

## 运行边界

[`Invoke`](../../../crates/gateway/src/invoke.rs) 接收已认证主体、历史引用、亲和信息和回合标识，通过 [Planner](../../../crates/gateway/src/invoke/planning.rs) 读取已解析请求、目录和路由。选定历史账号后才恢复对应上游的上下文。计数复用同一选择过程。显式多路由逐个准备候选请求，按最大上限预留。

`chat::Runtime` 提供准入、结算和交付端口。每次尝试通过 `Plan::attempt` 保留原报价和可选旧租约。只有已确认提交的 `Start::Granted` 携带一次性 `Permit`。排队唤醒只触发复查。计时、取消和协议编解码由 [nextapi 适配器](../../../crates/nextapi/src/invoke.rs) 处理。

`meter::spec` 将 `inference::CallOperation` 映射到 `ledger::MeterSpec`。媒体通道在计量前区分语音会话和音频轮次，以及视频按分辨率、时长或生成 token 收费的情形。

| 端口与签名 | 提交结果 |
|---|---|
| `moderation::Policy` | 按调用主体、组、豁免、抽样和模式决定是否检测。同步与后台共用阈值和关键词判定。ModerationDecision 区分允许、阻断、观察、待复核和未知，检测器故障保留错误事实 |
| `Invoke::run(request, runtime, relay)` | 生成计划，逐次准入。流式首帧前绑定，终帧结算后交付 |
| `MediaJobs` | 编排图片入队、领取、批次和视频轮询、完成、取消与到期。首次交接固定远端号，视频校验领取代次，批次校验领取期限。结果与调用同事务结算，发送结果未知转复核 |
| [`invoke::relay::forward`](../../../crates/gateway/src/invoke/relay.rs) | 首次数据写出前绑定来源，检查终帧计量。分段输出先扩额再拉取，扩额未确认时保留最后一段完整用量 |

### 准入与租约

- [准入循环](../../../crates/gateway/src/chat/execution.rs) 在容量满时先登记，再复查。等待期间由适配器处理旧租约续期、超时和取消。换号和收尾提交后再唤醒等待者。
- `gateway::rpm` 定义分钟桶和计数规则。首次准入按用户、用户组、账号取桶，换号只取新账号桶。存储用同一数据库时点定位分钟，按作用域顺序锁行，和获准尝试一起提交。等待不计数。

## 发送、绑定和结算

- 只有上游明确拒绝执行、尚未绑定输出、仍有候选且拒绝原因允许重试时，才从第一次尝试换号。提交未知、上游结果未知或已绑定的输出都不能触发重发。
- 流式输出通过 `PgOutputBinding` 绑定。非流式结果由 `PgSettlement::finish_native` 在同一事务绑定、入账并保存历史及原生对象。已绑定但缺少完整证据的调用转复核。
- 结算提交未确认时，`Invoke` 用同一租约和证据重放一次收尾。确认提交后，适配器并行处理终帧和唤醒。终帧进入交付队列后再记录交付确认。

## 取消和测试

`nextapi` 监督每次调用。等待取消会退票，已获准但确定未发送的尝试按未发送收尾。客户端断开不会取消结算。

[无 HTTP 用例测试](../../../crates/nextapi/src/invoke/relay/tests.rs) 使用隔离 PostgreSQL、Redis 和进程内供应商，验证拒绝换号、单笔扣款、断流复核和交付确认。并发交错见 [A/B/C](../transactions.md)，异步接管见 [媒体](../media.md)。
