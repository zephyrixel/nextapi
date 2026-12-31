# nextapi · 唯一组合根与发布入口

[施工顺序](../README.md) · 全阶段 · **直接依赖**　`core-types`、`inference`、`wire`、`access`、`ledger`、`pool`、`commerce`、`gateway`、`providers`、`payments`、`storage`。

## 装配顺序

| 模块与设计签名 | 实现约束 |
|---|---|
| `config::load(source) → Result<Config, ConfigError>` | 校验用途隔离的出站策略、可信代理、公共地址、队列容量、时限、必需依赖和功能开关。生产与仿真装配互斥 |
| `bootstrap::initialize(config) → Result<InstallState, InitError>` | 初始化态互斥检查数据库、Redis 与迁移版本，创建首个管理员。重复启动不覆盖。完成后卸载写路由 |
| `cli::run` | 通过 `PgStorage::connect` 一次建池，将查询、写命令与迁移中的 PgStore 分别装配到 Application。创建 RedisWaitRoom 和按需对象客户端，分别注入模型与支付网络 |
| `http/control/state` | 通过 `FromRef` 提取查询和命令所需的能力。HTTP 与 MCP 共用组和账号视图，写入传入对应能力及各自的 `WriteRequest` |
| `routing::ModelRoutes` | 模型发现、预览和实际调用共用路由规则与渠道映射 |
| `http/federation/checks::Checks` | 手动、批量和后台探测共用出站查询、探测租约与停机信号。出站请求在领取事务结束后执行 |
| `http::routes(services) → Router`，`contract() → OpenApi` | 拆控制面、推理、MCP、身份回调、支付、健康和静态站点。各模块拿最小依赖，路由与 Rust DTO 同源生成契约 |
| `http::infer(request, context) → Response` | 限体、解析端点、取得主体，wire 解码后交 gateway。写端把事件编码为成品或流，回报交付进度。连接关闭只通知监督任务 |
| `workers::start(handles, budgets) → Supervisor`，`drain(deadline) → DrainReport` | 管理期限、续租、恢复、投影、通知与停止顺序，记录未交接责任。HTTP 取消不能中断已发生费用的收尾 |

## 首次接线

1. 1A 先启用受控初始化、会话和用户、管理员投影。控制面统一请求编号、来源保护、授权与限速。静态资源按构建清单嵌入，只有页面导航能回退 SPA。
2. 1B 将仿真渠道接入 commerce，回调入口限体后走独立核验。1C 将 Chat 请求交给真实 PG 原子操作与仿真模型，返回用户用量和管理诊断。1D 接监督、SSE 与等待。handler 只转换 DTO、错误和取消信号。
3. 4A 通过同一授权用例装配 MCP 工具、站点、审计及运营。4B 按原实例开放 [回调](../api.md#callbacks)。命令行复用用例实现初始化、迁移、只读预览、核账和受控恢复入口。备份恢复由独立工具在隔离库执行。

## 验收

- 路由表测试普通 GET、升级、错误方法、安装完成后的写入口、未知 API 和缺失静态资源。用 [前端构建图](../frontend/quality.md) 验证嵌入版本、深链刷新和中英文资源。
- 组合根集成测试跨包依赖、OpenAPI 再生、仿真收款与双账号、终帧前关停、Redis 失联、数据库不可写、过期任务接管。失败时的就绪和受理矩阵见 [运行手册](../operations.md)。
- 启动日志、结构化错误、追踪、公开配置和导出只检查允许字段。进程退出前记录仍待核实的数量与最老年龄，不记录报文或授权材料。
