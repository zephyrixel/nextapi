# gateway · 调用、尝试与交付

[施工顺序](../README.md) · 1C、1D、2B、3B · **直接依赖**　`core-types`、`inference`、`access`、`pool`、`ledger`。

## 运行边界

在线路径由 `chat::execution::execute` 调用 `chat::Runtime`。`Plan::attempt` 把计划和可选的旧租约组成 `chat::Admit`。计时由适配层采集。只有已确认提交的 `Start::Granted` 带一次性 `Permit`，没有许可就不能进入上游转发。媒体入队只借用相同的准入命令。下表中的 `Runs` 是待 C8 处理的独立契约。

`meter::spec` 将 `inference::CallOperation` 映射到 `ledger::MeterSpec`。媒体通道在计量前区分语音会话和音频轮次，以及视频按分辨率、时长或生成 token 收费的情形。

`run(input: Input, sink: Sink, cancel: Cancel) → Outcome` 在已绑定主体、时钟、端口及总预算的执行器上运行。`Outcome` 分别给出调用号、交付状态和资金结果，不能用一个成功布尔值概括。`plan` 负责授权、审核、能力协商、报价、候选及利润，`attempt` 只管一次打开，`relay` 管交付，`meter` 管证据，`finish` 管收尾。数据库只接收所需事实摘要。

| 端口与签名 | 提交结果 |
|---|---|
| `Moderation::assess(scope, input, policy) → Verdict` | 放行、阻断、观察、不可判定。强制不可判定即拒绝。付费审核先登记独立内部费用责任 |
| `Runs::admit(cmd: Admission) → Result<Admitted, AdmitError>` | 新准入返回租约和一次 LaunchPermit，重复返回既有引用。忙碌仅给等待目标 |
| `Runs::begin_retry(cmd: Retry) → Result<RetryDecision, RetryError>` | `Started(LaunchPermit)` 或 `Waiting(WaitPlan)`。后者已提交旧尝试结束。唤醒用原调用、代次与预期下一序号重新申请 |
| `Runs::renew(owned: LeaseSet) → Result<Deadline, LeaseError>` | 按当下持有集合整组续期。换号等待只续用户槽，过期不能复活 |
| `Runs::finish(cmd: Finish) → Result<Receipt, FinishError>` | 结算、确认释放或转核对。重复同义返回原结果。Receipt 是调用收尾凭据，与 commerce 的收款事实分属各自命名空间 |
| `MediaJobs::handoff(cmd: AcceptedJob) → Result<JobRef, JobError>` | 持久化句柄、确认归属、交接预留并结束本次尝试。后续由任务负责 |
| `Sink::send(event: Event) → Result<WriteProgress, SinkError>` | 回报已写头、已写业务事件或已关闭。背压期间仍可取消与续租 |

### 准入与租约

- `Admission` 校验首次尝试与目标、报价与预留的资金来源，按容量编号排序去重。存储通过 `facts()` 只读访问。不限维度不申请槽，全不限时集合可空。
- `gateway::rpm` 定义分钟桶和计数规则。首次准入按用户、用户组、账号取桶，换号只取新账号桶。存储用同一数据库时点定位分钟，按作用域顺序锁行，和获准尝试一起提交。等待不计数。
- `LeaseSet::new` 校验容量唯一、代次一致、调用和尝试持有者无冲突。`committed` 复核调用、代次、尝试和期限，首次准入还要求获批容量与申请相符。会话归属、实际存活及续期资格仍由存储在锁内核验。

## 三个不可逆点

**发送。** Admission、Retry 的构造入口留在包内。提交实现借用命令写库，确认新事务成功后消费命令生成启动结果。`LaunchPermit` 私有字段、不可复制、不可从持久行反序列化，绑定调用、尝试、目标、代次和安全截止点。私有 `dispatch(permit, input)` 按值消耗后调用 `Connector::open` 一次。提交应答丢失只能查事实。恢复任务没有重新构造许可的路径。

**绑定。** `Delivery` 依次区分 `Unsent`、`HeadersOnly`、`Bound(AttemptId)`、`Ended`。交第一条业务事件给写端**之前**绑定，写失败也保留来源。头或注释心跳不绑定，首文字另记。写端串行接收同一来源，收尾时保存输出归属。进程在绑定后、落库前退出时，以已持久化的发送意图进入核对，即便库内输出来源为空也不能重试。换号要求客户端在场、时间充足、未绑定、操作可重放、强归属允许且受理证据为未送达或明确执行前拒绝。安全策略拦截禁止换号。最多一次，争槽失败单独计数。

**结账。** 每个尝试独立归并观察。累计值倒退、必需单位缺失、无法判断重复均转核对。可信增量按唯一序次去重，无序次只按该流顺序消费。终态映射为 ledger 的单位和完整标志，保留各次成本。可控成功帧或非流成品等事务 C 提交后再发送。输出已断开仍独立收尾，不能冲销已发生成本。

## 取消和测试

处理任务由 nextapi 监督。等待取消退票，准入竞速查提交结果，已获准但确定未发送走无责任收尾，发送后取消限时收集末端证据。写端堵塞不阻碍续租。Drop 仅触发本地信号，崩溃由持久期限接手。

用同一仿真脚本在准入前后、打开前后、头后、工具首帧、末段计量、提交前后逐点取消。检查外呼次数、活动尝试、来源、槽、预留和净账，并与 HTTP 状态逐项对照。对照 `handler/gateway_helper.go` 的心跳和释放语义。并发交错见 [A/B/C](../transactions.md)，异步接管见 [媒体](../media.md)。
