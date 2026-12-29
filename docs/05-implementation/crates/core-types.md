# core-types · 稳定值与边界

[施工顺序](../README.md) · 0B、1A · **直接依赖**　无内部包。时间和十进制库留在私有实现。

## 表示与签名

| 模块 | 类型与入口 | 约束 |
|---|---|---|
| `id` | `CallId::try_from(i64) → Result<CallId, IdError>`，其余编号同构 | 每类独立私有新类型，值为正。区分 UserId、GrantId、GroupId、AccountId、CapacityId、CallId、AttemptId、SessionId、JobId、ItemId、OrderId、RefundId、SettlementId 和 SubscriptionId。各域独占的编号在本域用 `core_types::define_ids!` 声明 |
| `time` | `InstantUtc::from_micros(i64) → Result<InstantUtc, TimeError>`，`Period::new(start, end) → Result<Period, TimeError>`，`contains(at) → bool` | 持久时点只用 UTC 微秒，拒绝超范围和空区间。开始包含，结束排除。时区、日历日与窗口由规则所有者解释 |
| `money` | `Currency::parse(code) → Result<Currency, UnitError>`，`Amount::from_atoms(currency, i128) → Result<Amount, RangeError>` | 账本粒度为十的负八次方，缩放到八位小数后的整数绝对值最多 28 位。币种按三位大写字母校验格式，支持范围由配置收窄 |
| `money` | `Amount::parse_exact(currency, decimal) → Result<Amount, AmountError>`，`checked_add(rhs)`、`checked_sub(rhs) → Result<Amount, AmountError>` | 超精度的非零尾数拒绝，零统一表示。运算先验币种，再验结果上限。金额允许为负，占用非负由 ledger 保证 |

## 先固定跨层往返

- 编号由数据库或受控分配器产生。管理 DTO 使用十进制字符串，外部公开资源号由所在领域单独映射。旧编号保留在迁移映射里。禁止通过不同编号间的隐式转换完成关联。
- `InstantUtc` 负责持久比较。流程超时由执行器的单调计时处理，数据库租约以数据库时点裁决。纯函数收显式时点，避免在计算中重复取时。
- `Amount` 只容纳量化结果。高精度单价和分母留给 [ledger](ledger.md)，渠道最小单位整数留给 [commerce](commerce.md)。SQL 映射及 API 格式化分别在 storage 与 nextapi。公开值不携带数据库派生、框架响应或全局错误。

## 验收

1. 编译失败用例把账号编号交给只接收用户编号的函数。边界值覆盖零、负数、最大合法值和超过 JavaScript 安全整数的编号。
2. 生成相邻区间，边界点只落入后一段。UTC 同一时刻的不同偏移输入经 DTO 转换后相等。非法时间和微秒精度损失不得静默截断。
3. 生成合法正负金额，经十进制字符串及真实 `numeric(28,8)` 往返原子数相等。另测异币加法、上限加一、负零与需舍入的原始单价被拒。数据库往返放组合根集成测试。
