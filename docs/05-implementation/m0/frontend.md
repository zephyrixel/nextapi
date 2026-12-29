# 三入口实测与选型

Node 24.22.1、Bun 1.5.0，浏览器 Chromium 161.0.8219.4，生产构建依赖版本见 [许可清单](licenses.tsv) 和 web/bun.lock。机器同[实验说明](README.md)，CDP 网络延迟 20 ms、上下行 10 Mbit/s，无 CPU 降速。每项使用独立冷缓存上下文执行一次，耗时用于诊断，不能代表统计分位。

中文桌面 1280 × 800、浅色常规密度，英文触控 320 × 740、深色紧凑密度。冷载按 Vite 清单递归核对浏览器实际请求，包含提前加载的动态文件，逐文件 gzip 9 级去重。体积以 KiB 计，增量为选择支付或打开编辑弹层后新请求的 JS。compile、script、ready 单位为毫秒，分别取 CDP V8CompileDuration、ScriptDuration 和路由标题挂载后两次画面刷新。交互可用性另跑完整流程验证。

| 方案 | 入口 | 语言 | JS | CSS | 增量 | compile | script | ready |
|---|---|---|---:|---:|---:|---:|---:|---:|
| suite | login | zh | 191.12 | 4.25 | 0.00 | 0 | 97 | 610 |
| suite | login | en | 190.69 | 4.25 | 0.00 | 0 | 120 | 583 |
| suite | checkout | zh | 169.68 | 4.25 | 3.95 | 0 | 259 | 618 |
| suite | checkout | en | 169.23 | 4.25 | 3.95 | 0 | 118 | 517 |
| suite | accounts | zh | 205.76 | 4.25 | 20.04 | 0 | 152 | 774 |
| suite | accounts | en | 205.02 | 4.25 | 20.04 | 0 | 402 | 1277 |
| hook | login | zh | 133.22 | 4.25 | 0.00 | 0 | 143 | 853 |
| hook | login | en | 132.79 | 4.25 | 0.00 | 0 | 182 | 764 |
| hook | checkout | zh | 132.50 | 4.25 | 0.64 | 0 | 236 | 998 |
| hook | checkout | en | 132.05 | 4.25 | 0.64 | 0 | 129 | 785 |
| hook | accounts | zh | 147.82 | 4.25 | 21.24 | 0 | 183 | 879 |
| hook | accounts | en | 147.09 | 4.25 | 21.24 | 0 | 193 | 864 |
| production | login | zh | 133.22 | 4.25 | 0.00 | 0 | 261 | 990 |
| production | login | en | 132.79 | 4.25 | 0.00 | 0 | 200 | 823 |
| production | checkout | zh | 132.50 | 4.25 | 0.64 | 0 | 366 | 970 |
| production | checkout | en | 132.05 | 4.25 | 0.64 | 0 | 184 | 901 |
| production | accounts | zh | 147.83 | 4.25 | 27.48 | 0 | 279 | 1015 |
| production | accounts | en | 147.09 | 4.25 | 27.48 | 0 | 294 | 1018 |

[入口图、实测请求与文件大小](web.jsonl) 中的 cold 和 extra 可逐文件反查。所有入口首屏外部资源、字体均为 0。构建产物去除 .vite 元数据的总原始字节数为 suite 768850，hook 567291，production 603053。这是待嵌入的资源量，实际嵌入和链接后的二进制差额留待 1D。

## 结论

保留 production 的 Radix、TanStack Table 和 TanStack Form。首屏三项均满足 150、150、350 KiB 上限。表格状态、跨页修订号、业务文案和数据集三组共用。suite 将按钮、字段、单选和弹层替换为 MUI，登录和移动收银均超支。深色对照的默认标签与按钮曾未达对比度要求，采用相同语义色后复验通过。hook 只替换并发字段绑定，React Hook Form 的懒载编辑块更小，单字段不足以证实复杂动态表单的维护优势。沿用现有绑定并在 3A 复查。对照代码仅置于测试目录，正式构建不含对照包。

实现成本按本次会话墙钟粗估，含工具执行，不代表人力定额。首版双语页面与跨页编辑约 3 分钟，对照适配与浏览器脚本约 3 分钟，定位焦点、深色对比及回归修正约 4 分钟，后台压测与等待不分摊。主要自维护点为语义样式、选择版本、批改预览和稀疏错误。已修复编辑后列重新挂载造成焦点丢失。

## 复验

在 web 下依次执行 bun install --frozen-lockfile、bunx playwright install chromium、bun run test:ui、bun run measure。最后一条分别构建 suite、hook、production，以生产版收尾。验证未加载无关模块、跨语言切换、无外部请求、无写入、无整页横向溢出、登录错误与拒绝外站回跳、模拟支付、跨页选择、暂停项拒绝、保存后焦点、Escape 和 axe 扫描。完整原图与清单位于 target/m0/web。自动化未代替真人读屏与输入法复核。

下列缩略图每行左半为首选、右半为成套对照，各自列出桌面和窄屏。

![双语原型](screens.webp)
