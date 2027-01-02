# 离线交付与版本核对

在有构建工具的机器上按[集成说明](../docs/07-integrations.md)在 `web/` 运行 `bun run generate --check` 和 `bun run build`，再从仓库根目录运行 `cargo build --locked --release -p nextapi --features embed-web`。契约由 `nextapi export-contract` 导出，`embed-web` 由 `nextapi` 转发给 [api 构建脚本](../crates/api/build.rs)，将 `web/dist` 嵌入二进制。交付与目标系统同架构的 Linux 可执行文件、安装脚本和发布系统出具的校验信息。配置、数据库和备份留在部署端。执行前先在发布系统核对来源和完整性。

## 二进制

在非特权账号下，将已核验的构件安装到尚不存在的版本目录。下列命令从发布包根目录执行，`release_dir` 由发布系统提供。

```sh
deploy/install ./nextapi "$release_dir"
"$release_dir/nextapi" version
"$release_dir/nextapi" preflight
```

`version` 离线返回包版本、内嵌的最高迁移版本和 Web 构建标记。带控制台的部署应检查 `embedded_web` 为真。先由部署系统注入[运行配置](../docs/07-integrations.md)，再执行 `preflight`。检查结果为 `empty` 时按首次安装流程执行 `init`。出现 `init required` 时先备份并验证恢复，再用选定版本运行迁移。只有 `initialized` 可进入启动流程。

只有 `init` 执行迁移。首次安装时，从标准输入传入非空的本地用户 JSON 数组，包含尾随空白在内最多 32 KiB。每项提供 `name` 和 `password`，兼容可选的 `terms_revision` 字段。用户名长 1–96 字节，只允许 ASCII 字母、数字、点、下划线和连字符，不能以 `external-` 开头。密码长 12–256 字节。首项成为管理员。已初始化时无需再次提供输入。并发初始化由数据库独占锁串行化。离线命令 `version` 和 `export-contract` 均无需部署配置。

维护命令只连接部署数据库，先检查安装状态，再解释操作数。`profit-preview GROUP` 读取组成本报告。`cleanup-ingress` 只统计过期桶，显式加 `--apply` 才执行清理。

使用系统服务管理器以非特权账号执行该版本的 `nextapi serve`。用 `GET /health/ready` 确认依赖可用后切换流量。版本选择由发布系统维护。回退前用候选旧版对目标库执行相同的预检。遇到 `incompatible schema` 停止切换。保留当前版本，或在独立库恢复匹配版本的备份并完成核账。禁止删除迁移记录强行启动。

收到 SIGTERM 或 SIGINT 后，进程停止接收请求和领取新任务。HTTP 最多排空 20 秒，已跟踪任务再等 15 秒。此后结束数据库恢复监督，最多用 2 秒查询待恢复调用。服务管理器应给上述阶段留足时间。常驻循环意外退出或恢复监督失效会触发关停并返回失败。单轮外呼失败仍按原租约、代次与持久记录恢复。

用当前版本的 `nextapi releases` 后接一个或多个**已核验来源和完整性**的候选二进制路径。该命令会执行每个构件的 `version` 和 `preflight`，只对发布系统选定的文件使用。沿用当前部署配置，返回 JSON 清单，不下载、迁移或切换版本。

- `direction` 按语义版本优先级区分 `update`、`rollback` 与 `same`。构建元数据不影响排序。
- `ready` 要求候选对当前库报告 `initialized`，且嵌入版不能降为无控制台版本。当前预检会逐条核对已应用迁移的版本、成功标记和校验值。待迁移、校验不一致或数据库领先时均不可直接切换。
- 实际可用版本、归档和回退决策由发布系统维护。预检不验证发布来源，也无法替代隔离恢复与业务核对。

## 容器和入口

在构建端创建只包含 `nextapi` 的上下文目录，运行 `docker build -f deploy/Dockerfile -t nextapi:local "$bundle_dir"`。在隔离网络中可用 `docker save` 与 `docker load` 转移核验过的整镜像。入口支持 `version`、`preflight`、`init` 和默认命令 `serve`。配置文件只读挂载，并为容器用户授予读取权限。Apple Silicon 需匹配的 Linux arm64 构件及镜像，macOS 原生文件无法放入 Linux 镜像运行。

服务只监听回环地址。反向代理在同机或同一网络命名空间中连接服务，负责 TLS、透传 WebSocket 升级并关闭流式响应缓冲。容器部署可用共享网络命名空间的代理。仅映射服务端口无法访问另一个命名空间的回环地址。先验证外部站点来源、登录回跳、流式推理和就绪探测，再接入流量。

在隔离的 Linux 测试机用与镜像同版本的嵌入版调试构件运行 [container_smoke.py](../tools/m1/container_smoke.py)。沿用[回归环境](../docs/07-integrations.md#回归)，指定 `CONTAINER_ENGINE`（默认 docker）和 `NEXTAPI_IMAGE`（默认 nextapi:local）。需本地镜像、宿主网络和为容器用户设置配置文件所有权的权限。脚本用一次性库和只读挂载，检查版本、预检、默认入口、就绪、首页及未授权拒绝。Linux amd64 结果不涵盖 Apple Silicon。

## 备份源

以独立运维账号为每个来源配置 libpq 服务文件和私有备份目录。通过 `PGSERVICE` 选择已授权来源，分别运行 `python3 tools/backup.py --directory "$backup_dir" health` 和 `status`。前者检查本地工具、连接和安装记录，后者显示最近备份阶段。只有完成隔离恢复和账实核对的副本才能进入回退流程。健康检查无法证明具有完整导出权限，仍需执行 `create` 和 `verify` 演练。

要启用[管理员备份面板](../docs/07-integrations.md#备份面板)，先应用迁移 0105。由部署方在选定来源的非特权账号下每分钟执行一次 `python3 tools/backup.py --directory "$backup_dir" poll`。每次检查工具和安装状态，向所连接的源库上报心跳，最多领取一项申请。除备份所需的读取权限，代理仅需在 `backup_agent` 表上读取、插入 `checked_at` 和更新 `checked_at`、`phase`、`finished_at`。只执行 `health` 或 `due` 不会上报或领取。

- 每个来源固定使用一个私有目录。面板不能改变来源或目录，不能指定命令，也不能恢复、下载或删除副本。
- 五分钟内未领取的申请和从申请起超过六小时仍在执行的任务，由下一次轮询标为失败。中断后先核对本地 `status` 和 `list`，确认是否已发布，再决定是否重新申请。工具不会重试已领取的任务。
- `poll` 沿用 `create` 的目录锁、校验、隔离恢复和核账流程。转储排除代理心跳与待执行任务，保留审计记录。恢复到另一台主机后须重新配置运维端并上报。
