# 基础组件维护

在现有 Web 工程的隔离副本中使用 Bun 和 shadcn CLI 4.24.1。以仓库的
`components.json` 为准，使用 Radix Nova、Zinc、Lucide、TSX、Tailwind 4
与 CSS variables，关闭 RSC。保留 Vite 和 TypeScript 的 `@` 别名。

首次生成在副本运行 `bunx shadcn@4.24.1 init --base radix --preset nova --template vite --css-variables`，
再将 baseColor 改为 zinc 并应用仓库中的目录别名。首批清单如下。

```sh
bunx shadcn@4.24.1 add button input label badge separator skeleton table checkbox dialog alert-dialog dropdown-menu sheet switch --dry-run
```

更新单个组件时先核对 `--dry-run`、`--view` 和 `--diff`，再去掉预览参数在副本生成。
手动合并差异。首次初始化引入的 shadcn 样式已在副本中使用 `eject` 展开，
仅保留用到的 Radix 状态变体。项目使用系统字体。

- 首屏的 Input 和 Skeleton 只追加类名，调用方传入补充样式，避免加载完整的 Tailwind 类名合并器。
- 依赖为 radix-ui、lucide-react、class-variance-authority、cn 和 tw-animate-css。
  类名合并通过 `@/shared/lib/utils` 引入，版本见 package.json 和 bun.lock。
- 角色色来自 shared/theme。保留实色主按钮与危险按钮、统一焦点轮廓、控件尺寸、
  行高、触控和减少动效规则。装饰图标从读屏树隐藏。
- 弹层由调用方传入本地化的 `closeLabel` 或自定义关闭控件。表格用
  `regionLabel` 命名可聚焦的滚动区域。保留 shared/ui 封装提供的焦点归还、
  忙碌态和选择语义。登录、收银仍可直接使用轻量原生按钮及字段。
- 不聚合导出。更新后运行类型检查、生产构建及 UI 回归，复核中英双主题、
  键盘焦点、窄屏和首屏加载量。
