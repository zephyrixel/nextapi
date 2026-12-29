# payments · 收款渠道适配

[施工顺序](../README.md) · 1B、4B · **直接依赖**　`core-types`、`commerce`。

## 实现一个 PaymentRail

`commerce::PaymentRail` 定义下表语义。`payments` 按实例类型分派。每种渠道在自己的模块完成字段校验、标准 SDK 调用和应答渲染。网络客户端、原实例解析和用途隔离由 nextapi 注入。

| 设计签名 | 输出与约束 |
|---|---|
| `create(instance, order: ChargeRequest) → Result<CheckoutAction, RailError>` | 只用已登记交易的金额及渠道上下文。交付二维码、托管跳转、组件步骤或待确认状态 |
| `verify(instance, notice: BoundedNotice) → Result<NoticeEvidence, VerifyError>` | 按官方规则核验入口提供的有界原始材料、商户和事件类型。区分可确认事实与仍需原渠道核验的通知。验证后丢弃原文 |
| `query(instance, reference: ChargeRef) → Result<VerifiedFact, RailError>` | 返回已核实状态、交易归属、金额和币种。没有可靠结果时返回未决，禁止构造失败事实 |
| `refund(instance, request: RefundRequest) → Result<RefundFact, RailError>`，`query_refund(instance, action: RefundRef) → Result<RefundFact, RailError>` | 只认原实例和原退款号。超时后查原操作。渠道不支持查询时保留待核对 |
| `acknowledge(outcome: NoticeOutcome) → RailReply` | 根据持久接受、拒绝或需重试生成渠道要求的状态和响应。仅验签成功不能确认接收 |

## 逐渠道开通

| 模块 | 最小对照 | 必须拦住 |
|---|---|---|
| `simulated` | 1B 固定时间、金额、通知次序和可注入断线。本地仿真走完整订单端口 | 生产配置选择仿真或测试配置连接真实渠道 |
| `easypay` | GET 与 POST 合流，要求确认的成功通知需上游证实 | 非成功通知直接发放、商户不符、查单超时被当成确定失败 |
| `alipay` | 扫码与移动预下单映射成交订单，通知复核原实例 | 回跳导致发放、重复回调产生两笔交易 |
| `wxpay` | 分离原生码和 JSAPI，支付授权绑定应用、订单、商户 | 用普通登录归属代替支付授权，串用实例 |
| `stripe` | 托管与组件回跳复用状态读取，验证异步通知和退款 | 浏览器声称成功或关闭弹窗被当成渠道终态 |
| `airwallex` | 组件恢复、跨币种最小单位、原交易退款 | 以当前汇率覆盖成交汇率或换实例退款 |

## 验收

基于 `server/routes/payment.go:80–88` 和 `payment/provider/easypay_confirm_test.go` 独立构造验签结果、确认失败、异步乱序与重复样本。每个适配器跑同一组状态契约，再验渠道专属应答。模拟“渠道接受后断网”和“本地提交后应答丢失”，创建或退款发送次数保持一次。旧实例停接新单后仍须能核实存量。回调路由与错误分流见 [API](../api.md#callbacks)。
