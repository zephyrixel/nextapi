# nextapi · 唯一组合根与发布入口

[施工顺序](../README.md) · 全阶段 · **直接依赖**　`core-types`、`inference`、`wire`、`access`、`ledger`、`pool`、`commerce`、`gateway`、`providers`、`payments`、`storage`。

## 装配顺序

| 入口 | 职责与约束 |
|---|---|
| `cli::run` | 解析命令。版本、发布检查与契约导出无需启动服务。维护命令只使用报表和清理能力 |
| `composition::run` | 读取配置，连接 `PgStorage` 与 `RedisWaitRoom`，检查安装状态。初始化交给 `bootstrap::initialize`，服务模式装配外部适配并绑定监听地址 |
| `composition::application` | 从同一组[五池](storage.md)分配存储能力，构造路由、推理、审核、后台任务与停机信号。返回路由状态和生命周期管理器 |
| `http::routes` | `Application` 只在组合根内可见。单项查询直接提取具体能力，多依赖用例通过 `FromRef` 取得具名子状态。HTTP 与 MCP 共用结构化结果，各自编码 |
| `invoke::Inference` | 使用 `gateway::Invoke` 编排推理。`routing::ModelRoutes` 为模型发现、预览和调用提供同一路由规则 |
| `lifecycle::Server::serve` | 启动维护与恢复、外部任务和刷新循环。停机先取消接流并排空 HTTP，再等待受管任务，最后停止恢复监督并查询待接管数 |

## 首次接线

1. 1A 先启用受控初始化、会话和用户、管理员投影。控制面统一请求编号、来源保护、授权与限速。静态资源按构建清单嵌入，只有页面导航能回退 SPA。
2. 1B 将仿真渠道接入 commerce，回调入口限体后走独立核验。1C 将 Chat 请求交给真实 PG 原子操作与仿真模型，返回用户用量和管理诊断。1D 接监督、SSE 与等待。handler 只转换 DTO、错误和取消信号。
3. 4A 通过同一授权用例装配 MCP 工具、站点、审计及运营。4B 按原实例开放 [回调](../api.md#callbacks)。命令行复用用例实现初始化、迁移、只读预览、核账和受控恢复入口。备份恢复由独立工具在隔离库执行。

## 验收

- 路由表测试普通 GET、升级、错误方法、安装完成后的写入口、未知 API 和缺失静态资源。用 [前端构建图](../frontend/quality.md) 验证嵌入版本、深链刷新和中英文资源。
- 组合根集成测试跨包依赖、OpenAPI 再生、仿真收款与双账号、终帧前关停、Redis 失联、数据库不可写、过期任务接管。失败时的就绪和受理矩阵见 [运行手册](../operations.md)。
- 启动日志、结构化错误、追踪、公开配置和导出只检查允许字段。进程退出前记录仍待核实的数量与最老年龄，不记录报文或授权材料。
