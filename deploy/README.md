# 离线交付与版本核对

在有构建工具的机器上按[集成说明](../docs/07-integrations.md)生成 Web 资源，运行 `cargo build --locked --release -p nextapi --features embed-web`。交付与目标系统同架构的 Linux 可执行文件、安装脚本和发布系统出具的校验信息。配置、数据库和备份留在部署端。执行前先在发布系统核对来源和完整性。

## 二进制

在非特权账号下，将已核验的构件安装到尚不存在的版本目录。下列命令从发布包根目录执行，`release_dir` 由发布系统提供。

```sh
deploy/install ./nextapi "$release_dir"
"$release_dir/nextapi" version
"$release_dir/nextapi" preflight
```

`version` 离线返回包版本、内嵌的最高迁移版本和 Web 构建标记。带控制台的部署应检查 `embedded_web` 为真。先由部署系统注入[运行配置](../docs/07-integrations.md)，再执行 `preflight`。检查结果为 `empty` 时按首次安装流程执行 `init`。出现 `init required` 时先备份并验证恢复，再用选定版本运行迁移。只有 `initialized` 可进入启动流程。

使用系统服务管理器以非特权账号执行该版本的 `nextapi serve`。用 `GET /health/ready` 确认依赖可用后切换流量。版本选择由发布系统维护。回退前用候选旧版对目标库执行相同的预检。遇到 `incompatible schema` 停止切换。保留当前版本，或在独立库恢复匹配版本的备份并完成核账。禁止删除迁移记录强行启动。

## 容器和入口

在构建端创建只包含 `nextapi` 的上下文目录，运行 `docker build -f deploy/Dockerfile -t nextapi:local "$bundle_dir"`。在隔离网络中可用 `docker save` 与 `docker load` 转移核验过的整镜像。入口支持 `version`、`preflight`、`init` 和默认命令 `serve`。配置文件只读挂载，并为容器用户授予读取权限。Apple Silicon 需匹配的 Linux arm64 构件及镜像，macOS 原生文件无法放入 Linux 镜像运行。

服务只监听回环地址。反向代理在同机或同一网络命名空间中连接服务，负责 TLS、透传 WebSocket 升级并关闭流式响应缓冲。容器部署可用共享网络命名空间的代理。仅映射服务端口无法访问另一个命名空间的回环地址。先验证外部站点来源、登录回跳、流式推理和就绪探测，再接入流量。

## 备份源

以独立运维账号为每个来源配置 libpq 服务文件和私有备份目录。通过 `PGSERVICE` 选择已授权来源，分别运行 `python3 tools/backup.py --directory "$backup_dir" health` 和 `status`。前者检查本地工具、连接和安装记录，后者显示最近备份阶段。只有完成隔离恢复和账实核对的副本才能进入回退流程。健康检查无法证明具有完整导出权限，仍需执行 `create` 和 `verify` 演练。
