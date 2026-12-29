# providers · 模型接入与网络

[施工顺序](../README.md) · 1C、1D、3A、3B · **直接依赖**　`core-types`、`inference`、`wire`。

## 一条连接器路径

| 模块 | 签名与边界 |
|---|---|
| `catalog` | `specs() → PlatformCatalog` 产出平台、接入方式、模型限制、协议、传输、计量约定、字段和探测能力。由 nextapi 装配时生成可见投影 |
| `auth` | `MaterialSource::resolve(reference, revision) → Result<Material, AuthFailure>`。按共享身份临用加载，短生命周期，禁止调试输出。刷新先认领，再到供应商交换，最后按原版本和代次提交 |
| `transport` | `connect(policy: &EndpointPolicy, request: Payload) → Result<ResponseSource, TransportFailure>`。目标、解析结果、代理、传输与重定向均受约束。池按目标、代理和策略隔离 |
| `connector` | 实现 `Connector::open(target: Target, input: Prepared) → Result<Exchange, Failure>`。单次编码、发送、解帧和归类。响应字段经 wire 筛选。没有内部换号、自动重发或收费 |
| `probe` | `observe(target, purpose, budget) → Result<Sample, ProbeError>`。连通性、配额、模型同步和成本观测各带用途、单位、采集时点与有效期。取不到返回未知 |

`MaterialSource` 和刷新认领由 nextapi 以受限适配连接持久操作。引用过期、共享身份停用或版本不符就停止打开。并发刷新者复用已提交的更新，旧请求不能覆盖新版本。没有可用的批准代理时拒绝，禁止擅自直连。供应商差异收在规格和小型私有模块中，使用标准授权库。

## 扩展次序

1. 1C 以可编排的本地 HTTP 仿真端跑通 Chat，1D 加延迟、拒绝、断线和慢流。写出后连接中断默认 `Unknown`，只有明确证据才归为执行前拒绝。内容安全拦截单列，不计账号故障。
2. 3A 用 Messages、Responses、Gemini 验证私有元数据、计量与工具。再加一个复用 Chat 的平台，改动仅限目录、差异映射与样本。按 [平台分组](../protocol.md#platforms) 逐项验证，接入模式独立开关。
3. 3B 加原生事件流、任务提交与确认、实时协议。长任务返回外部句柄，完成证据通过原账号读取。恢复流程只准查询已知操作。

## 契约测试

固定 `service/platform_catalog_test.go` 的目录一致性意图，逐平台核对协议默认值、授权模式、可见字段与计量。对照 `service/upstream_protocol_routing.go:32`，无可行方向显式拒绝。仿真服务器计数验证超时、拒绝重定向、代理失联均无第二次发送。并发刷新、刷新中撤销、旧代次完成、主体共享失效各测一次。新增平台不得改变 gateway、pool、ledger 的分支或前端字段框架。
