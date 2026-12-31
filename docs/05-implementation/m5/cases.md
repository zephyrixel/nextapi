# 304 项逐项核验索引

共 304 项，保留 193，简化 93，删除 18。其中 98 项附局部执行用例，另 206 项列既定验收样本。原索引附脚本的有 68 项。证据与缺口见 [P1 的 84 项记录](p1.md)和 [P2 的 85 项记录](p2.md)。

编号链接旧入口，工作包链接责任模块。使用方和正反例均来自合成样本。迁移脚本只验证所列字段的逐行交接。最后一列是可复验的部分行为。各项的存量使用方、完整语义及退役证据仍须逐项核实，均未签收。

| 编号 | 旧功能 | 决策 | 工作包 | 合成使用方 | 正例 / 拒绝条件 | 预期影响 | 局部执行证据 |
|---|---|---|---|---|---|---|---|
| [B01](../../03-feature-matrix.md#L48) | 首次安装状态、向导、数据库和 Redis 连通性测试、初始化 | 简化 | [1A](../coverage.md#L11) | 部署者 · 安装向导/CLI | [空库预检 / 初始化已完成](../m0/cases.txt#L3) | 封闭写入口 | 待补 |
| [B02](../../03-feature-matrix.md#L49) | CLI 初始化、环境自动部署、安装完成标记、首次管理员 | 保留 | [1A](../coverage.md#L11) | 部署者 · 安装向导/CLI | [同配置二次启动 / 试图重置管理员](../m0/cases.txt#L4) | 首次只建一人 | [cluster](../../../tools/m1/cluster.py) |
| [B03](../../03-feature-matrix.md#L50) | 存活探测及只取头部 | 保留 | [1A](../coverage.md#L11) | 部署者 · 安装向导/CLI | [HEAD探活 / 断开依赖](../m0/cases.txt#L5) | 存活但未就绪 | [verify](../../../tools/m1/verify.py)、[failover](../../../tools/m1/failover.py) |
| [B04](../../03-feature-matrix.md#L51) | 接受 Claude 客户端遥测后直接返回成功 | 删除 | [5B](../coverage.md#L73) | 匿名 · 站点/客户端 | [旧遥测关闭 / 重发遥测](../m0/cases.txt#L7) | 不采集 | 待补 |
| [B05](../../03-feature-matrix.md#L52) | 站点首页、简洁首页、根跳转、站名图标、联系方式、文档与端点 | 简化 | [4A](../coverage.md#L12) | 匿名 · 站点/客户端 | [读公开首页 / 未发布内容](../m0/cases.txt#L8) | 仅公开投影 | 待补 |
| [B06](../../03-feature-matrix.md#L53) | 模型广场、匿名或登录后查看、描述 | 保留 | [4A](../coverage.md#L12) | 匿名 · 站点/客户端 | [筛选公开模型 / 隐藏分组](../m0/cases.txt#L9) | 返回公开价格 | 待补 |
| [B07](../../03-feature-matrix.md#L54) | 登录协议、版本更新提示、法律文档 | 保留 | [4A](../coverage.md#L12) | 匿名 · 站点/客户端 | [确认当前协议 / 版本过时](../m0/cases.txt#L10) | 留版本记录 | 待补 |
| [B08](../../03-feature-matrix.md#L55) | 自定义菜单、页面目录、按可见性取正文和图片 | 简化 | [4A](../coverage.md#L12) | 匿名 · 站点/客户端 | [打开已发布菜单 / 未授权媒体](../m0/cases.txt#L11) | 菜单和资源同权 | 待补 |
| [B09](../../03-feature-matrix.md#L56) | 后台模式、功能开关、菜单显隐、找不到页面 | 保留 | [4A](../coverage.md#L12) | 匿名 · 站点/客户端 | [后台模式管理员 / 普通访客](../m0/cases.txt#L12) | 仅管理入口可用 | 待补 |
| [B10](../../03-feature-matrix.md#L57) | 内嵌前端、动态公开配置、页面缓存刷新 | 简化 | [1D](../coverage.md#L13) | 匿名 · 站点/客户端 | [导航到页面 / 缺失脚本](../m0/cases.txt#L13) | 仅导航回退 | [browser](../../../tools/m1/browser.py) |
| [B11](../../03-feature-matrix.md#L58) | 中英文、主题、布局、移动适配、分页偏好 | 保留 | [1D](../coverage.md#L13) | 匿名 · 站点/客户端 | [切换语言密度 / 未支持语言](../m0/cases.txt#L14) | 偏好可恢复 | [browser](../../../tools/m1/browser.py) |
| [B12](../../03-feature-matrix.md#L59) | 新手向导、客户端配置提示、表格下载 | 简化 | [4C](../coverage.md#L14) | 匿名 · 站点/客户端 | [导出公开接入说明 / 夹带私有配置](../m0/cases.txt#L15) | 导出限定字段 | 待补 |
| [I01](../../03-feature-matrix.md#L60) | 邮箱注册、注册开关、验证邮件 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [新地址完成验证 / 重复注册](../m0/cases.txt#L17) | 只建一个主体 | 待补 |
| [I02](../../03-feature-matrix.md#L61) | 注册域名白名单、黑名单、域名额度、存量命中查询 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [允许域注册 / 域名不在范围](../m0/cases.txt#L18) | 不绕过白名单 | 待补 |
| [I03](../../03-feature-matrix.md#L62) | 邀请及优惠码预检 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [邀请预检 / 已过期](../m0/cases.txt#L19) | 预检不核销 | 待补 |
| [I04](../../03-feature-matrix.md#L63) | 登录、当前身份、会话刷新、登出、全部撤销 | 保留 | [1A](../coverage.md#L15) | 申请人 · 登录页/身份回调 | [正常登录 / 错误输入](../m0/cases.txt#L20) | 仅成功签发会话 | [browser](../../../tools/m1/browser.py)、[verify](../../../tools/m1/verify.py) |
| [I05](../../03-feature-matrix.md#L64) | 忘记密码、重设、已登录修改 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [完成重置 / 再用旧链接](../m0/cases.txt#L21) | 原链接失效 | 待补 |
| [I06](../../03-feature-matrix.md#L65) | 登录二次验证、动态口令配置、验证渠道、启停、敏感操作再次验证 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [完成第二步 / 过期步骤](../m0/cases.txt#L22) | 未通过不签发 | 待补 |
| [I07](../../03-feature-matrix.md#L66) | 通行密钥登录、注册、列表、改名、删除 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [匹配站点验证 / 站点不符](../m0/cases.txt#L23) | 绑定到正确主体 | 待补 |
| [I08](../../03-feature-matrix.md#L67) | 会话绑定、登录限速、无效鉴权滥用限制 | 保留 | [1A](../coverage.md#L15) | 申请人 · 登录页/身份回调 | [刷新会话 / 撤销后刷新](../m0/cases.txt#L24) | 旧代次失效 | 待补 |
| [I09](../../03-feature-matrix.md#L68) | Turnstile、腾讯与阿里验证码 | 简化 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [完成站点挑战 / 重复挑战](../m0/cases.txt#L25) | 一次通过 | [integrations](../../../tools/m1/integrations.py)、[browser](../../../tools/m1/browser.py) |
| [I10](../../03-feature-matrix.md#L69) | GitHub、Google 登录、回调和完成注册 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [GitHub回调 / 归属冲突](../m0/cases.txt#L26) | 不自动合并 | [integrations](../../../tools/m1/integrations.py) |
| [I11](../../03-feature-matrix.md#L70) | LinuxDo 登录、绑定、补注册、绑定登录与新建 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [LinuxDo回调 / 流程过期](../m0/cases.txt#L27) | 绑定已确认账户 | [integrations](../../../tools/m1/integrations.py) |
| [I12](../../03-feature-matrix.md#L71) | 微信开放平台、公众号、移动端登录及绑定 | 简化 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [微信回调 / 同名异主体](../m0/cases.txt#L28) | 保持身份隔离 | 待补 |
| [I13](../../03-feature-matrix.md#L72) | OIDC 发现、登录、绑定、身份字段映射、补注册 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [OIDC发现 / 签发方不符](../m0/cases.txt#L29) | 限定回调来源 | 待补 |
| [I14](../../03-feature-matrix.md#L73) | 钉钉登录、企业范围、补邮箱、创建或绑定、组织属性同步 | 简化 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [钉钉登录 / 未允许组织](../m0/cases.txt#L30) | 记录组织归属 | 待补 |
| [I15](../../03-feature-matrix.md#L74) | 暂存登录交换、补验证、选择新建或绑定、身份合并决策 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [交换暂存记录 / 二次交换](../m0/cases.txt#L31) | 旧记录失效 | 待补 |
| [I16](../../03-feature-matrix.md#L75) | 资料读取与修改、头像、绑定邮箱验证、解绑外部身份 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [更新显示名 / 取消最后恢复方式](../m0/cases.txt#L32) | 保留恢复路径 | 待补 |
| [I17](../../03-feature-matrix.md#L76) | 额外通知邮箱、验证、启停、删除、邮件退订 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [验证通知邮箱 / 未验证启用](../m0/cases.txt#L33) | 仅已验证地址生效 | 待补 |
| [I18](../../03-feature-matrix.md#L77) | 外部登录通用回调别名和前端返回地址 | 简化 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [由兼容地址回调 / 非站内返回](../m0/cases.txt#L34) | 回原流程一次 | 待补 |
| [I19](../../03-feature-matrix.md#L78) | 邮箱别名规范化、按注册来源或首次绑定发放默认权益 | 保留 | [4A](../coverage.md#L16) | 申请人 · 登录页/身份回调 | [邮箱别名注册 / 规范化后重复](../m0/cases.txt#L35) | 主体唯一 | 待补 |
| [W01](../../03-feature-matrix.md#L86) | 用户概览、趋势、模型分布、快照 | 保留 | [2B](../coverage.md#L17) | 本人 · 工作台/SDK | [查今日概览 / 他人范围](../m0/cases.txt#L37) | 汇总仅含本人 | 待补 |
| [W02](../../03-feature-matrix.md#L87) | 调用凭证列表、详情、创建、修改、删除、批改 | 保留 | [3A](../coverage.md#L18) | 本人 · 工作台/SDK | [创建受限调用身份 / 越组授权](../m0/cases.txt#L38) | 只展示一次交付内容 | [browser](../../../tools/m1/browser.py)、[verify](../../../tools/m1/verify.py) |
| [W03](../../03-feature-matrix.md#L88) | 客户端接入、地址选择、不同系统配置说明、导入快捷方式 | 简化 | [3A](../coverage.md#L18) | 本人 · 工作台/SDK | [获取接入说明 / 非本人资源](../m0/cases.txt#L39) | 限定可见配置 | 待补 |
| [W04](../../03-feature-matrix.md#L89) | 可用组、个人倍率、可用渠道、用户平台配额 | 保留 | [3A](../coverage.md#L18) | 本人 · 工作台/SDK | [查询可用组 / 已退出组](../m0/cases.txt#L40) | 返回生效倍率 | 待补 |
| [W05](../../03-feature-matrix.md#L90) | 自身用量列表、详情、汇总、按调用凭证日统计和批量统计 | 保留 | [2B](../coverage.md#L17) | 本人 · 工作台/SDK | [用尽后查明细 / 他人调用](../m0/cases.txt#L41) | 可读自身历史 | [browser](../../../tools/m1/browser.py)、[verify](../../../tools/m1/verify.py) |
| [W06](../../03-feature-matrix.md#L91) | 用户错误请求、错误详情和可见性开关 | 保留 | [2B](../coverage.md#L17) | 本人 · 工作台/SDK | [查失败调用 / 读取内部错误](../m0/cases.txt#L42) | 仅显示公开原因 | 待补 |
| [W07](../../03-feature-matrix.md#L92) | 公开入口按调用凭证自查用量 | 保留 | [2B](../coverage.md#L17) | 本人 · 工作台/SDK | [自查剩余额度 / 已撤权](../m0/cases.txt#L43) | 不返回其他资源 | 待补 |
| [W08](../../03-feature-matrix.md#L93) | 公告列表、读状态与标记已读 | 保留 | [4A](../coverage.md#L19) | 本人 · 工作台/SDK | [标记公告已读 / 非目标受众](../m0/cases.txt#L44) | 幂等已读 | 待补 |
| [W09](../../03-feature-matrix.md#L94) | 当前订阅、全部订阅、进度和摘要 | 保留 | [2B](../coverage.md#L17) | 本人 · 工作台/SDK | [查看当前订阅 / 越权窗口](../m0/cases.txt#L45) | 返回真实重置时间 | [migrate](../../../tools/m1/migrate.py)、[finance](../../../tools/m1/finance.py) |
| [W10](../../03-feature-matrix.md#L95) | 兑换与本人兑换历史 | 保留 | [4B](../coverage.md#L20) | 本人 · 权益页 | [兑换已发权益 / 重复兑换](../m0/cases.txt#L47) | 单笔入账 | 待补 |
| [W11](../../03-feature-matrix.md#L96) | 邀请概况、收益与转到余额 | 保留 | [4B](../coverage.md#L20) | 本人 · 权益页 | [转出可用返利 / 冻结中转出](../m0/cases.txt#L48) | 返利和余额联动 | 待补 |
| [W12](../../03-feature-matrix.md#L97) | MCP 配置、授权列表、撤销、用户确认页 | 保留 | [4A](../coverage.md#L19) | 委托人 · MCP客户端 | [保存工具范围 / 选择越权操作](../m0/cases.txt#L50) | 记录同意范围 | 待补 |
| [W13](../../03-feature-matrix.md#L98) | MCP 授权发现、公共客户端注册、授权交换及撤销 | 保留 | [4A](../coverage.md#L19) | 委托人 · MCP客户端 | [发现资源 / 非允许来源](../m0/cases.txt#L51) | 只返回公开元数据 | 待补 |
| [W14](../../03-feature-matrix.md#L99) | MCP HTTP 会话的创建、读取与关闭 | 保留 | [4A](../coverage.md#L19) | 委托人 · MCP客户端 | [续接本人会话 / 已撤销委托](../m0/cases.txt#L52) | 终止旧会话 | 待补 |
| [W15](../../03-feature-matrix.md#L100) | MCP 查询、写入工具目录 | 简化 | [4A](../coverage.md#L19) | 委托人 · MCP客户端 | [执行获准工具 / 只读委托写入](../m0/cases.txt#L53) | 按工具留审计 | 待补 |
| [W16](../../03-feature-matrix.md#L101) | 管理端首页、概览、实时、趋势、模型与组统计 | 保留 | [4A](../coverage.md#L21) | 受限管理员 · 管理面/MCP | [读取今日概览 / 越区汇总](../m0/cases.txt#L55) | 仅授权汇总 | 待补 |
| [W17](../../03-feature-matrix.md#L102) | 调用凭证与用户趋势、排行、批量用量、用户细分 | 简化 | [4A](../coverage.md#L21) | 受限管理员 · 管理面/MCP | [趋势分组 / 同名异主体](../m0/cases.txt#L56) | 不混算 | 待补 |
| [W18](../../03-feature-matrix.md#L103) | 仪表盘聚合补算 | 保留 | [4A](../coverage.md#L21) | 受限管理员 · 管理面/MCP | [重建历史桶 / 越过水位](../m0/cases.txt#L57) | 不重复累计 | 待补 |
| [W19](../../03-feature-matrix.md#L104) | 管理员查用户、详情、新建、改资料、停用或删除、关联身份 | 保留 | [4A](../coverage.md#L22) | 受限管理员 · 管理面/MCP | [按组查用户 / 查询他组](../m0/cases.txt#L58) | 范围过滤 | 待补 |
| [W20](../../03-feature-matrix.md#L105) | 管理员调余额、余额历史、查看用户凭证和用量 | 保留 | [4A](../coverage.md#L22) | 受限管理员 · 管理面/MCP | [调整余额 / 重复操作号](../m0/cases.txt#L59) | 一笔净调整 | [finance](../../../tools/m1/finance.py) |
| [W21](../../03-feature-matrix.md#L106) | 替换用户组、查看 RPM、批改并发和限制、管理调用凭证 | 保留 | [4A](../coverage.md#L22) | 受限管理员 · 管理面/MCP | [替换授权组 / 未授权目标组](../m0/cases.txt#L60) | 原范围失效 | 待补 |
| [W22](../../03-feature-matrix.md#L107) | 平台配额查看、更新、重置、注册与提供方默认授予 | 保留 | [4A](../coverage.md#L22) | 受限管理员 · 管理面/MCP | [查平台配额 / 无平台权限](../m0/cases.txt#L61) | 不展示他组 | [migrate](../../../tools/m1/migrate.py) |
| [W23](../../03-feature-matrix.md#L108) | 自定义用户字段定义、读写、批量与排序 | 简化 | [4A](../coverage.md#L22) | 受限管理员 · 管理面/MCP | [新建字段 / 重复字段名](../m0/cases.txt#L62) | 版本递增 | 待补 |
| [W24](../../03-feature-matrix.md#L109) | 受限管理授权列表、创建、编辑、轮换、撤销 | 保留 | [4A](../coverage.md#L19) | 受限管理员 · 管理面/MCP | [列出管理授权 / 非本辖区](../m0/cases.txt#L63) | 仅本人范围 | [collections_lab](../../../tools/m1/collections_lab.py) |
| [W25](../../03-feature-matrix.md#L110) | 清理已撤销的管理授权记录 | 简化 | [4A](../coverage.md#L19) | 受限管理员 · 管理面/MCP | [清理已撤销项 / 活跃项](../m0/cases.txt#L64) | 保留审计 | 待补 |
| [W26](../../03-feature-matrix.md#L111) | 单个全站管理凭证及兼容全权模式 | 删除 | [5B](../coverage.md#L74) | 受限管理员 · 管理面/MCP | [切至具名授权 / 旧全权调用](../m0/cases.txt#L65) | 旧授权关闭 | 待补 |
| [W27](../../03-feature-matrix.md#L112) | 管理范围内的账号匹配、组模型准入、代理范围、统计与脱敏 | 保留 | [4A](../coverage.md#L19) | 受限管理员 · 管理面/MCP | [账号匹配 / 范围外账号](../m0/cases.txt#L66) | 只给可见候选 | 待补 |
| [Q01](../../03-feature-matrix.md#L122) | Messages 普通与 SSE 生成 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [流式Messages / 不支持内容块](../m0/cases.txt#L68) | 事件顺序保持 | [protocol](../../../tools/m1/protocol.py) |
| [Q02](../../03-feature-matrix.md#L123) | Messages 预估用量、上游计数及本地估计 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [预估输入 / 无效内容](../m0/cases.txt#L69) | 不产生生成扣费 | 待补 |
| [Q03](../../03-feature-matrix.md#L124) | Chat Completions 普通与流式 | 保留 | [3A](../coverage.md#L28) | 调用者 · 协议客户端 | [普通和分块Chat / 模型缺失](../m0/cases.txt#L70) | 成品相同且一次计费 | [protocol](../../../tools/m1/protocol.py) |
| [Q04](../../03-feature-matrix.md#L125) | Responses 创建、普通与流式输出 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [创建带历史响应 / 他人前序](../m0/cases.txt#L71) | 续接绑定原账号 | [protocol](../../../tools/m1/protocol.py) |
| [Q05](../../03-feature-matrix.md#L126) | Responses 压缩上下文、输入计数等子操作 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [压缩上下文 / 无归属记录](../m0/cases.txt#L72) | 保持归属 | 待补 |
| [Q06](../../03-feature-matrix.md#L127) | Responses WebSocket、WS 与 HTTP 桥、会话续接 | 简化 | [3B](../coverage.md#L30) | 调用者 · 协议客户端 | [双轮实时请求 / 断线后重发未决轮](../m0/cases.txt#L73) | 每轮单独计量 | [protocol](../../../tools/m1/protocol.py) |
| [Q07](../../03-feature-matrix.md#L128) | 嵌入向量 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [两段文本向量 / 空数组](../m0/cases.txt#L74) | 位置对应 | 待补 |
| [Q08](../../03-feature-matrix.md#L129) | OpenAI 风格模型列表、单模型查询、模型别名 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [查询模型 / 禁用模型](../m0/cases.txt#L75) | 不扣费 | 待补 |
| [Q09](../../03-feature-matrix.md#L130) | Codex 目录协商、固定模型、版本、缓存校验、退役模型 | 简化 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [目录协商 / 不支持版本](../m0/cases.txt#L76) | 只读不扣费 | 待补 |
| [Q10](../../03-feature-matrix.md#L131) | 调用凭证的用量、分组费率、个人倍率、高峰时段和时区自查 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [读本人用量 / 读取其他授权](../m0/cases.txt#L77) | 只读不扣费 | 待补 |
| [Q11](../../03-feature-matrix.md#L132) | Gemini 原生模型列表与详情 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [查询原生目录 / 无平台权限](../m0/cases.txt#L78) | 只读不扣费 | 待补 |
| [Q12](../../03-feature-matrix.md#L133) | Gemini 模型动作、生成、流式生成及计数 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [Gemini生成 / 未知动作](../m0/cases.txt#L79) | 映射单一操作 | 待补 |
| [Q13](../../03-feature-matrix.md#L134) | Gemini Interactions 与关联会话 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [创建交互 / 跨主体续接](../m0/cases.txt#L80) | 保持资源关系 | 待补 |
| [Q14](../../03-feature-matrix.md#L135) | Gemini 显式缓存创建、列举、读取、更新、删除 | 保留 | [3B](../coverage.md#L30) | 调用者 · 协议客户端 | [新建限期缓存 / 跨账号读取](../m0/cases.txt#L81) | 核对存储费 | 待补 |
| [Q15](../../03-feature-matrix.md#L136) | System One 原生非流式请求 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [专属原生请求 / 非兼容端点](../m0/cases.txt#L82) | 无有损转换 | 待补 |
| [Q16](../../03-feature-matrix.md#L137) | Antigravity 专属模型、Messages、计数、用量、Gemini 模型动作 | 简化 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [专属平台请求 / 非授权前缀](../m0/cases.txt#L83) | 只选可用平台 | 待补 |
| [Q17](../../03-feature-matrix.md#L138) | Codex 独立搜索及按成功次数收费 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [独立搜索 / 无可用额度](../m0/cases.txt#L84) | 仅成功计次 | 待补 |
| [Q18](../../03-feature-matrix.md#L139) | Web 搜索、来源列表与原生工具调用 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [Web工具调用 / 禁用工具](../m0/cases.txt#L85) | 计量工具次数 | 待补 |
| [Q19](../../03-feature-matrix.md#L140) | X 搜索工具 | 保留 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [X工具调用 / 未声明能力](../m0/cases.txt#L86) | 计量实际工具 | 待补 |
| [Q20](../../03-feature-matrix.md#L141) | 搜索模拟服务配置、测试、用量重置 | 简化 | [3A](../coverage.md#L29) | 调用者 · 协议客户端 | [配置搜索模拟 / 地址不合规](../m0/cases.txt#L87) | 配置本身不扣费 | 待补 |
| [Q21](../../03-feature-matrix.md#L142) | Chat、Messages、Responses、Gemini 双向转换与同协议直传 | 保留 | [3A](../coverage.md#L31) | 调用者 · 协议客户端 | [跨协议转换 / 必需字段丢失](../m0/cases.txt#L88) | 保留语义 | [protocol](../../../tools/m1/protocol.py) |
| [Q22](../../03-feature-matrix.md#L143) | 工具定义、并行调用、结果回填、命名空间、工具搜索、结构化输出 | 保留 | [3A](../coverage.md#L31) | 调用者 · 协议客户端 | [两个并发工具 / 参数截断](../m0/cases.txt#L89) | 调用与结果配对 | [protocol](../../../tools/m1/protocol.py) |
| [Q23](../../03-feature-matrix.md#L144) | 思考内容、推理强度、签名关联、会话压缩和历史续接 | 简化 | [3A](../coverage.md#L31) | 调用者 · 协议客户端 | [思考内容转换 / 不支持保真](../m0/cases.txt#L90) | 保留必要内容 | 待补 |
| [Q24](../../03-feature-matrix.md#L145) | 原生错误、错误透传规则增删改查 | 简化 | [3A](../coverage.md#L31) | 调用者 · 协议客户端 | [原生错误 / 含内部诊断](../m0/cases.txt#L91) | 不泄漏且区分成本 | [boundaries](../../../tools/m1/boundaries.py)、[p1](../../../tools/m1/p1.py) |
| [Q25](../../03-feature-matrix.md#L146) | 兼容修正、参数冲突检测、Beta 能力策略 | 简化 | [3A](../coverage.md#L31) | 调用者 · 协议客户端 | [明确兼容参数 / 冲突参数](../m0/cases.txt#L92) | 保留显式意图 | 待补 |
| [Q26](../../03-feature-matrix.md#L147) | 跨工具会话修正、客户端专属提示补丁、隐式注入 | 删除 | [5B](../coverage.md#L75) | 调用者 · 协议客户端 | [显式传入指令 / 依赖隐式注入](../m0/cases.txt#L93) | 禁止后台改写 | 待补 |
| [Q27](../../03-feature-matrix.md#L148) | 根路径和 Codex 历史入口兼容 | 简化 | [3A](../coverage.md#L31) | 调用者 · 协议客户端 | [旧前缀调用 / 别名绕权](../m0/cases.txt#L94) | 同一权限与结算 | 待补 |
| [Q28](../../03-feature-matrix.md#L149) | 提示缓存标记、缓存时长、会话标识和工具缓存 | 简化 | [3A](../coverage.md#L31) | 调用者 · 协议客户端 | [传入缓存标志 / 不可表达标志](../m0/cases.txt#L95) | 读写计量分列 | 待补 |
| [Q29](../../03-feature-matrix.md#L150) | 客户端专属请求压缩、增量报文编辑和流缓冲优化 | 简化 | [3A](../coverage.md#L31) | 调用者 · 协议客户端 | [有界压缩请求 / 解压超限](../m0/cases.txt#L96) | 超限不外呼 | 待补 |
| [H01](../../03-feature-matrix.md#L151) | 同步生图、图像编辑、原生及 Responses 图片工具 | 保留 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [单图请求 / 尺寸不支持](../m0/cases.txt#L98) | 核对实际张数 | 待补 |
| [H02](../../03-feature-matrix.md#L152) | 异步生图和编辑提交 | 保留 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [提交编辑任务 / 重复提交](../m0/cases.txt#L99) | 仅一项任务 | [media](../../../tools/m1/media.py) |
| [H03](../../03-feature-matrix.md#L153) | 异步任务查询、结果留存与到期 | 保留 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [查询原任务 / 其他主体](../m0/cases.txt#L100) | 只读不扣费 | [media](../../../tools/m1/media.py) |
| [H04](../../03-feature-matrix.md#L154) | 批量图片创建、列表、支持模型、详情、分项进度 | 保留 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [批量两张 / 数量超限](../m0/cases.txt#L101) | 分项归属 | [migrate](../../../tools/m1/migrate.py) |
| [H05](../../03-feature-matrix.md#L155) | 单项内容与整批下载 | 保留 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [下载已购项 / 越权下载](../m0/cases.txt#L102) | 不重复扣费 | 待补 |
| [H06](../../03-feature-matrix.md#L156) | 批任务取消、删除任务与删除输出 | 保留 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [取消未执行项 / 已交付项](../m0/cases.txt#L103) | 只释放未开始部分 | 待补 |
| [H07](../../03-feature-matrix.md#L157) | Gemini Batch 文件和 Vertex 批预测、对象上传与索引 | 简化 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [Gemini批次 / 混入他人文件](../m0/cases.txt#L104) | 原批次关联 | 待补 |
| [H08](../../03-feature-matrix.md#L158) | 批量预留、成功项实扣、失败释放、失联恢复、过期清理 | 保留 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [预留两项 / 可用额不足](../m0/cases.txt#L105) | 不部分冻结 | [migrate](../../../tools/m1/migrate.py) |
| [H09](../../03-feature-matrix.md#L159) | 批量生图使用指南与文档别名 | 简化 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [打开文档别名 / 不存在章节](../m0/cases.txt#L106) | 只读不扣费 | 待补 |
| [H10](../../03-feature-matrix.md#L160) | 视频文件暂存上传与删除 | 保留 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [暂存视频 / 非本人删除](../m0/cases.txt#L107) | 仅本人可取 | 待补 |
| [H11](../../03-feature-matrix.md#L161) | 视频生成、兼容创建入口、编辑、延长 | 保留 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [发起视频生成 / 时长超限](../m0/cases.txt#L108) | 创建一次 | 待补 |
| [H12](../../03-feature-matrix.md#L162) | 视频任务状态与内容获取，多类动作别名 | 简化 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [获取完成视频 / 未完成](../m0/cases.txt#L109) | 不提前确认产量 | 待补 |
| [H13](../../03-feature-matrix.md#L163) | Codex 视频输入读取及桥接 | 简化 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [读取原输入 / 旧关联过期](../m0/cases.txt#L110) | 校验来源 | 待补 |
| [H14](../../03-feature-matrix.md#L164) | Seedance 创建、查询、删除，四组前缀 | 保留 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [创建视频任务 / 不支持模式](../m0/cases.txt#L111) | 记录原账号 | 待补 |
| [H15](../../03-feature-matrix.md#L165) | 实时 Live 建连和侧通道、Codex 实时调用别名 | 保留 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [添加侧通道 / 非原会话](../m0/cases.txt#L112) | 共享会话计量 | [protocol](../../../tools/m1/protocol.py) |
| [H16](../../03-feature-matrix.md#L166) | Grok 语音合成、转写 | 保留 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [短文本合成 / 无声音权限](../m0/cases.txt#L113) | 核对音频单位 | 待补 |
| [H17](../../03-feature-matrix.md#L167) | 自定义声音创建、列表、试听、详情、修改、删除 | 简化 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [创建声音 / 声音归属冲突](../m0/cases.txt#L114) | 保存授权范围 | 待补 |
| [H18](../../03-feature-matrix.md#L168) | Grok 实时语音 | 保留 | [3B](../coverage.md#L33) | 资源所有者 · 媒体客户端/任务页 | [实时语音 / 断线重复完成](../m0/cases.txt#L115) | 单次结算 | 待补 |
| [H19](../../03-feature-matrix.md#L169) | 图片与大文件大小限制、图片独立并发、结果格式与存储 | 保留 | [3B](../coverage.md#L32) | 资源所有者 · 媒体客户端/任务页 | [限内分片 / 超限分片](../m0/cases.txt#L116) | 释放临时占用 | 待补 |
| [F01](../../03-feature-matrix.md#L179) | Anthropic、Claude Messages、缓存与客户端能力 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [Messages模型 / 不支持工具](../m0/cases.txt#L118) | 发布能力集 | [inference](../../../tools/m1/inference.py) |
| [F02](../../03-feature-matrix.md#L180) | OpenAI 及兼容端点、Codex、模型目录、工具与实时 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [兼容端点 / 缺必需方向](../m0/cases.txt#L119) | 原生方向独立 | [inference](../../../tools/m1/inference.py) |
| [F03](../../03-feature-matrix.md#L181) | Gemini 原生、CLI、兼容入口、层级配额和 Vertex | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [Gemini模型 / 不支持动作](../m0/cases.txt#L120) | 明确动作范围 | [inference](../../../tools/m1/inference.py) |
| [F04](../../03-feature-matrix.md#L182) | Antigravity 的 Claude 与 Gemini、专属和混合调度 | 简化 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [多协议模型 / 无转换方向](../m0/cases.txt#L121) | 仅列可用方向 | 待补 |
| [F05](../../03-feature-matrix.md#L183) | Grok 文本、目录、搜索、图片、视频、音频、实时 | 保留 | [3B](../coverage.md#L35) | 账号管理员 · 平台目录/连接器 | [Grok媒体 / 团队无资格](../m0/cases.txt#L122) | 能力分层 | 待补 |
| [F06](../../03-feature-matrix.md#L184) | Kimi 按量和 Coding 模式 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [Kimi两种计划 / 混用限额](../m0/cases.txt#L123) | 分开计量 | 待补 |
| [F07](../../03-feature-matrix.md#L185) | 智谱 GLM 按量和 Coding 模式 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [智谱两种计划 / 未发布模型](../m0/cases.txt#L124) | 计划独立 | 待补 |
| [F08](../../03-feature-matrix.md#L186) | DeepSeek 多协议与思考字段 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [DeepSeek双协议 / 无价格](../m0/cases.txt#L125) | 拒绝无价调用 | 待补 |
| [F09](../../03-feature-matrix.md#L187) | MiniMax 按量和 Coding 模式 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [MiniMax两种计划 / 计划已过期](../m0/cases.txt#L126) | 过滤停用计划 | 待补 |
| [F10](../../03-feature-matrix.md#L188) | OpenCode Go、Zen、多模型协议选择 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [OpenCode模型 / 超计划范围](../m0/cases.txt#L127) | 仅发布可用模型 | 待补 |
| [F11](../../03-feature-matrix.md#L189) | TypeSafe / Jev | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [安全模型 / 错误操作类型](../m0/cases.txt#L128) | 安全检测独立 | 待补 |
| [F12](../../03-feature-matrix.md#L190) | Command Code | 简化 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [Command模型 / 未知平台能力](../m0/cases.txt#L129) | 保留平台限制 | 待补 |
| [F13](../../03-feature-matrix.md#L191) | Cline 按量及订阅模型 | 简化 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [Cline订阅 / 越计划调用](../m0/cases.txt#L130) | 区分计费模式 | 待补 |
| [F14](../../03-feature-matrix.md#L192) | Ollama Cloud 两种额度模式及自适应协议 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [云端模型 / 禁用模型](../m0/cases.txt#L131) | 公开能力匹配 | 待补 |
| [F15](../../03-feature-matrix.md#L193) | 自定义上游、直接调用凭证、OAuth 与服务身份 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [自定义上游 / 未声明必需能力](../m0/cases.txt#L132) | 只发布显式能力 | 待补 |
| [F16](../../03-feature-matrix.md#L194) | Bedrock 签名、模型映射和事件流 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [标准托管接入 / 缺少区域](../m0/cases.txt#L133) | 不输出授权材料 | 待补 |
| [F17](../../03-feature-matrix.md#L195) | Anthropic 标准授权链接与授权码交换 | 保留 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [授权回调 / 来源不匹配](../m0/cases.txt#L134) | 绑定一次 | [integrations](../../../tools/m1/integrations.py) |
| [F18](../../03-feature-matrix.md#L196) | 专用一次性设置授权的创建和交换 | 简化 | [3A](../coverage.md#L34) | 账号管理员 · 平台目录/连接器 | [设置授权 / 已消费流程](../m0/cases.txt#L135) | 不重复创建 | 待补 |
| [F19](../../03-feature-matrix.md#L197) | Cookie 代登录及由此换取授权 | 删除 | [5B](../coverage.md#L76) | 账号管理员 · 平台目录/连接器 | [标准重绑 / 旧代登录](../m0/cases.txt#L136) | 解除旧关联 | 待补 |
| [F20](../../03-feature-matrix.md#L198) | OpenAI 授权、交换、刷新、按账号刷新与建号 | 保留 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [授权刷新 / 并发过期刷新](../m0/cases.txt#L137) | 单写新版本 | [integrations](../../../tools/m1/integrations.py) |
| [F21](../../03-feature-matrix.md#L199) | 通过 Codex 专用个人授权建号 | 简化 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [绑定个人计划 / 组织不符](../m0/cases.txt#L138) | 保持账号范围 | [p1](../../../tools/m1/p1.py) |
| [F22](../../03-feature-matrix.md#L200) | 导入现成 Codex 会话 | 删除 | [5B](../coverage.md#L76) | 账号管理员 · 平台目录/连接器 | [重新授权 / 导入现有会话](../m0/cases.txt#L139) | 清理旧关联 | 待补 |
| [F23](../../03-feature-matrix.md#L201) | OpenAI 配额读取和刷新 | 保留 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [读取配额 / 过期快照](../m0/cases.txt#L140) | 标记采样时点 | 待补 |
| [F24](../../03-feature-matrix.md#L202) | 上游手工额度重置、Claude 重置权益查询和兑换 | 简化 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [确认重置 / 未确认操作](../m0/cases.txt#L141) | 审计变更 | 待补 |
| [F25](../../03-feature-matrix.md#L203) | 自动消耗上游额度重置权益 | 删除 | [5B](../coverage.md#L77) | 账号管理员 · 平台目录/连接器 | [人工确认 / 自动重置](../m0/cases.txt#L142) | 无自动消耗 | 待补 |
| [F26](../../03-feature-matrix.md#L204) | 上游推荐资格刷新与发邀请 | 删除 | [5B](../coverage.md#L77) | 账号管理员 · 平台目录/连接器 | [跳转供应商邀请 / 后台代邀](../m0/cases.txt#L143) | 不产生邀请 | 待补 |
| [F27](../../03-feature-matrix.md#L205) | Gemini 授权链接、交换、授权能力检测 | 保留 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [Gemini授权 / 回调过期](../m0/cases.txt#L144) | 绑定唯一来源 | [integrations](../../../tools/m1/integrations.py) |
| [F28](../../03-feature-matrix.md#L206) | Antigravity 授权、交换、刷新和默认模型映射 | 简化 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [授权后刷新 / 重复回调](../m0/cases.txt#L145) | 只写一次 | 待补 |
| [F29](../../03-feature-matrix.md#L207) | Grok 授权能力、链接、交换、刷新、建号、核对和运行自检 | 简化 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [Grok接入 / 授权能力不足](../m0/cases.txt#L146) | 屏蔽不可用功能 | 待补 |
| [F30](../../03-feature-matrix.md#L208) | Grok 密码代登录、现成 SSO 会话校验或转换 | 删除 | [5B](../coverage.md#L76) | 账号管理员 · 平台目录/连接器 | [重新绑定 / 旧代登录](../m0/cases.txt#L147) | 关闭旧入口 | 待补 |
| [F31](../../03-feature-matrix.md#L209) | Grok 配额读取、重置和媒体资格 | 简化 | [3B](../coverage.md#L35) | 账号管理员 · 平台目录/连接器 | [读取团队配额 / 越团队](../m0/cases.txt#L148) | 仅本团队 | 待补 |
| [F32](../../03-feature-matrix.md#L210) | 国内供应商计划额度与余额查询 | 保留 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [更新余额样本 / 来源超时](../m0/cases.txt#L149) | 未知不作零 | 待补 |
| [F33](../../03-feature-matrix.md#L211) | Ollama Cloud 用量策略、读取、自动和手动刷新 | 简化 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [同步云端额度 / 过期数据](../m0/cases.txt#L150) | 显示时点 | 待补 |
| [F34](../../03-feature-matrix.md#L212) | 保存及移除 Ollama Cloud 网页会话 | 删除 | [5B](../coverage.md#L76) | 账号管理员 · 平台目录/连接器 | [迁移授权 / 旧会话导入](../m0/cases.txt#L151) | 停止旧刷新 | 待补 |
| [F35](../../03-feature-matrix.md#L213) | OpenCode Go 用量设置、读取、自动和手动刷新 | 简化 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [读取计划用量 / 无资格](../m0/cases.txt#L152) | 不使用旧样本授权 | 待补 |
| [F36](../../03-feature-matrix.md#L214) | 授权缓存、主动续期、刷新互斥、撤销与失效 | 保留 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [失效授权缓存 / 旧版本写回](../m0/cases.txt#L153) | 不能复活 | [integrations](../../../tools/m1/integrations.py) |
| [F37](../../03-feature-matrix.md#L215) | 从平台规格构建前端内置目录和一致性测试 | 保留 | [3A](../coverage.md#L36) | 账号管理员 · 平台目录/连接器 | [构建目录 / 未知必需字段](../m0/cases.txt#L154) | 拒绝发布 | 待补 |
| [N01](../../03-feature-matrix.md#L223) | 账号列表、查询、详情、创建、编辑和删除 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [筛选本组账号 / 查他组](../m0/cases.txt#L156) | 仅见授权列 | [browser](../../../tools/m1/browser.py) |
| [N02](../../03-feature-matrix.md#L224) | 复制账号、混合渠道检查 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [复制配置 / 复制私密字段](../m0/cases.txt#L157) | 新账号单独授权 | [protocol](../../../tools/m1/protocol.py) |
| [N03](../../03-feature-matrix.md#L225) | 批量新建、批改、删除和清错 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [两行批量创建 / 一行无效](../m0/cases.txt#L158) | 逐行回报 | [browser](../../../tools/m1/browser.py)、[operations](../../../tools/m1/operations.py) |
| [N04](../../03-feature-matrix.md#L226) | 账号导入、导出与批量更新授权 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [导入非敏感配置 / 未知必填项](../m0/cases.txt#L159) | 先预览再生效 | 待补 |
| [N05](../../03-feature-matrix.md#L227) | CRS 同步与预览 | 简化 | [5A](../coverage.md#L38) | 账号管理员 · 账号页/探测任务 | [预览旧源 / 重复导入](../m0/cases.txt#L160) | 同源映射唯一 | 待补 |
| [N06](../../03-feature-matrix.md#L228) | 账号连通性测试、故障恢复、清除错误 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [单账号测试 / 禁用账号](../m0/cases.txt#L161) | 主动记录分列 | [integrations](../../../tools/m1/integrations.py) |
| [N07](../../03-feature-matrix.md#L229) | 单个与批量刷新授权、写入新授权、隐私状态、套餐层级刷新 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [两账号刷新 / 单项超时](../m0/cases.txt#L162) | 只重试失败项 | [integrations](../../../tools/m1/integrations.py) |
| [N08](../../03-feature-matrix.md#L230) | 单账号统计、用量、今日统计、批量用量和今日数据 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [按账号查询 / 越权成本](../m0/cases.txt#L163) | 限定可见列 | 待补 |
| [N09](../../03-feature-matrix.md#L231) | 解除限流、重置内部配额、查看及清除临时停用、设置可调度 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [清除人工限流 / 仍有授权故障](../m0/cases.txt#L164) | 不消除其他原因 | 待补 |
| [N10](../../03-feature-matrix.md#L232) | 上游模型列表、同步预览与应用 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [刷新模型目录 / 拉取失败](../m0/cases.txt#L165) | 保留最后成功版本 | 待补 |
| [N11](../../03-feature-matrix.md#L233) | 创建影子账号、显示母账号和额度维度 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [创建子账号 / 形成父子环](../m0/cases.txt#L166) | 共用指定容量 | 待补 |
| [N12](../../03-feature-matrix.md#L234) | 上游费率、成本探测配置、批量探测、组预览、单账号开关和执行 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [探测成本 / 未授权组](../m0/cases.txt#L167) | 预览不改费率 | 待补 |
| [N13](../../03-feature-matrix.md#L235) | 定时测试计划、修改、删除、结果和按账号查询 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [新增测试计划 / 无效周期](../m0/cases.txt#L168) | 记录下次运行 | 待补 |
| [N14](../../03-feature-matrix.md#L236) | 代理列表、详情、增改删、批量和全量选择 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [绑定可用代理 / 越组代理](../m0/cases.txt#L169) | 仅指定账号变化 | 待补 |
| [N15](../../03-feature-matrix.md#L237) | 代理导入与导出 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [导出代理 / 包含敏感字段](../m0/cases.txt#L170) | 仅公开配置 | 待补 |
| [N16](../../03-feature-matrix.md#L238) | 代理连通、质量、统计、关联账号、自动选择 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [探测代理 / 不允许目标](../m0/cases.txt#L171) | 诊断单独留痕 | 待补 |
| [N17](../../03-feature-matrix.md#L239) | 代理到期、受控回退和恢复原代理 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [到期切换 / 禁止直连](../m0/cases.txt#L172) | 遵守回退策略 | 待补 |
| [N18](../../03-feature-matrix.md#L240) | 账号级请求头覆盖和变量 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [配置允许请求头 / 改写受保护头](../m0/cases.txt#L173) | 仅白名单生效 | 待补 |
| [N19](../../03-feature-matrix.md#L241) | TLS 指纹模板增删改查、模拟客户端身份 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [绑定有效握手模板 / 引用缺失模板](../m0/cases.txt#L174) | 保留出口和证书校验 | [adaptation](../../../tools/m1/adaptation.py) |
| [N20](../../03-feature-matrix.md#L242) | 平台与账号暂停阈值、窗口成本、RPM、过期自动停用 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [设置暂停阈值 / 负阈值](../m0/cases.txt#L175) | 标出原因和期限 | [p1](../../../tools/m1/p1.py) |
| [N21](../../03-feature-matrix.md#L243) | 认证失败、过载、限流、模型级封锁、健康熔断、代理流异常隔离 | 简化 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [授权失败恢复 / 仅探测成功](../m0/cases.txt#L176) | 未复验不恢复 | [p1](../../../tools/m1/p1.py) |
| [N22](../../03-feature-matrix.md#L244) | 影子账号共享授权故障、独立额度冷却 | 保留 | [3A](../coverage.md#L37) | 账号管理员 · 账号页/探测任务 | [父级授权失效 / 单独启用子级](../m0/cases.txt#L177) | 同源停用 | 待补 |
| [R01](../../03-feature-matrix.md#L252) | 组列表、全量选择、详情、新增、修改、删除 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [新建组 / 重名冲突](../m0/cases.txt#L179) | 组范围独立 | [migrate](../../../tools/m1/migrate.py)、[verify](../../../tools/m1/verify.py) |
| [R02](../../03-feature-matrix.md#L253) | 组复制、排序及关联凭证 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [复制组 / 复制原授权](../m0/cases.txt#L180) | 独立版本 | 待补 |
| [R03](../../03-feature-matrix.md#L254) | 使用与容量汇总、组统计、Live 能力 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [查询容量 / 越组汇总](../m0/cases.txt#L181) | 按主体去重 | 待补 |
| [R04](../../03-feature-matrix.md#L255) | 分组模型白名单、可选模型、支持范围 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [模型白名单 / 不在名单](../m0/cases.txt#L182) | 候选受限 | 待补 |
| [R05](../../03-feature-matrix.md#L256) | Composite 路由增删改查与匹配预览 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [配置组合路由 / 循环引用](../m0/cases.txt#L183) | 发布前拒绝 | 待补 |
| [R06](../../03-feature-matrix.md#L257) | 归属推断、多平台候选池、平台优先级、显式路由冲突 | 简化 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [解析公开模型 / 歧义归属](../m0/cases.txt#L184) | 显式消歧 | 待补 |
| [R07](../../03-feature-matrix.md#L258) | 按模型绑定账号、客户端专属组、非法请求或不匹配的回退组 | 简化 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [绑定模型账号 / 越组绑定](../m0/cases.txt#L185) | 只返回关联候选 | [boundaries](../../../tools/m1/boundaries.py) |
| [R08](../../03-feature-matrix.md#L259) | 无分组凭证调度、全局默认回退模型 | 简化 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [调用默认组 / 无默认授权](../m0/cases.txt#L186) | 不越组 | 待补 |
| [R09](../../03-feature-matrix.md#L260) | 组内用户倍率、批量调整和清除 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [设置用户倍率 / 负倍率](../m0/cases.txt#L187) | 展示生效值 | 待补 |
| [R10](../../03-feature-matrix.md#L261) | 用户组 RPM 覆盖、清空恢复默认 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [设置RPM覆盖 / 无权修改](../m0/cases.txt#L188) | 独立用户限制保留 | 待补 |
| [R11](../../03-feature-matrix.md#L262) | 渠道列表、详情、新增、维护、删除与组绑定 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [读取渠道列表 / 私有成本列](../m0/cases.txt#L189) | 只显授权范围 | [migrate](../../../tools/m1/migrate.py) |
| [R12](../../03-feature-matrix.md#L263) | 渠道模型映射、可用模型限制、价格查询与模型同步 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [配置模型映射 / 未知目标](../m0/cases.txt#L190) | 保留请求名 | 待补 |
| [R13](../../03-feature-matrix.md#L264) | Messages 分派、默认映射、OAuth 限制、隐私要求、媒体与实时开关 | 简化 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [消息分派 / 协议不兼容](../m0/cases.txt#L191) | 仅适配方向入选 | [boundaries](../../../tools/m1/boundaries.py)、[browser](../../../tools/m1/browser.py) |
| [R14](../../03-feature-matrix.md#L265) | 客户端版本上下限、版本同步、兼容能力名单 | 简化 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [允许版本上界 / 版本过低](../m0/cases.txt#L192) | 明示不支持 | 待补 |
| [R15](../../03-feature-matrix.md#L266) | 客户端指纹统一、身份伪装、特定客户端签名和隐式日期改写 | 保留 | [3A](../coverage.md#L39) | 分组管理员 · 路由配置页 | [模拟受控客户端 / 请求禁用能力](../m0/cases.txt#L193) | 换号重建身份与签名 | [adaptation](../../../tools/m1/adaptation.py) |
| [R16](../../03-feature-matrix.md#L267) | 组、模型、账号候选快照与变更事件、重建及受控回源 | 保留 | [3A](../coverage.md#L40) | 调用者 · 网关/调度器 | [重建快照 / 旧事件迟到](../m0/cases.txt#L195) | 版本单调 | [boundaries](../../../tools/m1/boundaries.py)、[p1](../../../tools/m1/p1.py) |
| [R17](../../03-feature-matrix.md#L268) | 粘性、上一响应、调用历史、父子账号亲和、跨端点续接 | 保留 | [3A](../coverage.md#L40) | 调用者 · 网关/调度器 | [续接原账号 / 强归属停用](../m0/cases.txt#L196) | 不偷偷转发 | 待补 |
| [R18](../../03-feature-matrix.md#L269) | 多层选号、高级打分、加权粘性、低成本与订阅优先 | 简化 | [3A](../coverage.md#L40) | 调用者 · 网关/调度器 | [同分两候选 / 无可用候选](../m0/cases.txt#L197) | 排序可重放 | [verify](../../../tools/m1/verify.py) |
| [R19](../../03-feature-matrix.md#L270) | 利润门槛、安全缓冲、成本预览与抢槽后复核 | 保留 | [3A](../coverage.md#L40) | 调用者 · 网关/调度器 | [边界利润准入 / 抢槽后成本上升](../m0/cases.txt#L198) | 再验门槛 | 待补 |
| [R20](../../03-feature-matrix.md#L271) | 用户槽、账号槽、队列长度、限时等待、心跳与到期清理 | 保留 | [1D](../coverage.md#L41) | 调用者 · 网关/调度器 | [最后一槽竞争 / 排队超时](../m0/cases.txt#L199) | 仅一持有者 | [verify](../../../tools/m1/verify.py)、[streams](../../../tools/m1/streams.py) |
| [R21](../../03-feature-matrix.md#L272) | 调用凭证并发观测、Live 与 WS 入站租约、会话抢占 | 简化 | [3B](../coverage.md#L42) | 调用者 · 网关/调度器 | [普通流和长连接 / 共享容量已满](../m0/cases.txt#L200) | 按容量主体统计 | [long_stream](../../../tools/m1/long_stream.py)、[failover](../../../tools/m1/failover.py)、[streams](../../../tools/m1/streams.py)、[protocol](../../../tools/m1/protocol.py) |
| [R22](../../03-feature-matrix.md#L273) | 账号消息串行队列、按 RPM 自适应延迟 | 简化 | [3A](../coverage.md#L40) | 调用者 · 网关/调度器 | [同账号串行 / 等待取消](../m0/cases.txt#L201) | 退出队列 | [streams](../../../tools/m1/streams.py) |
| [R23](../../03-feature-matrix.md#L274) | 排除已失败账号、切号预算、重试等待与断流处理 | 保留 | [1D](../coverage.md#L41) | 调用者 · 网关/调度器 | [未受理后切号 / 已输出后切号](../m0/cases.txt#L202) | 单一来源 | [verify](../../../tools/m1/verify.py)、[streams](../../../tools/m1/streams.py) |
| [R24](../../03-feature-matrix.md#L275) | 流超时、首包超时、读取空闲、非流心跳和取消 | 简化 | [1D](../coverage.md#L41) | 调用者 · 网关/调度器 | [有效事件续期 / 仅心跳](../m0/cases.txt#L203) | 超时释放 | [long_stream](../../../tools/m1/long_stream.py)、[failover](../../../tools/m1/failover.py)、[streams](../../../tools/m1/streams.py) |
| [R25](../../03-feature-matrix.md#L276) | 入口体积、内存预算、冲突字段、上游响应限制和请求标识 | 保留 | [1D](../coverage.md#L41) | 调用者 · 网关/调度器 | [限内请求 / 解压超限](../m0/cases.txt#L204) | 超限不外呼 | 待补 |
| [R26](../../03-feature-matrix.md#L277) | 模型不可用诊断与定制无候选响应 | 简化 | [3A](../coverage.md#L39) | 调用者 · 网关/调度器 | [候选耗尽 / 披露私有诊断](../m0/cases.txt#L205) | 给公开原因 | 待补 |
| [R27](../../03-feature-matrix.md#L278) | 渠道级搜索模拟、Bedrock 兼容与展示响应模型 | 简化 | [3A](../coverage.md#L39) | 调用者 · 网关/调度器 | [授权搜索模拟 / 未允许引擎](../m0/cases.txt#L206) | 受控出站 | 待补 |
| [R28](../../03-feature-matrix.md#L279) | 调用凭证鉴权缓存失效、跨副本补偿与恢复健康 | 保留 | [1D](../coverage.md#L41) | 调用者 · 网关/调度器 | [撤回授权 / 旧缓存再准入](../m0/cases.txt#L207) | 不签发旧权限 | 待补 |
| [E01](../../03-feature-matrix.md#L287) | 余额或订阅准入、等待后复检、最低余额及固定收费 | 保留 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [足额准入 / 余额不足](../m0/cases.txt#L209) | 只冻结可用额 | [verify](../../../tools/m1/verify.py)、[reservation](../../../tools/m1/reservation.py)、[sustained](../../../tools/m1/sustained.py)、[finance](../../../tools/m1/finance.py) |
| [E02](../../03-feature-matrix.md#L288) | 简易模式、只记录用量与可选的凭证时间窗 | 简化 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [免计费策略 / 未获豁免](../m0/cases.txt#L210) | 显式记录策略 | 待补 |
| [E03](../../03-feature-matrix.md#L289) | 总配额、到期、5 小时、1 日、7 日窗口与 RPM | 保留 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [临界配额 / 超出一个原子](../m0/cases.txt#L211) | 单次占用 | [migrate](../../../tools/m1/migrate.py)、[reservation](../../../tools/m1/reservation.py)、[segments](../../../tools/m1/segments.py)、[sustained](../../../tools/m1/sustained.py)、[streams](../../../tools/m1/streams.py)、[finance](../../../tools/m1/finance.py) |
| [E04](../../03-feature-matrix.md#L290) | 在途估算、预留、续期、引用交接、释放 | 保留 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [两笔在途估算 / 第二笔超额](../m0/cases.txt#L212) | 不超卖 | [migrate](../../../tools/m1/migrate.py)、[reservation](../../../tools/m1/reservation.py)、[segments](../../../tools/m1/segments.py)、[sustained](../../../tools/m1/sustained.py)、[long_stream](../../../tools/m1/long_stream.py)、[streams](../../../tools/m1/streams.py)、[finance](../../../tools/m1/finance.py) |
| [E05](../../03-feature-matrix.md#L291) | 文本输入输出、缓存创建与读取、不同缓存时长、显式存储费用 | 保留 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [文本输入输出 / 缺计量](../m0/cases.txt#L213) | 分列单位 | [browser](../../../tools/m1/browser.py)、[segments](../../../tools/m1/segments.py)、[finance](../../../tools/m1/finance.py) |
| [E06](../../03-feature-matrix.md#L292) | 按次、Token 区间、长上下文、阶梯价格 | 保留 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [按次成功 / 失败重放](../m0/cases.txt#L214) | 一次收费 | [finance](../../../tools/m1/finance.py) |
| [E07](../../03-feature-matrix.md#L293) | 分组与渠道定价、LiteLLM 目录、内置价格、更新回退 | 简化 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [渠道定价 / 版本过期](../m0/cases.txt#L215) | 固化报价 | [finance](../../../tools/m1/finance.py) |
| [E08](../../03-feature-matrix.md#L294) | 请求名、上游名、渠道映射名或响应名计价 | 保留 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [两个模型名 / 映射无价格](../m0/cases.txt#L216) | 记录定价依据 | 待补 |
| [E09](../../03-feature-matrix.md#L295) | 分组高峰时段、渠道分时、工作日和时区 | 保留 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [跨高峰换号 / 无时区规则](../m0/cases.txt#L217) | 使用锁定时点 | 待补 |
| [E10](../../03-feature-matrix.md#L296) | Fast、Flex、Ultrafast、免费或强制档位、推理强度限制和倍率 | 简化 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [加速档 / 降档仍收原价](../m0/cases.txt#L218) | 按生效档 | [browser](../../../tools/m1/browser.py)、[segments](../../../tools/m1/segments.py)、[finance](../../../tools/m1/finance.py) |
| [E11](../../03-feature-matrix.md#L297) | 图片张数、尺寸、图像输入输出、独立倍率、批量折扣 | 保留 | [3B](../coverage.md#L49) | 计费服务 · 报价/结算 | [两张成品 / 一张失败](../m0/cases.txt#L219) | 按确认张数 | [media](../../../tools/m1/media.py) |
| [E12](../../03-feature-matrix.md#L298) | 视频按模型、分辨率、时长和独立倍率收费 | 保留 | [3B](../coverage.md#L49) | 计费服务 · 报价/结算 | [两段视频 / 未知时长](../m0/cases.txt#L220) | 未知待核 | 待补 |
| [E13](../../03-feature-matrix.md#L299) | 搜索次数、每千次费率、语音时长、字符量和实时音频 | 保留 | [3B](../coverage.md#L49) | 计费服务 · 报价/结算 | [搜索两次 / 重复事件](../m0/cases.txt#L221) | 只计实际次数 | 待补 |
| [E14](../../03-feature-matrix.md#L300) | 账号成本倍率、独立统计价格、渠道成本区间及上下游差额 | 保留 | [2A](../coverage.md#L48) | 计费服务 · 报价/结算 | [账号成本倍率 / 用户查看内部成本](../m0/cases.txt#L222) | 成本与应付分离 | [verify](../../../tools/m1/verify.py) |
| [E15](../../03-feature-matrix.md#L301) | 命令量化、计费指纹、去重与归档、批量合并写入 | 保留 | [2B](../coverage.md#L50) | 计费服务 · 报价/结算 | [重放同命令 / 同号异载](../m0/cases.txt#L223) | 归档后仍去重 | [migrate](../../../tools/m1/migrate.py)、[finance](../../../tools/m1/finance.py) |
| [E16](../../03-feature-matrix.md#L302) | 缺少稳定命令时走旧扣费分支、付费任务抽样或溢出丢弃 | 删除 | [5B](../coverage.md#L78) | 计费服务 · 报价/结算 | [走稳定命令 / 无命令旁路](../m0/cases.txt#L224) | 禁止旧扣费 | 待补 |
| [E17](../../03-feature-matrix.md#L303) | 余额及授权缓存、订阅失效广播、平台用量异步写回 | 简化 | [2B](../coverage.md#L50) | 计费服务 · 报价/结算 | [刷新余额缓存 / 旧版本覆盖](../m0/cases.txt#L225) | 以账本为准 | [migrate](../../../tools/m1/migrate.py)、[quota_cut](../../../tools/m1/quota_cut.py) |
| [E18](../../03-feature-matrix.md#L304) | 余额不足、账号额度和订阅到期通知 | 保留 | [2B](../coverage.md#L50) | 计费服务 · 报价/结算 | [触发余额通知 / 同一窗口重发](../m0/cases.txt#L226) | 不改余额 | 待补 |
| [E19](../../03-feature-matrix.md#L305) | 管理订阅列表、详情、进度、按组或用户查询 | 保留 | [2B](../coverage.md#L50) | 权益管理员 · 订阅/兑换页 | [查询组内订阅 / 他组订阅](../m0/cases.txt#L228) | 按权限汇总 | 待补 |
| [E20](../../03-feature-matrix.md#L306) | 分配、批量分配、续期、按天调整 | 保留 | [2B](../coverage.md#L50) | 权益管理员 · 订阅/兑换页 | [分配套餐 / 重复分配](../m0/cases.txt#L229) | 仅一笔权益 | [finance](../../../tools/m1/finance.py) |
| [E21](../../03-feature-matrix.md#L307) | 重置指定配额窗口、批量延长或重置、批量撤销或恢复 | 保留 | [2B](../coverage.md#L50) | 权益管理员 · 订阅/兑换页 | [重置当前窗口 / 使用过时代次](../m0/cases.txt#L230) | 原代次仍可结算 | [failover](../../../tools/m1/failover.py)、[streams](../../../tools/m1/streams.py) |
| [E22](../../03-feature-matrix.md#L308) | 撤销与恢复订阅、旧删除入口 | 简化 | [2B](../coverage.md#L50) | 权益管理员 · 订阅/兑换页 | [恢复被撤订阅 / 已终止权益](../m0/cases.txt#L231) | 不重复发放 | 待补 |
| [E23](../../03-feature-matrix.md#L309) | 日、周、月窗口启动与推进、到期任务和维护队列 | 保留 | [2B](../coverage.md#L50) | 权益管理员 · 订阅/兑换页 | [日切推进 / 重复推进](../m0/cases.txt#L232) | 代次唯一 | [migrate](../../../tools/m1/migrate.py)、[segments](../../../tools/m1/segments.py)、[finance](../../../tools/m1/finance.py) |
| [E24](../../03-feature-matrix.md#L310) | 余额、并发、订阅、邀请四类兑换，生成与直接发放 | 保留 | [4B](../coverage.md#L51) | 权益管理员 · 订阅/兑换页 | [直接发放 / 重复操作号](../m0/cases.txt#L233) | 仅一笔发放 | 待补 |
| [E25](../../03-feature-matrix.md#L311) | 兑换记录列表、详情、统计、导出、批量编辑、失效与删除 | 简化 | [4B](../coverage.md#L51) | 权益管理员 · 订阅/兑换页 | [查询兑换记录 / 越组查询](../m0/cases.txt#L234) | 只读不记账 | 待补 |
| [E26](../../03-feature-matrix.md#L312) | 优惠码列表、详情、创建、修改、删除、使用记录 | 保留 | [4B](../coverage.md#L51) | 权益管理员 · 订阅/兑换页 | [新增优惠 / 已过期优惠](../m0/cases.txt#L235) | 不额外赠送 | 待补 |
| [E27](../../03-feature-matrix.md#L313) | 服务档位按实际降档结算 | 保留 | [2A](../coverage.md#L48) | 结算服务 · 调用/异步任务 | [降档成功 / 仍用旧档](../m0/cases.txt#L237) | 按实际档次 | [segments](../../../tools/m1/segments.py) |
| [E28](../../03-feature-matrix.md#L314) | 不完整用量识别、成功响应的计量一致性 | 保留 | [2B](../coverage.md#L50) | 结算服务 · 调用/异步任务 | [成功但缺用量 / 当作零](../m0/cases.txt#L238) | 进入待核 | [verify](../../../tools/m1/verify.py)、[segments](../../../tools/m1/segments.py)、[failover](../../../tools/m1/failover.py)、[streams](../../../tools/m1/streams.py) |
| [E29](../../03-feature-matrix.md#L315) | Grok 视频异步完结计费、单次认领与失败释放 | 保留 | [3B](../coverage.md#L49) | 结算服务 · 调用/异步任务 | [视频完成 / 重复通知](../m0/cases.txt#L239) | 一次结算 | 待补 |
| [E30](../../03-feature-matrix.md#L316) | 正常使用后余额不足、在途删除凭证或账号 | 保留 | [2B](../coverage.md#L50) | 结算服务 · 调用/异步任务 | [在途删除账号 / 删除未决责任](../m0/cases.txt#L240) | 保留原账 | 待补 |
| [E31](../../03-feature-matrix.md#L317) | 批图冻结余额与可用额互转 | 保留 | [3B](../coverage.md#L49) | 结算服务 · 调用/异步任务 | [批图部分成功 / 重复解冻](../m0/cases.txt#L241) | 释放剩余 | 待补 |
| [Y01](../../03-feature-matrix.md#L325) | 购买入口、支付开关、收银信息、可售套餐、限额与帮助 | 保留 | [4B](../coverage.md#L52) | 购买者 · 收银页 | [读取可售方案 / 支付停用](../m0/cases.txt#L243) | 不产生订单 | [operations](../../../tools/m1/operations.py) |
| [Y02](../../03-feature-matrix.md#L326) | 充值与订阅下单、最低最高额、每日额度、待付上限、取消频控 | 保留 | [4B](../coverage.md#L52) | 购买者 · 收银页 | [边界金额下单 / 超过日限](../m0/cases.txt#L244) | 同号一单 | [browser](../../../tools/m1/browser.py)、[collections_lab](../../../tools/m1/collections_lab.py) |
| [Y03](../../03-feature-matrix.md#L327) | 充值倍率、手续费、兑换汇率、阶梯赠金或折扣、活动说明 | 保留 | [4B](../coverage.md#L52) | 购买者 · 收银页 | [阶梯赠送报价 / 错误汇率](../m0/cases.txt#L245) | 固化币种及总额 | 待补 |
| [Y04](../../03-feature-matrix.md#L328) | 用户验单、我的订单、详情与取消 | 保留 | [4B](../coverage.md#L52) | 购买者 · 收银页 | [恢复本人订单 / 他人订单](../m0/cases.txt#L246) | 只读不履约 | [collections_lab](../../../tools/m1/collections_lab.py) |
| [Y05](../../03-feature-matrix.md#L329) | 可退款渠道查询和用户申请退款 | 保留 | [4B](../coverage.md#L52) | 购买者 · 收银页 | [发起退款 / 超可退额](../m0/cases.txt#L247) | 登记未决 | [finance](../../../tools/m1/finance.py) |
| [Y06](../../03-feature-matrix.md#L330) | 二维码收银、结果页、受保护的支付恢复查询 | 保留 | [4B](../coverage.md#L52) | 购买者 · 收银页 | [返回原订单 / 伪报成功](../m0/cases.txt#L248) | 只读服务端状态 | [browser](../../../tools/m1/browser.py) |
| [Y07](../../03-feature-matrix.md#L331) | 按外部订单号匿名查单的旧兼容入口 | 删除 | [5B](../coverage.md#L79) | 购买者 · 收银页 | [登录后查单 / 匿名按号查询](../m0/cases.txt#L249) | 不披露状态 | 待补 |
| [Y08](../../03-feature-matrix.md#L332) | 微信支付授权、回调和收银恢复 | 保留 | [4B](../coverage.md#L52) | 购买者 · 收银页 | [支付授权返回 / 作为登录凭据](../m0/cases.txt#L250) | 恢复原单 | 待补 |
| [Y09](../../03-feature-matrix.md#L333) | 易支付两种通知方式和上游确认 | 保留 | [4B](../coverage.md#L53) | 渠道 · 支付通知/主动查单 | [易支付双通知 / 金额不符](../m0/cases.txt#L252) | 交易去重 | [collections_lab](../../../tools/m1/collections_lab.py) |
| [Y10](../../03-feature-matrix.md#L334) | 支付宝下单、扫码、移动预下单、通知 | 保留 | [4B](../coverage.md#L53) | 渠道 · 支付通知/主动查单 | [支付宝预下单 / 错误商户](../m0/cases.txt#L253) | 确认实例 | [collections_lab](../../../tools/m1/collections_lab.py) |
| [Y11](../../03-feature-matrix.md#L335) | 微信支付下单、原生码、JSAPI 及通知 | 保留 | [4B](../coverage.md#L53) | 渠道 · 支付通知/主动查单 | [微信原生通知 / 未核实来源](../m0/cases.txt#L254) | 不重复发放 | [browser](../../../tools/m1/browser.py)、[collections_lab](../../../tools/m1/collections_lab.py) |
| [Y12](../../03-feature-matrix.md#L336) | Stripe 收银、弹窗返回及通知 | 简化 | [4B](../coverage.md#L53) | 渠道 · 支付通知/主动查单 | [Stripe组件返回 / 仅浏览器成功](../m0/cases.txt#L255) | 等待核实 | [collections_lab](../../../tools/m1/collections_lab.py) |
| [Y13](../../03-feature-matrix.md#L337) | Airwallex 组件收银及通知 | 保留 | [4B](../coverage.md#L53) | 渠道 · 支付通知/主动查单 | [Airwallex通知 / 交易归属冲突](../m0/cases.txt#L256) | 保留未决 | [collections_lab](../../../tools/m1/collections_lab.py) |
| [Y14](../../03-feature-matrix.md#L338) | 管理支付概览和统计 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [查询当日统计 / 越权汇总](../m0/cases.txt#L258) | 退款分列 | 待补 |
| [Y15](../../03-feature-matrix.md#L339) | 支付配置、展示方式、来源实例、商品文案与超时 | 简化 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [配置可售商品 / 未绑定实例](../m0/cases.txt#L259) | 不发布 | 待补 |
| [Y16](../../03-feature-matrix.md#L340) | 管理订单列表、详情、取消和履约重试 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [重试未履约订单 / 已履约订单](../m0/cases.txt#L260) | 一次发放 | [operations](../../../tools/m1/operations.py)、[collections_lab](../../../tools/m1/collections_lab.py) |
| [Y17](../../03-feature-matrix.md#L341) | 管理退款、部分退款、退款查询、扣回与失败恢复 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [两次部分退款 / 未决额已占满](../m0/cases.txt#L261) | 不超退 | [migrate](../../../tools/m1/migrate.py)、[finance](../../../tools/m1/finance.py) |
| [Y18](../../03-feature-matrix.md#L342) | 套餐列表、新增、修改和下架 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [下架套餐 / 旧报价新下单](../m0/cases.txt#L262) | 保留原单快照 | 待补 |
| [Y19](../../03-feature-matrix.md#L343) | 支付实例管理、启停、通道限额和负载选择 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [停用实例 / 新单仍选择](../m0/cases.txt#L263) | 历史查单可用 | 待补 |
| [Y20](../../03-feature-matrix.md#L344) | 到期取消、主动查单、迟到通知、履约租约与审计 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [取消后到账 / 直接丢弃](../m0/cases.txt#L264) | 到账有处置 | [collections_lab](../../../tools/m1/collections_lab.py) |
| [Y21](../../03-feature-matrix.md#L345) | 通过内部兑换码充值、依靠订阅备注推断履约 | 删除 | [5B](../coverage.md#L78) | 财务管理员 · 经营页/对账 | [按交易事实履约 / 从备注推断](../m0/cases.txt#L265) | 关闭旧旁路 | 待补 |
| [Y22](../../03-feature-matrix.md#L346) | 站内邀请绑定、返利比例、有效期、冻结、按被邀请人封顶和管理充值奖励 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [绑定邀请 / 自我邀请](../m0/cases.txt#L266) | 冻结期保留 | [migrate](../../../tools/m1/migrate.py) |
| [Y23](../../03-feature-matrix.md#L347) | 邀请、返利、转出三类记录及默认导航 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [查转出记录 / 跨主体查询](../m0/cases.txt#L267) | 分类核对 | [migrate](../../../tools/m1/migrate.py) |
| [Y24](../../03-feature-matrix.md#L348) | 返利用户列表、查找、概览、批量比例、专属邀请码和重置 | 简化 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [批量修改比例 / 超比例限制](../m0/cases.txt#L268) | 逐项审计 | 待补 |
| [Y25](../../03-feature-matrix.md#L349) | 线下提现登记 | 保留 | [4B](../coverage.md#L54) | 财务管理员 · 经营页/对账 | [登记线下提现 / 重复登记](../m0/cases.txt#L269) | 一笔扣回 | 待补 |
| [J01](../../03-feature-matrix.md#L357) | 管理合规状态与确认 | 保留 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [确认当前版本 / 旧版本](../m0/cases.txt#L271) | 记录主体 | [integrations](../../../tools/m1/integrations.py) |
| [J02](../../03-feature-matrix.md#L358) | 管理审计列表、详情、保留策略 | 保留 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [查询审计 / 非授权字段](../m0/cases.txt#L272) | 最小披露 | [integrations](../../../tools/m1/integrations.py) |
| [J03](../../03-feature-matrix.md#L359) | 即时清空管理审计 | 删除 | [5B](../coverage.md#L80) | 合规管理员 · 审计与审核页 | [到期受控清理 / 立即清空](../m0/cases.txt#L273) | 保留处置依据 | 待补 |
| [J04](../../03-feature-matrix.md#L360) | 风控引擎、检测模型、阈值、抽样、组范围、排除账号和运行状态 | 简化 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [设置分组抽样 / 阈值越界](../m0/cases.txt#L274) | 只影响目标组 | 待补 |
| [J05](../../03-feature-matrix.md#L361) | 风控上游测试、日志、命中通知、累计封禁与解封 | 保留 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [单次测试 / 超预算探测](../m0/cases.txt#L275) | 记录检测结果 | 待补 |
| [J06](../../03-feature-matrix.md#L362) | 关键词、命中摘要预检、单项或全部清除 | 简化 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [关键词预检 / 非授权清除](../m0/cases.txt#L276) | 预检不改库 | 待补 |
| [J07](../../03-feature-matrix.md#L363) | 文字、图像、独立安全模型和 TypeSafe 检测 | 保留 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [图文检测 / 未声明图片能力](../m0/cases.txt#L277) | 分开记录检测 | 待补 |
| [J08](../../03-feature-matrix.md#L364) | 特定安全策略触发的会话阻断、豁免与有效期 | 简化 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [受限豁免 / 过期豁免](../m0/cases.txt#L278) | 按会话阻断 | 待补 |
| [J09](../../03-feature-matrix.md#L365) | 提示审核配置、端点验证、审核范围、扫描器和运行队列 | 简化 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [验证审核端点 / 未允许出站](../m0/cases.txt#L279) | 不发布失败配置 | 待补 |
| [J10](../../03-feature-matrix.md#L366) | 提示审核事件列表、详情、删除、批量与筛选预览清理 | 保留 | [4A](../coverage.md#L60) | 合规管理员 · 审计与审核页 | [批量删除事件 / 越保留范围](../m0/cases.txt#L280) | 逐项留痕 | 待补 |
| [J11](../../03-feature-matrix.md#L367) | 面板公共、用户、重操作限流及管理员豁免配置 | 保留 | [4A](../coverage.md#L60) | 网关服务 · 入口中间件 | [限内请求 / 超限](../m0/cases.txt#L282) | 独立拒绝计数 | 待补 |
| [J12](../../03-feature-matrix.md#L368) | CORS、安全头、内容安全策略、可信代理与来源地址 | 保留 | [1D](../coverage.md#L61) | 网关服务 · 入口中间件 | [允许站点 / 非信任来源](../m0/cases.txt#L283) | 仅返回许可头 | 待补 |
| [J13](../../03-feature-matrix.md#L369) | 上游 URL、测试端点、重定向和响应头约束 | 保留 | [1D](../coverage.md#L61) | 网关服务 · 入口中间件 | [允许目标 / 非授权重定向](../m0/cases.txt#L284) | 不跟随 | 待补 |
| [J14](../../03-feature-matrix.md#L370) | 控制面写入幂等、操作冲突与过期记录清理 | 保留 | [1D](../coverage.md#L61) | 网关服务 · 入口中间件 | [重复同意图 / 同号异载](../m0/cases.txt#L285) | 只提交一次 | [verify](../../../tools/m1/verify.py)、[operations](../../../tools/m1/operations.py) |
| [J15](../../03-feature-matrix.md#L371) | Claude 与 Bedrock 安全拦截识别及内容违规归因 | 保留 | [4A](../coverage.md#L60) | 网关服务 · 入口中间件 | [识别内容阻断 / 当作账号故障](../m0/cases.txt#L286) | 内容与健康分列 | 待补 |
| [O01](../../03-feature-matrix.md#L379) | 管理用量列表、统计、用户和凭证搜索 | 保留 | [2B](../coverage.md#L62) | 运维人员 · 监控页/任务 | [筛选用量 / 未授权用户](../m0/cases.txt#L288) | 统计范围一致 | 待补 |
| [O02](../../03-feature-matrix.md#L380) | 用量清理任务建立、列表与取消、历史分区维护 | 简化 | [2B](../coverage.md#L62) | 运维人员 · 监控页/任务 | [取消清理 / 已执行部分回滚](../m0/cases.txt#L289) | 保留财务事实 | 待补 |
| [O03](../../03-feature-matrix.md#L381) | 运维概览、快照、健康分、实时与历史查询 | 保留 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [读取快照 / 过期样本](../m0/cases.txt#L290) | 标出水位 | 待补 |
| [O04](../../03-feature-matrix.md#L382) | 并发、用户并发、账号可用性、实时流量、WS 推送 QPS | 保留 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [查询并发 / 跨组聚合](../m0/cases.txt#L291) | 容量去重 | 待补 |
| [O05](../../03-feature-matrix.md#L383) | 吞吐趋势、延迟直方图、错误趋势与分布、OpenAI 用量统计 | 简化 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [汇总延迟 / 缺少样本](../m0/cases.txt#L292) | 未知不记零 | 待补 |
| [O06](../../03-feature-matrix.md#L384) | 告警规则增删改查、事件列表与详情、事件状态和静默 | 保留 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [告警触发 / 重复事件](../m0/cases.txt#L293) | 同窗去重 | 待补 |
| [O07](../../03-feature-matrix.md#L385) | 邮件通知、运行时告警、定时报表 | 简化 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [发送仿真通知 / 退订收件人](../m0/cases.txt#L294) | 无重复投递 | 待补 |
| [O08](../../03-feature-matrix.md#L386) | 日志级别动态修改和重置 | 简化 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [修改日志级别 / 非允许等级](../m0/cases.txt#L295) | 可恢复 | 待补 |
| [O09](../../03-feature-matrix.md#L387) | 高级运维、聚合和保留策略、过滤规则与指标阈值 | 简化 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [配置保留策略 / 短于规定期](../m0/cases.txt#L296) | 拒绝越界 | 待补 |
| [O10](../../03-feature-matrix.md#L388) | 综合错误、请求错误、关联上游错误、详情与解决状态 | 简化 | [2B](../coverage.md#L62) | 运维人员 · 监控页/任务 | [查请求错误 / 越权诊断](../m0/cases.txt#L297) | 关联尝试 | 待补 |
| [O11](../../03-feature-matrix.md#L389) | 入口拒绝、采集健康和鉴权缓存失效健康 | 保留 | [2B](../coverage.md#L62) | 运维人员 · 监控页/任务 | [入口拒绝统计 / 混入已准入分母](../m0/cases.txt#L298) | 分列计数 | [integrations](../../../tools/m1/integrations.py) |
| [O12](../../03-feature-matrix.md#L390) | 请求明细、上游上下文、耗时与重试归因 | 保留 | [2B](../coverage.md#L62) | 运维人员 · 监控页/任务 | [调用多次尝试 / 读取敏感正文](../m0/cases.txt#L299) | 按调用关联 | 待补 |
| [O13](../../03-feature-matrix.md#L391) | 系统日志查询、清理和写入健康 | 简化 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [清理过期日志 / 未到期审计](../m0/cases.txt#L300) | 留清理记录 | 待补 |
| [O14](../../03-feature-matrix.md#L392) | 主动渠道监控管理、复制、手工探测、历史 | 保留 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [手动探测 / 禁用目标](../m0/cases.txt#L301) | 主动样本独立 | 待补 |
| [O15](../../03-feature-matrix.md#L393) | 探测模板维护、引用查看和批量应用 | 简化 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [批量应用模板 / 引用过期](../m0/cases.txt#L302) | 逐项反馈 | 待补 |
| [O16](../../03-feature-matrix.md#L394) | 主动挑战、可用性、耗时、额度抓取、用户查看状态和历史 | 保留 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [挑战检测 / 超时](../m0/cases.txt#L303) | 明示未知 | 待补 |
| [O17](../../03-feature-matrix.md#L395) | 被动监控配置、分维度快照、模型矩阵、错误、用户统计 | 简化 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [被动聚合 / 主动探测混入](../m0/cases.txt#L304) | 使用真实样本 | 待补 |
| [O18](../../03-feature-matrix.md#L396) | 两版监控独立模式、分钟聚合、延迟分桶、汇总和补算 | 简化 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [分钟重算 / 重复时间桶](../m0/cases.txt#L305) | 只覆盖原桶 | 待补 |
| [O19](../../03-feature-matrix.md#L397) | 任务心跳、定时采集、聚合、清理和多实例互斥 | 保留 | [4A](../coverage.md#L63) | 运维人员 · 监控页/任务 | [多副本领取 / 旧持有者完成](../m0/cases.txt#L306) | 单次推进 | [p2_recovery](../../../tools/m1/p2_recovery.py) |
| [Z01](../../03-feature-matrix.md#L405) | 系统设置读写、公开投影、初始余额、并发、RPM、默认订阅和平台额度 | 简化 | [4A](../coverage.md#L64) | 站点管理员 · 设置与部署工具 | [更新单域 / 旧修订号](../m0/cases.txt#L308) | 仅目标域变化 | [browser](../../../tools/m1/browser.py)、[operations](../../../tools/m1/operations.py)、[collections_lab](../../../tools/m1/collections_lab.py) |
| [Z02](../../03-feature-matrix.md#L406) | SMTP 连通性、测试邮件、邮件队列 | 保留 | [4A](../coverage.md#L64) | 站点管理员 · 设置与部署工具 | [仿真邮件预检 / 目标不合规](../m0/cases.txt#L309) | 不改变配置 | [integrations](../../../tools/m1/integrations.py)、[submission](../../../tools/m1/submission.py)、[p1](../../../tools/m1/p1.py) |
| [Z03](../../03-feature-matrix.md#L407) | 按事件和语言查看、编辑、预览与恢复邮件模板 | 保留 | [4A](../coverage.md#L64) | 站点管理员 · 设置与部署工具 | [双语模板预览 / 未知变量](../m0/cases.txt#L310) | 不发送 | 待补 |
| [Z04](../../03-feature-matrix.md#L408) | 公告创建、详情、修改、删除、受众和已读统计 | 保留 | [4A](../coverage.md#L64) | 站点管理员 · 设置与部署工具 | [发布组内公告 / 非目标受众](../m0/cases.txt#L311) | 受众过滤 | 待补 |
| [Z05](../../03-feature-matrix.md#L409) | 数据管理代理健康与配置、来源配置集、激活 | 简化 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [检查备份代理 / 无权访问](../m0/cases.txt#L312) | 标记健康 | [backup](../../../tools/m1/backup.py)、[browser](../../../tools/m1/browser.py) |
| [Z06](../../03-feature-matrix.md#L410) | 对象存储配置集、激活与连通性测试 | 简化 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [切换存储配置 / 在用配置删除](../m0/cases.txt#L313) | 原对象可回读 | 待补 |
| [Z07](../../03-feature-matrix.md#L411) | 数据管理备份任务创建、记录、进度 | 简化 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [新建备份任务 / 重复领取](../m0/cases.txt#L314) | 一个产物 | 待补 |
| [Z08](../../03-feature-matrix.md#L412) | 图片对象存储的配置与测试 | 保留 | [3B](../coverage.md#L66) | 站点管理员 · 设置与部署工具 | [测试媒体存储 / 越权对象](../m0/cases.txt#L315) | 不留测试对象 | 待补 |
| [Z09](../../03-feature-matrix.md#L413) | 备份计划、立即备份、列表、详情、删除、归档、保留和下载 | 简化 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [设置备份计划 / 无效时区](../m0/cases.txt#L316) | 单次调度 | 待补 |
| [Z10](../../03-feature-matrix.md#L414) | 管理面直接发起覆盖恢复 | 删除 | [5B](../coverage.md#L81) | 站点管理员 · 设置与部署工具 | [隔离恢复演练 / 在线覆盖](../m0/cases.txt#L317) | 保留原库 | 待补 |
| [Z11](../../03-feature-matrix.md#L415) | 版本、更新检查和可回退版本 | 简化 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [查询版本 / 不兼容回退](../m0/cases.txt#L318) | 提示兼容区间 | [p2](../../../tools/m1/p2.py) |
| [Z12](../../03-feature-matrix.md#L416) | 后台自更新、替换二进制、应用回滚和重启 | 删除 | [5B](../coverage.md#L81) | 站点管理员 · 设置与部署工具 | [受控部署 / 后台自更新](../m0/cases.txt#L319) | 禁用自替换 | 待补 |
| [Z13](../../03-feature-matrix.md#L417) | 插件列表、详情、上传、启停、删除、配置、状态与测试 | 删除 | [5B](../coverage.md#L81) | 站点管理员 · 设置与部署工具 | [迁移插件数据 / 载入旧扩展](../m0/cases.txt#L320) | 收回执行权 | 待补 |
| [Z14](../../03-feature-matrix.md#L418) | 插件 UI 会话、静态资源、宿主桥、KV 和本机进程通信 | 删除 | [5B](../coverage.md#L81) | 站点管理员 · 设置与部署工具 | [交付扩展配置 / 旧页面会话](../m0/cases.txt#L321) | 撤销访问 | 待补 |
| [Z15](../../03-feature-matrix.md#L419) | OpenAI OAuth 插件出站、账号分桶和 HTTP 桥 | 简化 | [3A](../coverage.md#L67) | 站点管理员 · 设置与部署工具 | [受控连接器 / 任意代码桥](../m0/cases.txt#L322) | 限制出站 | 待补 |
| [Z16](../../03-feature-matrix.md#L420) | 后端资源嵌入、环境配置、容器及单机部署 | 保留 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [嵌入静态资源 / 缺失脚本](../m0/cases.txt#L323) | 资源错误不回页面 | [browser](../../../tools/m1/browser.py) |
| [Z17](../../03-feature-matrix.md#L421) | 平台安装脚本、系统服务、反向代理与 Apple 容器专项部署 | 简化 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [离线安装 / 缺失构件](../m0/cases.txt#L324) | 提示缺项 | [p2](../../../tools/m1/p2.py)、[deployment](../../../tools/m1/deployment.py)、[container_smoke](../../../tools/m1/container_smoke.py) |
| [Z18](../../03-feature-matrix.md#L422) | HTTP 停止接流、WS 排空、工作队列收尾、后台任务交接 | 保留 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [停止接流 / 继续接新请求](../m0/cases.txt#L325) | 排空在途 | [inference](../../../tools/m1/inference.py) |
| [Z19](../../03-feature-matrix.md#L423) | 拒绝日志离线清理、利润预览工具 | 简化 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [清理过期拒绝记录 / 未到期记录](../m0/cases.txt#L326) | 保留核对依据 | 待补 |
| [Z20](../../03-feature-matrix.md#L424) | 独立签发登录身份的离线工具 | 删除 | [5B](../coverage.md#L74) | 站点管理员 · 设置与部署工具 | [受审计恢复 / 旧离线签发](../m0/cases.txt#L327) | 不产生旁路身份 | 待补 |
| [Z21](../../03-feature-matrix.md#L425) | 数据库增量迁移、历史归档与清理 | 保留 | [5B](../coverage.md#L65) | 站点管理员 · 设置与部署工具 | [空库后重复迁移 / 校验值漂移](../m0/cases.txt#L328) | 仅首次应用 | [migrate](../../../tools/m1/migrate.py) |
