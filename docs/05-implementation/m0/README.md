# M0 契约与基线

从仓库根目录执行。记录日期为 2026-12-29，执行者为 Codex，代码基线为 main 的 860bd48 加当前工作区改动。这里的“通过”只适用于实际执行的样本。生产消费者频率、存量迁移签收和独立负载机结果仍待查。

## 0A · 逐项验收输入

- [03 决策](../../03-feature-matrix.md) 是旧能力、来源索引、取舍和目标行为的唯一来源。[05 归属](../coverage.md) 指定工作包、负责模块和观测点。[cases.txt](cases.txt) 只补充新信息。每条以编号定位，组头依次为角色、消费端和常规费用行为，逐行依次为合成输入、反例和预期副作用。具体行优先于组头。删除项的正例走替代路径，反例验证旧权限失效。简化项以 03 的目标行为作为新增限制。
- 负责人按模块职责登记，个人姓名没有可靠来源。使用率全部标为待查，不能用注册数代替流量。合成样本是验收设计，不表示 304 个功能已实装。默认拒绝不产生新授权、外呼、冻结和扣费，允许记独立拒绝审计。已经外呼的超时、断线和计量不全保留原责任。
- [工具投影](mcp.md) 与 [输入快照](mcp.jsonl) 覆盖 37 项。导出器只在临时目录读取旧标签的目录声明，用 Go 求值并剔除描述文字。只在明确升级旧基线时运行带 `--refresh` 的更新，按名称审查变动。普通检查不会重写快照。
- 同机使用 Sub2API 标签 v0.2.33（efc24fdc0）复核 739 处服务注册、66 个前端 path 与所有工具。注册位置按 03 定义去重，G386 是公共函数体。旧路由前缀、动态参数和别名解释仍以原注册文件为准。无独立入口的规则沿用服务和部署路径索引。

```sh
mkdir -p target/m0
python3 tools/m0/matrix.py
python3 tools/m0/matrix.py --legacy ../sub2api --export target/m0/matrix.jsonl
python3 tools/m0/workspace.py
(cd web && bun install --frozen-lockfile)
python3 tools/m0/licenses.py
```

导出文件按编号联结所有字段，可用编号直接检索，每项回指证据文件与行号。旧仓库是只读输入，导出时使用本机 Go，本次实测为 1.27.5。CI 在不具备旧源码时核对本库设计、示例和工具投影的一致性。完整复核另在具有该标签的环境执行。

### 素材与许可

旧版根 LICENSE 为 LGPL-3.0，旧程序仅在本地作为对照执行。未引入旧实现、旧界面、图标、字体、价格素材或运行报文。端点、字段、枚举和范围用于互操作核对。工具定义摘要仅作内部回归资料，随产品分发前复核其许可与归属。模型平台和支付协议名用于说明接口，不授予商标、SDK、生产接入或转售权。Q03 输入、响应和费率均为自行合成。普通与流式共用 [输入](../../../tools/m0/fixtures/chat.json)，[缺少模型](../../../tools/m0/fixtures/rejected.json) 验证入口拒绝且不产生扣费。实际部署须另核厂商条款与数据处理约定。

[依赖清单](licenses.tsv) 按生态、包名、版本冻结 Cargo 元数据及 Bun 锁文件，包括测试和其他平台包。日常核对本地包清单，对未安装平台核对冻结记录。更新锁后用 `python3 tools/m0/licenses.py --refresh`，新增未安装平台包从 npm 读取版本元数据。清单是许可声明核对，不能替代随包法律文本。MIT、BSD、ISC、Zlib 等保留版权和许可声明，Apache-2.0 随附许可与适用 NOTICE，复合 AND 逐项满足，OR 记录所选条款。MPL-2.0 修改文件按文件履行源码义务。Unicode、CC-BY、CDLA、Python、BlueOak 和 BSL 按对应文本保留署名、声明及适用变更说明。测试工具、对照组件、PostgreSQL、Redis 和旧版均不作为 NextAPI 二进制分发。发版仍须针对实际嵌入内容复核 NOTICE 和来源。

## 0B · 数据与工具链

| 字段族 | D0 物理类型 | 写入和公开边界 |
|---|---|---|
| 内部主体和事实号 | positive_id，以 bigint 为底 | 只收正数，按资源新类型区分，管理接口用十进制字符串 |
| 币种 | currency_code，以 text 为底 | C 排序规则下三位大写 ASCII，站点另限开放范围 |
| 量化金额 | ledger_amount，以 numeric(28,8) 为底 | 有符号，拒绝非有限值。绑定前按 10⁻⁸ 原子精确检查，SQL 类型转换可能舍入，禁止把原始文本直写。公开金额用字符串 |
| 时点 | timestamptz | UTC 微秒，禁止静默截断，起含止不含，日历规则另记时区 |
| 渠道金额 | 整数最小单位与币种 | DTO 独立标注 scale，不能直接当账本原子 |

[首迁移](../../../crates/storage/migrations/0001_value_types.sql) 只固定跨层值域。必填、唯一性、索引与外键随 [D1 起的业务表](../database.md) 落地。临时表实验验证空库、幂等重跑、校验漂移、正负端点、非法币种、溢出及 206 个往返样本。独立测试只创建一次性集群，退出即清理。使用私有实验机，禁止接入已有实例。

```sh
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
PG_BIN="$(pg_config --bindir)" python3 tools/m0/postgres.py
(cd web && bun run generate --check && bun run typecheck && bun run build && bun run test:ui)
```

仓库不绑定工具链版本。以下版本仅用于记录实验环境。本次实测 Rust 1.101.0、Cargo 1.101.0，工作区 resolver 3、默认特性和锁文件。禁止边检查直接解析 04 表，读取包含可选、开发、构建依赖的 Cargo 声明，检查 12 包、36 条边、两个适配器的传递可达性及领域外部依赖白名单。领域新依赖须复核公开类型。离线 OpenAPI 由唯一组合根导出，`cd web && bun run generate` 同步类型和端点，`--check` 比对差异。流实验只验证文本解帧、显式 CONNECT、证书信任、慢读背压和取消。完整网关、协议终态及生产出站策略仍在后续工作包。

### 编译实验

[20 条实际计时记录](compile.jsonl) 包括命令耗时与缓存情况。

AMD EPYC 9D25 宿主，来宾 4 vCPU、约 8 GiB 内存，Linux x86_64。先 `cargo fetch --locked` 再执行 `python3 tools/m0/timing.py`。脚本将工作区复制进 target/m0/timing 下的新目录，独立构建缓存，离线、3 个编译作业、开发增量开启。每个场景按包内 check、全库 check、全库 test、nextapi build --timings 顺序计时。冷场景只有第一条命令从零开始，后续命令明确复用前一条缓存。四次独立改动逐步累积，记录每条命令的实际墙钟、fresh、重建目标数和重建内部目标。末项含编译与链接，不能当纯链接时间。Cargo HTML 留在 target/m0/timing，用于查关键路径。M1 复跑真实代码。

## 0C · 旧版实验

冻结 [配置](../../../tools/m0/budget.json) 和 [逐轮记录](legacy.jsonl)，[逐组中位数](baseline.md) 由脚本导出。附加 p95 ≤ 1 ms 视为近零，绝对上界固定 1.1 ms，其他为旧版 1.10 倍。对 1 ms 以下的小量采用相同边界，避免计时噪声放大成比例回退。吞吐不降，拒绝和超时不升，单组失败不能用其他组抵消。未核平、越限、重复交付或双扣直接阻断。

对照环境采用本机两份原版 Go 二进制，每份 GOMAXPROCS=2、PG 连接上限 40、空闲 10、Redis 池 64、最少空闲 4。两份共享新建 PostgreSQL 17.11 和 Redis 7.2.7。代理关闭，环回直连，无代理缓冲。Python 3.12 生成请求和模拟上游。独立 2000 个主体及余额，每人并发 1、余额和调用额度各 100 美元，组 RPM 100000，用户 RPM 600。组按奇偶分半，均匀池分别绑容量 1024 的不同账号，热点池共同绑一个容量 2048 的账号。两副本各接两组流量。试跑发现默认亲和会集中到首账号，默认鉴权回源并发 64 会首先拒绝，因此正式容量充足组显式分组且每副本鉴权回源上限 1024。此条件不能代表默认部署。

每副本先按身份预热模型目录，两池另各预热 256 条 SSE。每组三轮交替正反序，1 并发串行 128 条，256 和 2000 各一波。上游目标等待 50 ms，固定 100 输入及 8 输出，单笔 0.00011600 美元。SSE 分开记录角色与文字，排除注释及终止标志。发起端从发请求前到成品或相应事件，逐请求扣除模拟上游对应耗时再求分位。每行数组为 p50、p95、p99，单位毫秒。resources 三点分别为发起前、收到结果后、排空间隔后，含两副本 RSS、累计 WAL 与 Redis 命令数。rtt 为同一实验启动时 100 次实测。两进程结束后按返回的请求编号关联每笔用量，核对调用身份、费率、扣额、余额和唯一性，只保存汇总。成功核平数除以该波发起到收齐的秒数为有效吞吐。

这是受限单机的短测，包含负载机排队和本地网络，不具备独立负载机、固定 CPU 隔离和服务入口内埋点。每波资源快照无法给出瞬时峰值。未运行建议的两分钟预热和十分钟稳态，未做新旧交错与恢复故障注入。不得据此宣告 M1 性能通过。正式对照须以同拓扑、同预算在独立负载机重跑，并保留入口内部分段和持续资源曲线。

### 重放步骤

安装 PostgreSQL（含 pg_trgm）、Redis、能编译旧版的 Go 和 Python。可在隔离虚拟环境安装 tools/m0/requirements.txt。只在专用本机实验环境执行，所用 PostgreSQL 集群仅监听环回并信任本机连接。实验不读取已有数据库配置。使用新的输出路径以保留已有结果。

```sh
mkdir -p target/m0/old
git -C ../sub2api archive v0.2.33 backend | tar -xC target/m0/old
(cd target/m0/old/backend && go build -mod=readonly -ldflags '-s -w' -o ../../legacy ./cmd/server)
export PG_BIN="$(pg_config --bindir)"
export REDIS_BIN="$(command -v redis-server)"
export LEGACY_BIN="$PWD/target/m0/legacy"
python3 tools/m0/legacy.py --smoke target/m0/smoke.jsonl
python3 tools/m0/legacy.py target/m0/replay.jsonl
python3 tools/m0/report.py target/m0/replay.jsonl
```

## 0C · 前端

见[三入口构建和交互记录](frontend.md)。入口仅使用合成数据，用户输入不发送，操作不持久化。


## 验证记录

本次验证使用本地隔离环境。cargo fmt、check、clippy（全部目标且警告视为错误）、test 和真实 PostgreSQL 测试通过。Bun 冻结安装、OpenAPI 重生成比对、typecheck、build、共享组件测试、三构建 Chromium 路径和 axe 检查通过。核对 611 个第三方包版本，未把许可证声明等同于分发授权。36 个采样波次共 28,608 次全部交付并核平。单热账号 2000 并发时 Chat 与 SSE 的附加 p95 中位数分别约 21.29 和 22.05 秒，明显包含同机排队开销。通过核账不表示这些延迟可作为生产目标。
