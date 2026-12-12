# Page：一个 URL，一棵树，一张效果清单

> 本文定一件事：**一个 `Page` 从 `.hola` 文档变成屏幕上像素、再变回数据的整条路径** ——
> 谁执行、执行出什么、线上传什么、客户端做什么、点一下之后发生什么。
>
> 状态：**服务端已实现**；客户端已提供 Page transport 与 `HighOrderApp` 的
> `page`/`pageClient`/`onPage` 默认动作闭环，宿主只需把响应交给它。
> `Page` 编译成合成渲染 Program，子对象属性求值并输出
> `{ kind, type, props, children }`；服务端按精确/`:param` 路由注册 GET，返回
> `{ page, url, revision, tree, effects }`，同会话同页面 revision 递增。
> `Foreach.model` 的 Query、`it`/`it_index`、`meta` 求值与 `visible` 隐藏已接入；
> `hooks.load.handlers`、`DataTable.data → props.rows`、`events` POST、
> `meta`/`values` 注入、`effects`（alert/navigate/open_modal/close_modal/refresh）、
> `Page.valid`、`refresh.interval` 与 `open_modal` 的 Modal 树已接入；其他 hooks、
> `ComponentUse`、客户端 `Accept: text/html` 协商、通配路由（`:param` / `*rest`）
> 与基础 Service/WS 已接入；事件 `values` 只保留当前页面树声明过的 `name`。
> P6 服务端路径已完成；P8 已补齐客户端映射：Page golden 里的 38 个 UI 名称全部有
> 注册组件（不是 `Unknown` 兜底），56 个对象有视觉映射，e2e 覆盖真浏览器与真服务端。

## 1. 模型

**`Page.route` 就是 URL。** 它既是页面地址，也是这个页面所有 action 的提交地址。

```
GET  /inbox          Accept: text/html          → 入口 HTML（外壳 + <highorder-app>）
GET  /inbox          Accept: application/json   → { page, url, revision, tree, … }
POST /inbox          { event, name, meta, … }   → { page, url, revision, tree, effects, … }
```

同一个 URL，两种表示；客户端自己不发明第二个端点。

两个不变量，其余都是推论：

1. **线上只有 JSON**：没有闭包、没有函数、没有表达式、没有 `Query`。属性值在服务端
   已经求值，客户端拿到的每个 `props.x` 都是最终值。
2. **客户端不是 VM**：它不知道 `{{ }}`、不会求值、不能读写数据、不能调 `Action`。
   它只做三件事 —— 画树、执行服务端给的**效果清单**（§6）、持有纯本地 UI 状态（§7.3）。

> 为什么 action 回到页面自己的 URL：一次点击之后服务端要重算整页，而"哪一页"就是 URL。
> 另开一个 `/call` 只是把 URL 又抄了一遍，还会出现"页面在 `/inbox`、action 在别处"这种
> 两套寻址。

## 2. 服务端渲染一次

输入：URL（含路径参数与 query）、`session`、`user`、请求体（若是事件）。

| 步骤 | 做什么 | 失败 |
|---|---|---|
| 1 | 路由表查 URL → `Page`；找不到 → `no_route` | 结果是错误码，不是 500 |
| 2 | 取 `(session, Page.name)` 的 `revision` 计数器（只是一个数字，没有别的东西） | 从 0 开始 |
| 3 | 页面加载（`GET`）跑 `hooks.load`；定时刷新（`refresh` 事件）跑 `hooks.refresh`（§2.3） | 执行失败 |
| 4 | 求值 `Page.locals`（含 `{{ }}`、`Format`、`Expr`） | 执行失败 |
| 5 | 跑取数：`Query`、`Load`，结果写 `locals`（`into:`） | 执行失败 |
| 6 | 展开子对象 → 渲染树（§2.1） | 执行失败 |
| 7 | `revision += 1`，返回 `{ page, url, revision, tree, refresh, effects }` | —— |

要点：

- **渲染是一次求值，不是增量**：每次请求都从数据重算整棵树。
- **`locals` 是这次渲染的临时变量**：与 `Program.locals` 同一条规则（[expressions.md](./expressions.md)
  §6.1）—— **不跨请求保留**。每次请求从 `Page.locals` 重新求值，命令的 `into:` 只影响
  本次渲染。客户端看到的树已经是求值结果，它没有“页面变量”这个概念。
- **跨请求的状态只有三个容器**：`Memory`（执行级）、`Session`（按会话）、`Store`（永久）
  （[data-model.md](./data-model.md) §5）。页面**不新增第四份**：“记住选中的那一行”
  就写 `Save { to: "session.selected" }`，而不是指望 `locals` 活到下一次请求。
- **页面层不串行**：两个请求可以同时跑，各自渲染自己的快照；写冲突归数据层
  （`if_version` / `idempotency_key`，[data-objects.md](./data-objects.md) §3.3）。
- **URL 的前半段是数据**：路径参数与 query 按名字绑进 `locals`（`/todo/:id` →
  `locals.id`）。没有单独的 `route`/`params` 根变量（[expressions.md](./expressions.md) §6.2）。

### 2.1 子对象 → 树

| `.hola` 里写的 | 树里是什么 |
|---|---|
| 对象（`Card { … }`） | 一个 `element` 节点，`type` 是对象名，子对象进 `children` |
| 属性（`text: "x"`） | `props` 的一个键，**已求值** |
| 直接写子对象 | 按文档顺序进 `children`；父对象体内可以有任意多个 |
| `Foreach { model: Query { … } }` | **不产生节点**，展开成兄弟（[flow.md](./flow.md) §7） |
| `ComponentUse { name: … }` | 服务端内联成被引用组件的树 |
| `visible` 求值为 `false` | 整棵子树不下发 |
| `DataTable.data: Query { … }` | 服务端执行查询，结果写进 `props.rows` |
| `TableColumn` / `TextOption` | 原样作为子节点留着，由父对象读取 |
| `meta`（§4.2） | **渲染时求值**，结果写进 `props.meta` |
| `events` / `handlers` | **不下发**：它们是服务端命令，客户端只需要 `name`（§4.1） |
| `Modal` | 不在页面树里：它随 `ShowModal` 的整体效果下发（§6） |

### 2.2 渲染作用域

`meta`、`text` 这类属性里的 `{{ }}` 在**渲染作用域**求值，能读：

| 变量 | 含义 |
|---|---|
| `it` | `Foreach` 当前行（对象） |
| `it_index` | `Foreach` 当前行序号，**从 0 开始** |
| `locals` | 本次渲染的局部值 |
| `user` | 当前身份 |

`events` 里的命令**不在**这个作用域：它在事件到达时执行，那时候 `it` 已经不存在了
（§4.2）。数据靠 `meta` 搬过去。

### 2.3 `hooks`

| 钩子 | 何时跑 | 谁触发 |
|---|---|---|
| `load` | 一次新的页面加载（`GET`，或 `navigate` 之后的那次 `GET`） | 服务端自己跑 |
| `refresh` | 定时刷新（§5.4）与显式 `Refresh`（§6） | 客户端请求，服务端跑 |
| `unload` | 离开页面 | 客户端尽力发送 `{ event: "unload" }` |

`unload` **不保证送达**（关标签页、断网），所以不能把"必须发生的事"放进去；要保证的是
数据侧的不变量（`DeleteObject` 之类），不是 UI 生命周期。

`hooks[].condition` 仍是未接入的兼容槽位（[expressions.md](./expressions.md) §6.3）。

## 3. 渲染树协议

`kind` 只有两种，都是纯 JSON（`packages/webclient-core/src/render.js`，✅）：

```json
{ "kind": "element", "type": "Card", "props": { "title": "Open work" }, "children": [] }
{ "kind": "text", "text": "same tree, not JSX" }
```

| 字段 | 规定 |
|---|---|
| `kind` | `"element"` 或 `"text"`，没有别的值 |
| `type` | **Hola 对象名**，拼写与 [ui-objects.md](./ui-objects.md) 一致：`Page`、`Card`、`PlainText`。文档层的 kebab-case 是编译期细节，不上线 |
| `props` | 已求值的属性，键与属性名一致（不重命名、不嵌套包装） |
| `children` | 子对象，顺序 = 文档顺序；缺省等价于 `[]` |
| `text` | 只有文本节点有；值按 [types.md](./types.md) §7 显示 |

版本常量 `RENDER_PROTOCOL_VERSION = 1`：形状不兼容时改它，客户端拒收不认识的版本。

### 3.1 `type` 与组件注册表

客户端拿 `type` 查注册表（`packages/webclient-react/src/render/components.jsx`，一张数据表，
可以整体替换）：查到就画；查不到就是 `Unknown`，**仍然画 `children`** —— 所以服务端可以
先产出客户端还不认识的对象，页面不会因此空白。

`tests/ui-contract.test.jsx` 从 `tests/pages/` 的实际 golden 里收集对象名，要求每个
在 `ui-objects.md` 中列出的名字都有注册组件；`tests/visual-mapping.test.jsx` 逐项
渲染 56 个对象，防止某个名字悄悄退回 `Unknown`。

### 3.2 属性 → 视觉

`props` 是 Hola 的属性，不是 CSS。映射在 `render/components.jsx`，`style` 的映射在
`render/style.js`（✅）：

| `style` 键 | 浏览器里 |
|---|---|
| `padding` / `margin` / `width` / `height` | 长度；数字补 `px`，字符串原样（`"50%"`、`"1rem"`、`"var(--x)"`） |
| `color` / `background` / `border` / `shadow` | 对应的 CSS 属性 |
| `align` / `justify` / `text_align` | `alignItems` / `justifyContent` / `textAlign` |
| `size_hint` | 布局权重（`flex-grow`） |
| `size` / `tags` / `content_tags` | **皮肤的事**：选视觉变体，不是 CSS |

认不出的键**忽略**，不做猜测。`style` 是自由对象，加一个新键不需要改协议，只改渲染器。

### 3.3 校验错误码

`Validate` 产出 `{ 字段: 错误码 }`（[values.md](./values.md) §8）。渲染时服务端把
`locals.errors[<输入 name>]` 写进该输入节点的 `props.error`，客户端按错误码查表出文案。

所以：**文案不在树上，码在**。客户端字典承载的是错误码，不是业务文案（§8）。

## 4. 动作节点的身份与参数

三个名字，三件事，互不合并：

| 名字 | 谁写 | 什么时候求值 | 作用 |
|---|---|---|---|
| `name` | 作者 | 编译期 | **哪个事件处理**（页面内唯一） |
| `meta` | 作者写表达式，服务端求值 | **渲染时** | **这次动作带着什么参数** |
| `values` | 客户端 | 提交时 | 整页表单的当前值 |

### 4.1 `name`

**所有能触发 `events` 的对象都必须有 `name`**，否则编译期错误 —— 没有名字，这个点击
在服务端无法路由。唯一性按**文档**算：`name` 在这一个页面用到的所有对象里唯一（页面树 +
各 `Modal` + `ShowAlert` 里的元素），重复即编译期错误。

`name` 回答"哪个事件"，所以同一个 `Page` 里 `name: "done"` 出现在三个 `Foreach` 行里
不矛盾 —— 它本来就是同一个事件（§4.2）。

### 4.2 `meta`

`meta` 是**渲染时写入、事件时原样回传**的节点参数。它存在的唯一理由是：`events` 在
另一个请求里执行，那时候渲染作用域（`it`）已经不存在了，数据只能**搬运**过去，不能
"重现"。

```hola
Foreach {
    model: Query { from: "object.todo" }
    Row {
        PlainText { text: {{ it.title }} }
        Button {
            name: "done"
            meta: { id: {{ it._id }}  index: {{ it_index }} }   // ① 渲染时求值
            events: { click: UpdateObject {
                name: "object.todo"
                object_id: {{ meta.id }}                        // ③ 事件里读
                value: { done: true }
            } }
        }
    }
}
```

② 第 2 行渲染出来（`meta` 已是值）：

```json
{ "kind": "element", "type": "Button",
  "props": { "name": "done", "text": "Done", "meta": { "id": "9c21", "index": 1 } } }
```

点击时客户端**不解释、不合并**，原样带回：

```json
{ "event": "click", "name": "done", "meta": { "id": "9c21", "index": 1 },
  "values": { "search": "milk" } }
```

规则：

- **显式、不继承**：只有自己写了 `meta` 的节点才带；子节点不继承父节点的 `meta`，
  也不存在"自动捕获 `it`"；
- **只放标量与 id**：不放整行、不放列表。它每次都要回传，体积是双向的；
- **`meta` 是客户端可控输入**，与表单字段同级：**只当引用，不当声明**。服务端必须拿
  它重读数据、按 `_version`/`if_version` 检查（[data-objects.md](./data-objects.md) §3.3），
  **绝不用它做授权判断**；
- **它是快照**：点击时数据可能已经变了。冲突就是 `version_conflict`（[failure.md](./failure.md) §9）。

### 4.3 `values`

每次事件提交整页输入控件的当前值，键是输入对象的 `name`。规则：

- 服务端的 `props.value` 是**初始值**，只在节点挂载时生效；
- 用户改过的值由客户端持有（不受重渲染影响，前提是 `name` 不变）；
- 服务端**只接受当前树里声明过的输入 `name`**，其余键丢弃（客户端不能凭空写页面变量）；
- 值与 `locals` 不合并（§4 的表）：要参与校验就显式写 `Validate`，要落到页面状态就
  用命令 `into:`。

同一个 `name` 既是输入在 `values` 里的键，也是它自己的事件标识：前者是值，后者是
目标，不冲突。

### 4.4 无 `name` 的三种事件

| 事件 | 谁发 | 说明 |
|---|---|---|
| `load` | 服务端自己 | 一次新的页面加载时 |
| `refresh` | 客户端定时器 | `Page.refresh.interval` 到期 |
| `unload` | 客户端 | 离开页面，尽力而为 |

它们不带 `name`，也不带 `meta`。

## 5. 请求与状态

### 5.1 事件请求

```json
POST /inbox
{ "event": "click", "name": "edit", "meta": { "id": "9c21" },
  "values": { "search": "milk" }, "revision": 7 }
```

响应与 `GET`（JSON）**完全同形**：

```json
{ "page": "inbox", "url": "/inbox", "revision": 8,
  "tree": { "kind": "element", "type": "Page", … },
  "refresh": { "interval": 6 },
  "effects": [ { "op": "open_modal", "name": "edit-todo", "tree": { … } } ] }
```

服务端处理顺序：

1. 取 `(session, page)` 的 `revision` 计数器；请求带来的 `revision` 比它旧 → `stale_page`（§5.3）；
2. 按 `name` 找到对象（`(page, name)` 唯一，静态可查），执行 `events[event]`；
3. 把命令产生的客户端动作收集成 `effects`（§6）；
4. 重走 §2 的第 4–7 步（`locals` 从 `Page.locals` 重新求值，不继承上次）；
5. 返回新树 + 效果清单。

没有 `events[event]` 的对象收到事件 → `no_handler`，不改树、不产生效果。

### 5.2 响应字段

| 字段 | 说明 |
|---|---|
| `page` | 命中的 `Page.name`。后续事件用它（不是 `url`：通配路由下 URL 会变） |
| `url` | 实际命中的 URL（通配/重写时可能与请求的不同）；`navigate` 之后客户端以它为准 |
| `revision` | `(session, page)` 的单调计数；第一次响应是 1（§5.3） |
| `tree` | 完整渲染树，根是 `type: "Page"` 的元素节点 |
| `refresh` | `Page.refresh` 求值结果，缺省 `null` |
| `effects` | 客户端要执行的动作，有序；缺省 `[]`（§6） |

### 5.3 `revision` 与竞态

`revision` 只有一个目的：**两个响应乱序到达时丢掉旧的**。

- 客户端只接受 `revision` 更大的响应；相同或更小 → 丢弃；
- 服务端拒绝 `revision` 小于当前值的请求 → `stale_page`；
- 客户端收到 `stale_page`：重发一次 `GET`（重新取树），**不重试那次事件** —— 重试一个
  基于旧树的写命令会重复写。

它只是一个内存里的数字，**丢了也没关系**（重置为 0 只会让旧客户端也通过，不会让数据错）：
不需要持久化，也不需要跟 `locals` 绑在一起（`locals` 已经每请求重算）。

两个标签页共享同一个计数器（`(session, page)`），所以会互相推高：一边收到 `stale_page`
就去重取。因为页面层没有可丢的状态（§2），这一次重取是**便宜**的 —— 输入节点按
`name` 复用，不重挂。要彻底避免这点流量，就把粒度改成 `(session, page, 标签页)`。

### 5.4 `refresh`

`Page.refresh: { interval: 6 }` → 响应里的 `refresh`。客户端起定时器，到期发
`{ "event": "refresh" }`（同一 URL），拿到新树按 §7 合并。

- `interval` ≤ 0 或缺失 → 不起定时器；
- 上一次还没回来 → **跳过这一次**，不排队；
- 离开页面 → 清定时器；
- 事件的响应里也可以带新的 `refresh`（比如某个 Action 执行完就停掉轮询）。

### 5.5 客户端上下文

`GET`/`POST` 都带客户端事实（不是"判断"，只是上报）：

| 字段 | 用途 |
|---|---|
| `locale` | 服务端渲染文案（`Format`/`i18n` 函数） |
| `page_size` | `Page.valid` 等按尺寸分档的条件 |
| `platform` | `Page.valid`（移动/桌面） |

`valid` 由**服务端**求值（客户端只报事实）；不满足 → `no_route`，与"没这一页"同一个
外部表现。

> 这三个字段进入 `page_size` / `platform` 两个名字的作用域（[expressions.md](./expressions.md)
> §6.2 已给它们位置）；`locale` 是渲染期上下文，不是根变量。

## 6. 效果清单

客户端执行的**封闭集合**，由服务端命令产生：

| `op` | 字段 | 对应命令 | 客户端做什么 |
|---|---|---|---|
| `open_modal` | `name`、`tree` | `ShowModal` | 画覆盖层；同名已打开 → **原地替换树**（不关再开） |
| `close_modal` | `name`（可省略 = 关闭栈顶） | `CloseModal` | 关覆盖层 |
| `alert` | `text`、`title`、`tags`、`duration`、`elements`（树，由子对象编译） | `ShowAlert` | 画提示；`duration` 到了自动关 |
| `close_alert` | `tag`（省略 = 全部） | **还没有产生它的命令**，见 §10 | 关提示 |
| `navigate` | `url` | `RouteTo` | `pushState` 后**自己重新 `GET`** 那个 URL |

规则：

- **有序**：按数组顺序执行；
- **不认识的 `op` 忽略**（向前兼容），dev 模式下报一条诊断；
- **`effects` 里的树与页面树同契约**：`Modal`、`ShowAlert` 子对象编译出的 `elements` 里的节点可以有
  `name` + `meta`，点击同样 `POST` 回**当前页面 URL**；
- **`ShowAlert` 里的按钮点完不自动关**：要关就由服务端返回 `close_alert`。

`Alert` 的 `elements` 是效果字段（源码里写子对象）；[ui-objects.md](./ui-objects.md) 原来只有
`text`/`title`/`tags`/`duration`）。

`Refresh` 在事件处理器里是**空操作**：事件响应本身就是一棵新树，不需要再要多一次。
“重新渲染”只有两个来源：定时器的 `refresh` 事件（§5.4）与 `navigate`（§7.4）。

### 6.1 为什么 `Modal` 不能预渲染

`ShowModal { name: "edit-todo" args: { id: {{ meta.id }} } }` 是写在 `events` 里的**命令**，
在事件到达时才执行，`args` 里还能有 `meta`、`Branch`、查询结果。所以页面响应里不可能
预先带好弹窗的树 —— 它只能随这次事件的 `effects` 回去。这也是为什么 `effects` 是协议
的一部分，而不是客户端的实现细节。

## 7. 客户端

### 7.1 只画，不判断

树的每个元素按 `type` 查组件；`name` 只用来在触发事件时回传；`meta` 原样带着。
客户端**不检查参数、不看 `when`、不做除 `visible` 之外任何判断**。

### 7.2 全量树与 diff

服务端每次都返回**完整**的树，从不返回补丁。

- 服务端无状态可依：树是数据的函数，重算比"记住上一棵再算差"简单且不会算错；
- 失败不会留半棵树：要么整棵树，要么一个错误（§8）；
- 客户端只有一条渲染路径。

diff 在客户端：把新树交给渲染器，框架按 `props.name ?? 兄弟下标` 做 reconciliation。
**正确性依赖 `name` 稳定**：作者改 `name` 就是换了一个对象（输入、滚动位置会重置），
这是显式代价，不是缺陷。

### 7.3 客户端本地状态（封闭集合）

不产生请求、不上线、不改树：

| 状态 | 说明 |
|---|---|
| 输入控件的字符 | 提交时进 `values`（§4.3） |
| 焦点、选区、光标位置 | —— |
| 滚动位置 | —— |
| 菜单/折叠面板的展开收起 | 纯视觉 |
| 下拉是否打开 | 纯视觉 |

**增补规则**：这张表与 §6 的 `op` 表都是封闭的；新增一条要同时改本文与客户端。渲染器
**不许自己发明** `op` 或"本地命令"。

### 7.4 导航

`navigate` 之后：`pushState` → `GET` 新 URL → 新树到达再**原子替换**（旧树保留到那一刻，
不画半棵新树）。目标页的 `load` 钩子由服务端在这次 `GET` 里跑。

## 8. 失败

失败就是 HTTP 失败：**状态码 + `{ error: { code, message, details? } }`**。成功永远是 `200`
加一棵树 —— 没有“包着一个错误码的成功响应”，客户端不用两种形状都剥。

| 情形 | 状态 | `code` | 客户端 |
|---|---|---|---|
| 无此路由 / `valid` 不满足 | 404 | `no_route` | 404 空状态 |
| 无权限 | 403 | `permission_denied` | 提示 / 跳登录（宿主决定） |
| 陈旧请求 | 409 | `stale_page` | 重发一次 `GET` |
| 没有那个事件 | 400 | `no_handler` | 静默（dev 模式报诊断） |
| 执行失败（VM、数据） | 422 / 500 | 业务码（[failure.md](./failure.md) §9） | **保留上一棵树**，发 `highorder:error` |
| 树非法（缺 `type`、重复 `name`、未知 `kind`） | —— | `protocol_mismatch` | 拒收整棵树：**不画半棵树** |

除首次 `GET` 与 `stale_page` 的一次重取外，客户端不自动重试（写命令重放会重复写，幂等
由命令自己保证）。

### 8.1 内容归服务端，外观归客户端

| 关注点 | 谁定 |
|---|---|
| 主题 / 皮肤 | 客户端（`theme` / `design` 选项）；服务端不感知，同一棵树在十套主题下都成立 |
| 业务文案 | 服务端（`{{ }}` / `Format` / `i18n` 函数，用请求里的 `locale`） |
| 错误码与校验码的**文案** | 客户端字典（[values.md](./values.md) §8）：树上只有码 |
| 外壳文案（连接状态、空状态） | 客户端 |
| 数字 / 日期 / `null` 的显示 | 服务端（[types.md](./types.md) §7），客户端只 `String()` |

## 9. 现状

| 部分 | 状态 | 在哪 |
|---|---|---|
| 渲染树协议（`el`/`tx`/`validateTree`/`toJSON`） | ✅ | `packages/webclient-core/src/render.js` |
| 渲染器 + 组件注册表 + `Unknown` + `visible` + `style` 映射 | ✅ | `packages/webclient-react/src/render/` |
| 信封、transport、fixture transport、自定义元素 | ✅ | `packages/webclient-core/src/`、`packages/webclient-element/src/` |
| 事件出口（`highorder:action`，`detail = { type, props }`） | ✅ 形状 | `packages/webclient-element/src/element.js` |
| Page transport（GET/POST、`formValues`、`applyEffects`、`createPageController`） | ✅ | `packages/webclient-core/src/page.js` |
| 默认动作闭环（`name` → 映射 event → values/meta → POST → effects） | ✅ | `packages/webclient-react/src/HighOrderApp.jsx` |
| 页面即 URL 的 GET/POST（`Accept` 决定外壳/树）与响应形态 | ✅ | 服务端 `render_page` / `page_event` |
| 服务端执行 `Page`（§2）、`effects`（§6） | ✅ | `crates/highorder_core/src/router.rs` |
| `meta` / `values` / `revision` / `stale_page` | ✅ 服务端；客户端 transport 已带 `values`/`meta` | —— |
| `name` 的编译期检查（唯一、事件必须有名字） | ✅ 编译期事件表 | —— |

### 9.1 要补的测试

| 用例 | 期望 |
|---|---|
| 最小 Page（`Title` + `PlainText`）两次渲染 | 除 `revision` 外逐字节相同 |
| `Foreach` 三行 + 行内按钮 | 三个节点的 `props.meta.id` 各不同，`name` 相同 |
| `visible: false` | 树里没有它，也没有子节点 |
| `DataTable` + `Query` | `props.rows` 是数据，`TableColumn` 原样在 `children` |
| 点击 → 重渲染 | 输入值不被覆盖（`name` 稳定） |
| 两个响应乱序 | 只接受 `revision` 大的 |
| 页面 `name` 重复 / 有 `events` 没 `name` | 编译期错误 |
| `ShowModal` → `effects` | 弹窗树随这次响应到达，`open_modal` 同名替换 |
| 客户端不认识的对象 | 画出它的子节点（`Unknown`） |
| 坏树（重复 `name`、未知 `kind`） | 客户端拒收，不出现半棵树 |

## 10. 未定

- **首屏是否内联**：`GET` 返回 HTML 时把树塞进 `<script type="application/json">`，
  省掉一次往返。语义不变，只影响投递；
- **`revision` 的粒度**：现在按 `(session, page)`，两个标签页会偶发 `stale_page` 重取
  （代价很小，§5.3）；要不要改成按标签页；
- **增量下发**：整页树在大页面上会变大。候选是按子树下发（`effects` 已经是一个先例）
  或真正的补丁协议；后者需要 diff 的正确性论证；
- **`close_alert` 没有生产者**：效果有了，语言里还没有对应的 `CloseAlert` 命令。
  要么新增一个，要么 v1 只靠 `duration` 自动关（点击不自动关）；
- **`Refresh` 的去留**：事件里它已经是空操作（§6），定时刷新走 `refresh` 事件（§5.4）；
  旧文档把它当命令用，要不要保留为兼容槽位；
- **`effects` 的局部替换**：现在只有 `open_modal` 的“同名原地替换”；
- **`ShowAlert.duration` 的上限**与默认值；
- **事件合并/防抖**：`input` 连续触发是否攒一个；
- **WS 推送**：`refresh` 是轮询；topic 推送（[service.md](./service.md) §5）是另一条路。

## 11. 相关文档

- [builtin-objects.md](./builtin-objects.md) §3：`Page` / `Modal` / `Component`；
  §5.4：导航与界面命令（本文 §6 是它们的线上形态）；§6：事件与钩子
- [ui-objects.md](./ui-objects.md)：界面对象的属性表
- [serve.md](./serve.md)：`/_ho/` 前缀、端点、SPA fallback
- [service.md](./service.md)：`Serve` / `Service`、WS 的 call 与 topic
- [data-objects.md](./data-objects.md)：`Query` 与写命令、`if_version`
- [flow.md](./flow.md)：`Foreach` / `Each` 的展开与作用域
- [failure.md](./failure.md)：失败分类、错误码
- [expressions.md](./expressions.md) §6：上下文变量
- [types.md](./types.md) §7：值怎么显示成文本
- `docs/webclient.md`：客户端结构、主题、已覆盖对象清单
- `packages/webclient-core/src/render.js`、`packages/webclient-react/src/render/`：§3 的实现
