# Web 客户端结构

> 本文记录 web 端已经拍板的几条结构性决定，以及它们为什么是这几条。
> 主题与皮肤的细节见 `packages/webclient-theme-shenkong/README.md`，
> 嵌入 API 见 `packages/webclient-element/README.md`。

## 1. 一个 app

浏览器端**只有一个产品**，不对外提供 React 组件。

- 公开入口是 `<highorder-app>` 这个自定义元素：属性、属性（property）、事件。
- React 是它**内部的**渲染实现，不是公开 API。`@highorder/webclient-react`
  的入口只导出 `createElementRenderer`（应用自己用的那 3 行），不导出
  `Panel`/`Button`/`RenderTree` 之类的组件。
- 「把客户端塞进别人的 React 应用」这种能力**不做**：它意味着第二条挂载路径，
  也就是第二套样式投递方式（文档 vs shadow root）、第二套主题机制、两倍 API
  面积。这条成本账我们已经付过一次（见 §4）。

推论：`webapp` 正在做/将要做的「仿真」「演示」「嵌入示例」都**不是**第二个 app，
而是同一个 app 的模式（见 §5）。

## 2. 主题包是独立包

`@highorder/webclient-theme-shenkong` 是「CSS + 数据」，没有 React，因此可以被
app 之外的东西复用（文档站、别人的页面、embed 场景）。它不再是「客户端的一部分」，
而是 app 的一个依赖。

客户端只认 `--ho-*` 契约，并把这些 token 声明成
`var(--ho-palette-*, <内置回退>)`；主题包只回答「这里的颜色是什么」。
自定义属性在使用处求值，所以**包在前在后加载都一样**。

## 3. 样式分两层，各有主人

| 层 | 内容 | 主人 |
|---|---|---|
| 文档层 | `apps/webapp/src/app.css`：**唯一的 Tailwind 根**，`@import` 主题包，app 自己的外壳样式 | app |
| shadow 层 | `webclient-react/src/style.css` + `skin/skin.css`：纯 CSS，含 token 契约、作用域内的 reset、皮肤 | 客户端，由渲染器以 `?inline` 字符串注入 shadow root |

为什么必须分开：

- Tailwind v4 的 `@theme` 只喂给「自己 `@import` 了 `utilities.css` 的那一份编译」。
  以前那根在库里，主题包的 `@theme inline`（`bg-surface`、`text-muted-foreground`）
  永远进不了发 utility 的那次编译。根归 app 之后，`app.css` 里
  `@import` 主题包即可，`bg-primary` 生成的规则是
  `background-color: var(--accent-primary)`，跟着主题走。
- shadow root 里的内容拿不到文档层的 utility（规则不穿边界）。所以客户端不发
  Tailwind，皮肤全是手写类；它自带一份**作用域内、`:where()` 零特异性**的 reset，
  否则 UA 的 `p`/`h2` 边距会漏进来（preflight 是全局的，属于宿主页面）。

主题在两条路径上都成立，机制不同但值相同：

- React 应用自己画的页面：`.ho-app[data-theme="…"]`（包里的块）
- 嵌入的实例：`highorder-app[theme="…"]` —— 规则不穿 shadow，但**自定义属性穿**

## 4. 已经付过的账（为什么是这几条决定）

| 曾经的做法 | 代价 |
|---|---|
| 同时导出组件 + 元素两种入口 | 两套样式投递（`?inline` 注入）、两套主题选择器、两倍测试 |
| 库自己 `@import "tailwindcss"` | 主题包的 `@theme` 别名失效；宿主没法加自己的 theme 键 |
| `HighOrderApp` 组件作为产品 | shadow root 里没有样式，只能再发明一套注入 |

## 5. 变体 = 模式，不是项目

差异只落在三条独立的轴上，全部是旋钮：

| 轴 | 实现方式 |
|---|---|
| 数据/执行从哪来 | `createApp({ transport, storage })` 已经是注入口：HTTP、fixture 回放、浏览器内 VM 都只是换 transport |
| 外壳（chrome） | 仿真工具条/树检查器属于 app，用 `?mode=sim` 或 `import.meta.env` 条件加载，不进生产体积 |
| 挂载点 | 自己的页面 / 别人的页面里的 shadow root —— 同一个元素 |

三个构建模式，同一个 app：

```bash
pnpm build:webapp     # standalone：被 highorder --assets 服务的完整页
pnpm build:sim        # simulator：追加 dev chrome（懒加载）+ 录制回放
pnpm build:embed      # embed：一个 <script>，自动给页面上的 <highorder-app> 挂渲染器
```

运行时只有两个开关，都在 URL 上：`?theme=amber`（主题）、`?source=fixture|http`
（数据来源）。`source=fixture` 在**任何**构建里都能用——fixture 是一个 transport，
和 HTTP 走同一个接口（`createFixtureTransport` 在 core 里，有测试），所以
「仿真」不是另一套客户端。

`embed` 产物是 `highorder-app.js` + `highorder-theme.css`：

```html
<link rel="stylesheet" href="highorder-theme.css" />
<script src="highorder-app.js"></script>
<highorder-app theme="jarvis"></highorder-app>
```

脚本给页面上所有 `<highorder-app>` 自动挂上渲染器（已挂的跳过），后来插入的也管
（`MutationObserver`）。注意 lib 模式下 Vite 会把字体内联进 CSS（产物 190KB 左右），
换来的是「一个 CSS 文件、离线可用」。

## 6. 资源由 `highorder_core` 服务

`highorder_core`（"application router and HTTP server"）直接提供构建产物：

```bash
pnpm build:webapp
cargo run -p highorder -- --assets apps/webapp/dist      # 或 pnpm serve:webapp
```

一个 router，两种形态：

| 配置 | `GET /` | 其它 |
|---|---|---|
| 无 `--assets` | `"highorder server ok"`（纯 API 模式） | 全部在 `/_ho/` 下 |
| 有 `--assets` | 构建产物里的 `index.html` | 静态资源按真实 content-type；**未知路径回落 `index.html`**（app 在客户端路由，深链接是页面不是 404）；`/_ho/*` 例外，返回 JSON 404 |

于是页面与协议端点**同源**：没有代理、没有 CORS、浏览器和运行时永远同一个
build。启动时会检查 `index.html` 是否存在，缺了直接报错而不是起一个空页面。
开发期仍然用 Vite dev server + 代理（`apps/webapp/vite.config.js`）。

## 7. 协议端点

URL 空间（保留前缀 `/_ho/`、端点清单、fallback 规则）定在
[hola/serve.md](./hola/serve.md)：执行入口是 `POST /_ho/api/call`，版本在信封的
`v` 字段里，路径不带版本号。

`DEFAULT_CALL_PATH` 目前还是占位常量（`/api/v1/call`），要改成 `/_ho/api/call`。
operation 集合（`hello` / `service` …）的语义定在 [hola/page.md](./hola/page.md)；
**页面不走这个端点** —— `Page.route` 就是 URL，`GET` 取树、`POST` 交事件
（[hola/page.md](./hola/page.md) §1）。

## 8. 目录与职责

| 路径 | 职责 | 公开？ |
|---|---|---|
| `apps/webapp` | 唯一的 app：外壳、选择器、框架、将来的模式 | 产品 |
| `packages/webclient-element` | `<highorder-app>`：属性/属性/事件、shadow root、无框架（只发源码，由 app 打包） | **公开边界** |
| `packages/webclient-react` | React 渲染器 + 皮肤（内部实现） | 否 |
| `packages/webclient-core` | 协议、状态机、存储、i18n、渲染协议（无框架、无 DOM） | 否 |
| `packages/webclient-theme-shenkong` | 10 套主题 + 设计语言（CSS + 数据） | 独立包 |

## 9. 已覆盖的对象

渲染层在 `packages/webclient-react/src/render/components.jsx`，一个对象名对一个组件，
注册表是数据，因此可以整体替换（`createComponentSet`）。

| 类别 | 对象 |
|---|---|
| 容器 | `Page`、`Column`、`Row`、`Card` |
| 内容 | `Title`、`PlainText`、`Paragraph`、`StatusText`、`Divider`/`Separator`、`Tag`、`IconText`、`BulletedList`、`Image`、`Avatar`、`Link` |
| 输入 | `Button`、`Input`、`Textarea`、`Dropdown`、`TextOption`、`Checkbox` |
| 导航 | `TabBar`、`Menu`、`MenuItem` |
| 数据 | `DataTable`（读宿主已解析的 `rows`）、`TableColumn`、`TableView`、`Progressbar`、`Chart` |

`TableColumn` 由父对象读取，不单独渲染，这是 Hola 的语义（`elements` 是列描述）。
`Chart` 的 v1 形状是 `{ type: 'line'|'bar', labels, series: [{ name, points }] }`，
SVG 手绘、无第三方依赖——**刻意**：把它做成 echarts 会把约 1MB 塞进 embed 产物，
而一个 72px 高的图自己画得出来。需要富交互图表时再换，接口不变。

没覆盖的对象（`Navbar`、`SideBar`、图表族、`Modal` 系…）落到 `Unknown`：**仍然渲染
它的子节点**，所以部分支持的树丢的是容器，不是内容。`events`/`handlers` 指向 VM，
在 VM 桥接之前，对象只能通过 `highorder:action` 报告自己被用了；事件怎么回服务端、
服务端怎么重渲染，见 [hola/page.md](./hola/page.md) §5。

## 10. 不做的事

- 不导出 React 组件；不加第二条挂载路径。
- 不在库里发 Tailwind。
- 不为每个场景建第二个 app。
- 不在 shadow root 里复制文档层的 utility 体系。
