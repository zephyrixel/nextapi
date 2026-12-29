# commerce · 订单、到账与权益

[施工顺序](../README.md) · 1B、4B · **直接依赖**　`core-types`、`ledger`。

## 状态与所有权

`offer` 选择可售产品和有效实例，`order` 保存成交快照，`receipt` 认定收款，`fulfillment` 按权益项生成 ledger 计划，`refund` 管可退额与回收，`rail` 定义外部端口。支付渠道实现见 [payments](payments.md)。

| 事实 | 必要字段与推进条件 |
|---|---|
| `Order` | 本人、产品版本、实例与商户、币种最小单位整数 `Tender`、手续费、汇率、赠送、返利、期限和处置规则。待付可取消或过期，核实到账仍能进入已收款并标迟到 |
| `Receipt` | 原实例、渠道交易号、订单归属、金额、币种、确认来源和时间。通知和主动确认合并。重复交易归到另一订单或金额矛盾时隔离 |
| `Fulfillment` | 每单每权益项有唯一归属。本金、赠送、订阅、返利分别留发放结果。失败或领取失效只补缺项 |
| `Refund` | 独立操作号、原交易、申请与审批主体、申请额、冻结权益、原渠道结果及核对时点。未决占用可退额，失败才释放，成功转扣回 |

## 命令与事务交接

- `offer(product, buyer, limits, instances, at) → Result<OrderPlan, SaleError>` 核对最低最高、待付数量、日额度、取消频控、渠道剩余量与负载策略。充值活动不套用到套餐。`Orders::place(cmd) → Result<Placed, OrderError>` 复检限额后登记订单与外部意图，提交后才可请求渠道。
- `decide(order: &Order, fact: VerifiedFact) → Result<Effect, Conflict>` 返回重复、确认到账、迟到处置或核对。`Orders::confirm(cmd) → Result<Confirmation, OrderError>` 锁订单，核对原实例、商户、元数据、金额和币种，写收款与待办。容差仅用已声明的渠道币种规则。
- `Orders::fulfill(cmd) → Result<Fulfilled, FulfillError>` 锁单、核代次、检查退款，再对缺项调用 `ledger::grant`。权益、订单进度和审计原子提交。不同订单续同一组锁同一订阅根。邀请返利按来源、冻结期和封顶计算。
- `Orders::prepare_refund(cmd) → Result<RefundPlan, RefundError>` 验已退加未决加本次不超过原可退额，冻结可回收权益。`Orders::resolve_refund(cmd) → Result<RefundState, RefundError>` 按同一动作确认扣回或释放。未知只安排核实。未履约整单退款期间暂停发放，失败后再评估。

**部分退款。** 按原成交条款计算累计应收回量，减去已落实的回收量，末笔处理尾差。同单未决的回收份额也要占位。首版串行执行同单退款，前项未知时后项只收申请。已消耗的权益、不可拆分天数或缺失原成交证据转人工裁决。

## 验收

1B 用同一仿真交易并发通知、查单、履约重试，预期一个收款和一个本金项。4B 加取消后到账、错误实例、套餐下架后履约、两单续期、退款与履约竞速。三笔分退合计全退时各项累计扣回等于原可退量。转余额和线下提现争同一份返利只有一笔成功。旧 `service/payment_fulfillment.go`、`service/payment_refund.go` 的备注与兑换推断仅供 [迁移](../migration.md) 识别历史。
