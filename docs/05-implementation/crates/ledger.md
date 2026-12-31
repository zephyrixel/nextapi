# ledger · 从报价到可重放流水

[施工顺序](../README.md) · 1B–1D、2A、2B、4B · **直接依赖**　`core-types`。

## 计算链

`MeterSpec` 固定调用的计量维度、持久化名称、单位和精度。报价、预留、预览与结算复用同一规范。时长由原始刻度直接向上取整到报价单位。总 token 的历史证据名保留为 `tokens`，其他证据沿用维度名。未知维度拒绝，单次成功搜索只能记一份。

| 模块与签名 | 输入约束 | 返回内容 |
|---|---|---|
| `pricing::quote(terms: &Terms, at: InstantUtc) → Result<Quote, PricingError>` | 请求、展示、渠道、上游、响应模型分列。定位指定价源，冻结规则、时区、档位、倍率、有效映射和上限 | 不可变 Quote，含资金来源、每个单位的分母、区间、适用依据及版本 |
| `cost::estimate(quote: &Quote, basis: &CostBasis) → Result<CostEstimate, CostError>` | 账号统计价格、成本倍率和同口径计量。价格未知单独表示 | 独立成本与安全缓冲，交给 gateway 计算可比利润。每个尝试单记 |
| `reserve(snapshot: &Entitlements, demand: Demand) → Result<HoldPlan, Limit>` | 锁后余额或订阅、调用身份、平台与账号硬窗口，预估上界和既有占用 | 新增占用与原窗口引用。补占只返回差量。多个限制必须同时满足 |
| `settle(quote: &Quote, meter: &Meter) → Result<PostingPlan, ReviewReason>` | 只接可信、单位明确的终态计量。按冻结的价源、真实产量和可信降档重算 | 按费用口径生成带符号的入账行、额度变化和舍入差。缺证据或硬封顶异常转核对 |
| `grant(source: GrantSource, benefit: Benefit) → Result<PostingPlan, GrantError>`，`reverse(original, action, share) → Result<PostingPlan, ReverseError>` | 每项本金、赠送、订阅、返利、兑换、调整都有来源，冲正引用原项 | 只追加新行，原授予保留。累计回收不超过原可回收量 |
| `LedgerStore::adjust(cmd: Adjustment) → Result<PostingReceipt, LedgerError>` | 独立动作、授权版本、原因、原事实和目标 | 调整与审计一起提交。准入、结算和履约由各自发起方定义原子端口 |

## 规则落地

注册、兑换、返利、调账、纠错操作在 `posting` 中各有独立编号类型。调账命令、权益来源和流水业务引用共用 `AdjustmentId`。版本、代次和计数仍使用整数。

1. 1C 用一个版本的输入、输出单价与余额。价格按组、渠道、目录、批准的内置项依次查找。显式免费有独立规则，缺价拒绝。2A 先查档位与半开区间，再应用替换项和有明确顺序的乘数。按响应名收费需预先封闭允许集合及各自上界。不可证实或越界转核对。
2. `Meter` 按维度标记单位和计价分母。缓存写入与读取、存储时长、图像规格、视频秒、搜索成功次数、语音字符与时长各自累计。网关先拆除已含分量，账本拒绝重复维度和错误单位。服务档位只能按已批准的可信降档降低收费。
3. 用有界十进制或整数比值计算，保留未量化输入的规范指纹。先汇总同口径，再按八位、半值远离零量化一次。余额和同口径配额复用相同结果。展示项之和与总额有差时单列舍入差。
4. `Funding` 选择钱包、订阅或显式仅记量。`WindowRef` 固定主体、维度、起点与代次。钱包和各硬窗口分别验可用，预留只增加占用。普通透支、硬封顶超额、计量不完整的处理见 [事务 C](../transactions.md#finish)。
5. `windows` 以配置时区求次日零点，期限不超过一个日历日只给一次日额。周、月从有效锚点按 7、30 个整日推进，到期截断。续期未到期则叠加，过期重建。撤销、恢复、重置保留旧窗口供迟到结算。

## 核账测试

- 输入正负 0.000078125 得正负 0.00007813。两项各 0.000000004 同口径合计后为 0.00000001。换号或排队跨峰不换客户条款。
- 可用 100、占 30、扣 18 后可用 82。补占不足停止扩大责任，已交付部分照原约核销。两请求争最后额度只准一个。删除调用身份不免除已有费用。
- 首用延迟、夏令时日切、恰好 30 日、最后不足整月、续期竞速、旧窗口迟到逐项比对。依据 `service/usage_billing.go`、`service/subscription_monthly_window_test.go`、`repository/usage_billing_repo_unit_test.go`。逐笔对账见 [验证计划](../verification.md)。
