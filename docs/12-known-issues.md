# 已知工程问题

## 1. 调度约束建模（抽象泄漏 + 贫血模型 + 布尔开关爆炸 + 原始类型偏执）

现状：分组调度限制平铺在 `groups` 表列上（`oauth_only`、`antigravity_only`、`privacy_providers`），源自 sub2 表结构照搬，未按「约束」概念建模。

- 抽象泄漏：表列结构漏到 API 与前端，调用方被迫知道三个开关字段及传法，改建模全链路跟随。
- 贫血模型：`DispatchPolicy` 只是字段袋子，「候选是否合规」的判断散在各 SQL 查询手写，无单一执行点。
- 布尔开关爆炸：三种不同维度约束压成平铺列，新增约束 = 加列 + 改所有查询。
- 原始类型偏执：`privacy_providers: Option<Vec<String>>` 裸字符串名单，无提供方类型/外键校验，非法值可入库。

状态：待修复（2026-12-31 记录）。

## 2. 强 ID 类型未贯彻存储层（原始类型偏执 + 抽象泄漏）

现状：`core-types` 定义 16 种名义 ID（骨架期即有），但存储层签名收裸 `i64`（如 `earnings(user: i64)`、`load(group: i64)`、`account_limits(account: i64)`）。

- 类型保护在存储边界丢失：上层 `.get()` 拆包 210 处（SQL bind 合理拆包仅 56 处），存储层内部传错 ID 编译可过。
- 边界划错位置：拆包应只在 SQL bind 处，不应在存储层接口处。

状态：待修复（2026-12-31 记录）。

## 3. 存储层返回拼装 JSON（分层泄漏 + 类型逃逸）

现状：`storage/pg` 多个查询直接返回 `serde_json::Value`（如 `member_details`、`cost_report`、`subscription_summary`），非 JSONB 列透传，是查询结果在存储层拼成 JSON。

- 存储层干了表现层序列化职责，应返回领域结构体，由 API 层序列化。
- 类型在存储边界丢失，上层只能透传 `Value`，字段变更无编译检查。
- 协议边界（wire/providers/inference）使用 `Value` 合理，不在此列；控制层 notifications/overview 出参拼 `Value` 同类。

状态：待修复（2026-12-31 记录）。

## 4. 大文件职责偏重（上帝对象倾向）

现状：手写最大三文件 connector.rs 739 行（Model/Protocol/Provider/Request 四 impl 揉合）、inference.rs 709 行（入口+凭据+运行时+计时）、oauth.rs 706 行（24 函数单 impl，主题单一）。

- connector 职责多，协议/模型/请求未分离，后续加提供方会继续膨胀。
- inference 入口层偏厚，运行时与计时逻辑应下沉。
- oauth 健康，仅记录。

状态：待修复（2026-12-31 记录）。
