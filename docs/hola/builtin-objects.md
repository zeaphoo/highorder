# 默认 Hola Object 参考

> 本文列出 HighOrder 运行时识别的默认对象、常用属性、事件和内置函数。
> 语法规则见 [language-spec.md](./language-spec.md)。
>
> 说明：Hola 的对象类型是开放的。本文描述的是**平台默认对象**；应用和插件
> 可以定义同名或新的对象类型。属性表列出常用属性，不保证穷尽所有渲染器实现。

## 1. 类型名与编译分类

对象名在编译时通常转换为 kebab-case：

| Hola 写法 | 编译结果 |
|---|---|
| `Page` | `page` |
| `PlainText` | `plain-text` |
| `Schema` | `schema` |

顶层对象按类别分组：

| 类别 | 默认对象 |
|---|---|
| `interfaces` | `Page`、`Modal`、`Component` |
| `actions` | `Action` |
| `objects` | `Schema`、`Shape`、`Memory`、`Session`、`Store`、`Serve`、`Service` |

未在映射表中的对象默认归入 `objects`。

## 2. 上下文变量

根变量各自只在绑定位存在（[expressions.md](./expressions.md) §6）：

| 变量 | 是什么 | 状态 |
|---|---|---|
| `locals` | 当前对象作用域的局部值，`into:` 写回 | ✅ |
| `user` | 当前请求的身份，只读（[session.md](./session.md) §3） | 📝 |
| `it` | 当前遍历元素（`Each` / `Foreach` 体） | 📝 |
| `it_index` | `Foreach` 当前行序号（从 0 开始），只在渲染位置（[page.md](./page.md) §2.2） | 📝 |
| `error` | 当前失败的描述（`on_error` 体） | 📝 |
| `values` | 整页表单的当前值，只在事件处理器里（[page.md](./page.md) §4.3） | 📝 |
| `meta` | 触发节点的参数快照，只在事件处理器里（[page.md](./page.md) §4.2） | 📝 |

其余名字（`app`、`route`、`platform`、`field`、`value`）**还没有定义**，写出来是
编译期错误。

## 3. 核心文档对象

### 3.1 Page

页面，按 `route` 匹配。**`route` 就是 URL**：它既是页面地址，也是这个页面所有 `events`
的提交地址（[page.md](./page.md) §1）。

```hola
Page {
    name: "home"
    route: "/"
    valid: { page_size: ["medium", "large"] }
    refresh: { interval: 6 }
    locals: { tab: "todo" }
    Card { ... }        // 子对象直接写在对象体内
}
```

| 属性 | 说明 |
|---|---|
| `name` | 页面名 |
| `route` | 路由 |
| `valid` | 生效条件，如 `page_size`、`platform` |
| `refresh` | 定时刷新，如 `{ interval: 6 }` |
| `permissions` | 权限检查对象列表（`ConditionCheck`） |
| `locals` | 本次渲染的局部值；**不跨请求**（跨请求用 `Session` / `Store`，[page.md](./page.md) §2） |
| `events` | 页面事件 |
| `hooks` | 页面级钩子 |
| 子对象 | 直接写在对象体内，按文档顺序渲染 |

**子对象不是描述，是输入**：服务端执行它、求值属性、把结果变成一棵渲染树交给
客户端。执行步骤、树的形状、`name`/`meta` 的分工、`events` 怎么回到服务端，定在
[page.md](./page.md)。

`hooks` 是匿名对象列表：

```hola
Page {
    route: "/"
    hooks: [
        {
            name: "load"
            tag: "ready"
            condition: "user.authed"
            handlers: [ ... ]
        }
    ]
}
```

### 3.2 Modal

模态框。

```hola
Modal {
    name: "edit-todo"
    title: "Edit Todo"
    locals: { title: "" }
    confirm: { text: "Save" click: [ UpdateObject { name: "object.todo" } ] }
    cancel: { text: "Cancel" trigger: false }
    Input { name: "title" label: "Title" }
}
```

| 属性 | 说明 |
|---|---|
| `name` | 模态框名，供 `ShowModal` 引用 |
| `title` | 标题 |
| `style` | 样式 |
| `locals` | 局部值 |
| `confirm` | 确认按钮配置 |
| `cancel` | 取消按钮配置 |
| `events` | 事件 |
| 子对象 | 直接写在对象体内 |

`confirm` / `cancel`：

| 属性 | 说明 |
|---|---|
| `text` | 按钮文字 |
| `trigger` | 是否触发关闭 |
| `click` | 命令对象或列表 |
| `action` | 动作名（兼容） |
| `args` | 动作参数 |

### 3.3 Component

可复用组件。

```hola
Component {
    name: "user-card"
    Column { ... }
}
```

| 属性 | 说明 |
|---|---|
| `name` | 组件名 |
| 子对象 | 直接写在对象体内 |

### 3.4 ComponentUse

使用组件。

```hola
ComponentUse {
    name: Format { format: "admin-page-{locals.selected}" }
}
```

| 属性 | 说明 |
|---|---|
| `name` | 组件名，可以是字符串、`Format` 或 `Expr` |

### 3.5 Action

服务端动作，可被 `InvokeAction` 调用。

```hola
Action {
    name: "make-todo-done"
    locals: { todo_id: "" check: false }
    UpdateObject {
        name: "object.todo"
        object_id: {{ locals.todo_id }}
        value: { done: {{ locals.check }} }
    }
}
```

| 属性 | 说明 |
|---|---|
| `name` | 动作名，`InvokeAction { name }` 引用它 |
| `locals` | 局部值，动作自己的 `locals` |
| 子对象 | 命令步骤，按文档顺序执行 |
| `handlers` | 兼容写法 |

**调用语义**（`InvokeAction { name: "make-todo-done" args: { … } }`）：

| 方面 | 规定 |
|---|---|
| 参数绑定 | `args` 的每个键写进该 `Action` 的 `locals`（覆盖同名声明值） |
| 执行 | 步骤按文档顺序执行，每条等待完成 |
| 作用域 | 动作有自己的 `locals`；读不到调用者的 `locals`（除非通过 `args` 传入） |
| 返回值 | 最后一条命令的返回值；没有步骤时是 `null` |
| 失败 | 动作失败 → 整个 `InvokeAction` 失败，调用者剩余步骤不执行 |
| 递归 | 允许自调用；深度受执行嵌套上限约束（`MAX_VALUE_DEPTH` 之外的执行深度由预算兜住） |
| 并发 | 动作在**同一个执行**里同步跑完，不另起任务 |

> **未实现**：`Action` 不是命令，编译器不会为它产生代码，`InvokeAction` 也还没有
> handler。上面这些是定义；实现时它需要一个"在执行内部调用另一段命令"的能力，
> 而当前 VM 只有"调用函数"（P4），还没有"调用一段对象树"。

### 3.6 Function

纯函数：只能被表达式调用，没有副作用。它是 `Action` 的"值"版孪生。

```hola
Function {
    name: "full_name"
    locals: { first: "" last: "" }
    result: {{ locals.first + " " + locals.last }}
}
```

| 属性 | 说明 |
|---|---|
| `name` | 调用名，必须是 `ident`（字母/数字/下划线，`full_name`），因为它要出现在表达式里 |
| `locals` | **参数就是它**：键是参数名，值是默认值 |
| `result` | 一个表达式，函数的返回值 |

两种调用写法：表达式里 `{{ full_name(a, b) }}`（位置参数），或命令位置
`InvokeFunction { name: "full_name" args: { first: {{ locals.a }} last: {{ locals.b }} } into: "who" }`（命名参数，
把结果落地到 `locals`，用于"算一次、多处复用"）。参数、作用域、元数检查与失败语义见
[flow.md](./flow.md) §4.1。

### 3.7 Routine

**对象内部的**命名命令块：在声明它的那个对象的 `locals` 里展开执行（透明），
没有自己的作用域、没有参数、没有返回值。

```hola
Program {
    locals: { title: "" }

    Routine {
        name: "save_draft"
        Update { to: "memory.form" value: { title: {{ locals.title }} } into: "form" }
    }

    InvokeRoutine { name: "save_draft" }
}
```

| 属性 | 说明 |
|---|---|
| `name` | 块名，在**所在对象内部**唯一 |
| 子对象 | 命令，按文档顺序展开执行；`into:` 写所在对象的 `locals`，`it` 取展开点的值 |

`Routine` 是**声明**，不是命令：位置不影响执行顺序。它与 `Action` / `Function` 的
分工见 [flow.md](./flow.md) §4.3、§4.6。

## 4. 数据模型对象

### 4.1 Schema

**数据的形状**：一张表（实体类型）长什么样。行是普通的 object（有 `_id`、`_version`），
`Schema` 只描述它们可以有哪些字段。

```hola
Schema {
    name: "todo"
    unique_keys: ["name"]
    Property { name: "content" data_type: "string" required: true }
    Property { name: "done" data_type: "bool" default: false }
}
```

| 属性 | 说明 |
|---|---|
| `name` | 表名，行用 `"object.<name>"` 引用（这里是 `object.todo`） |
| `unique_keys` | 唯一键组合；冲突写入是错误 |
| 子对象 | `Property` 列表 |

行的形状、`_id`/`_version`、可序列化、权限边界见 [data-model.md](./data-model.md)；
读写命令见 [data-objects.md](./data-objects.md)。

### 4.2 Property

`Schema` 的字段定义。

```hola
Property {
    name: "owner"
    data_type: "string"
    lookup: {
        from: "user"
        filter: {{ it.user_id == meta.owner }}
    }
}
```

| 属性 | 说明 |
|---|---|
| `name` | 字段名 |
| `data_type` | 类型：类型名或类型表达式，见下 |
| `required` | 是否必填（`CreateObject` 时必须给值，或由 `default` 填） |
| `default` | 默认值，只在新行上填；可以是字面量、`Expr`、`Format` |
| `max_length` | 字符串最大长度 |
| `unique` | 是否唯一 |
| `formula` | 派生字段表达式（兼容槽位，本版不求值） |
| `lookup` | 关联查询（参数见下，本版未实现）。`filter` 是 `{{ }}`；它里面的上下文变量（`it` 是关联行、外层行叫什么）**未定**，见 [query.md](./query.md) §10 |

`data_type` 只接受两种形式（完整规则见 [data-model.md](./data-model.md) §2.1）：

- **类型名**：`"bool"`、`"int"`、`"float"`、`"string"`、`"list"`、`"object"` ——
  就是 [types.md](./types.md) 里的值类型；
- **类型表达式**：`Enum { values: [...] }`（本版只有这一个）。

这里**没有** `text`/`number`/`datetime`/`color`/`user_id` 这些名字，也**没有**
`list[string]` 这种参数化写法：

| 旧写法 | 现在的写法 |
|---|---|
| `text` | `string` |
| `number` | `int` 或 `float` |
| `color` | `string`（颜色字面量就是字符串，`#FF8800 is string` 为真） |
| `user_id` | `string` + `lookup` 表达关系 |
| `datetime` | **不可用**：语言没有日期类型（[types.md](./types.md) §9） |
| `list[string]` | `list`（元素类型不做参数化；需要约束就用 `Enum` 或校验） |

`lookup`：

```hola
lookup: {
    from: "object.todo"
    filter: {{ it.todo_list_id == meta._id }}
    order_by: "_created"
    limit: 30
}
```

### 4.3 Enum

字段的**值域约束**：值必须是清单里的一个字符串。用作 `Property.data_type` 的类型
表达式。

```hola
Property {
    name: "priority"
    data_type: Enum {
        values: ["low", "normal", "high"]
        default: "normal"
    }
}
```

| 属性 | 说明 |
|---|---|
| `values`（`enum` 是同义写法） | 非空、去重的字符串清单 |
| `default` | 可省略；给了必须是清单成员（否则编译期错误） |

存的是字符串本身，不是下标；写入清单外的值是错误；`null` 与字符串的其余规则照旧。
完整语义（存储形态、比较、`patch`、演进）见 [data-model.md](./data-model.md) §2.3。

## 5. 行为与命令对象

命令对象既可用于 `Action`，也可用于 `events` / `confirm.click` / `hooks.handlers`。

### 5.1 数据命令

读、写、以及"全部或全不"的语义定义在 [data-objects.md](./data-objects.md)；
这里是清单：

| 对象 | 常用属性 | 说明 |
|---|---|---|
| `UpdateObject` | `name`、`object_id`、`value`、`unset`、`if_version` | 改一行（`value` 是增量，按 `patch` 合并；`unset` 删键） |
| `CreateObject` | `name`、`value` | 新建一行 |
| `DeleteObject` | `name`、`object_id`、`confirm`、`if_version` | 删除一行 |
| `Query` | `from`、`filter`、`order_by`、`limit`、`offset`、`total_into`、`into` | 读表；`filter` 是 `{{ }}` 表达式（[query.md](./query.md)） |
| `Aggregate` | `from`、`filter`、`group_by`、`count`、`sum`、`min`、`max`、`avg`、`into` | 分组与聚合（[query.md](./query.md) §7） |
| `Transaction` | 子对象（或等价的 `steps:`）、`idempotency_key`、`into` | 原子：全成功或全不生效。步骤要么写在子对象里、要么写 `steps:` 列表，**编译成同一份已求值的清单**（不 emit `Call`），不是脚本（[data-objects.md](./data-objects.md) §4.2） |

### 5.2 调用命令

| 对象 | 常用属性 | 说明 |
|---|---|---|
| `InvokeAction` | `name`、`args` | 调用 `Action` |
| `ExecuteAction` | `action`、`args` | 兼容写法 |

内部复用只有 `InvokeAction`（调 `Action`）。`Service` 是**对外端点**，不是函数库，没有
`InvokeService`（[service.md](./service.md) §8）。

### 5.3 校验与条件

**校验是交互，不是数据规范。** 违反 `Shape` 的约束是数据错误（命令失败，
[data-model.md](./data-model.md) §2）；违反 `Validate` 的规则是**正常业务分支**，
返回错误码给界面显示。

```hola
Validate {
    into: "errors"
    shape: "signup"                          // 可选：拿 Shape 的约束当基线
    email:    { required: true format: "email" }
    password: { required: true min_length: 8 }
    confirm:  { equals: "password" }
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `into` | ✅ | 错误清单绑定的名字 |
| `shape` | | 复用某个 `Shape` 的字段约束作为基线；同名字段以本对象里写的为准 |
| 字段名 → 规则 | | 校验当前对象的 `locals`；`locals` 里没有的键按 `null` 处理 |

| 规则 | 说明 |
|---|---|
| `required` / `min_length` / `max_length` / `min` / `max` / `format` / `pattern` / `validate` | 与 `Property` 同一份词表（[values.md](./values.md) §1、§7） |
| `equals` | 与另一个字段相等（密码确认这类） |
| `required_if` | 表达式为真时才必填 |

| 方面 | 规定 |
|---|---|
| 失败 | **不失败**。校验不通过是正常结果，`into:` 绑错误清单 |
| 输出 | `{ 字段: 错误码 }`，每字段**只报第一条**（一次给用户 5 条同因错误没有意义） |
| 通过 | 空对象 `{}`，于是 `Branch { when: {{ !is_empty(locals.errors) }} }` 就是失败分支 |
| 错误码 | 封闭清单：`required`、`min_length`、`max_length`、`min`、`max`、`email_format`、`pattern`、`<Function 名>`（[values.md](./values.md) §8） |
| 文案 | **不在服务端**。客户端按错误码查 i18n（`packages/webclient-core/src/locales/`） |
| 副作用 | 没有：只读 `locals`，不写任何东西 |
| 失败 | **不失败**：返回错误码。要分支用 `Branch`，不要用 `on_error`（[failure.md](./failure.md) §11） |
| 谁能跑 | 服务端全部规则；客户端只能跑 `required` / 长度 / `min` / `max` / `format`（正则引擎不跨端，[values.md](./values.md) §7.6） |
| 顺序 | 按声明顺序逐字段检查；`shape:` 的规则先于本对象写的规则 |

> **兼容**：`ValidateLocals { … }` 是旧写法，等价于 `Validate { … into: "errors" }`。
> 新代码一律写 `Validate`。
>
> **当前实现**：`required` / `min_length` / `max_length` / `min` / `max` /
> `equals` / `required_if` / `format` / `pattern` / `validate` 已落地；
> `shape:` 复用完整的 `Property` 约束基线；`ValidateLocals` 兼容写法已接通。
> `validate: "Function"` 接收字段值，返回真值表示通过；`Property.validate`
> 在 `shape:` 基线里走同一条规则。

| 对象 | 常用属性 | 说明 |
|---|---|---|
| `Validate` | `into`、`shape`、字段名 → 规则 | 校验 `locals`，返回错误码清单 |
| `Assert` | `condition`、`message`、`code`、`details` | 不变量检查；为假即中止，**不可捕获**（[failure.md](./failure.md) §5） |
| `ConditionCheck` | `condition`、`on_false` | **兼容写法**：条件为真执行子命令，为假执行 `on_false`（[flow.md](./flow.md) §2.2） |

### 5.4 导航与界面命令

这些命令在**服务端**执行，结果不是属性，而是响应里的 `effects` 清单（[page.md](./page.md) §6）：

| 对象 | 常用属性 | 说明 |
|---|---|---|
| `RouteTo` | `route` | 跳转路由 → `navigate` |
| `ShowModal` | `name`、`args` | 打开模态框 → `open_modal`（树随本次响应下发） |
| `ShowAlert` | `text`、`title`、`tags`、`duration`、子对象 | 提示 → `alert`；子对象通常是可以带 `name`/`meta` 的按钮（[page.md](./page.md) §6） |
| `Refresh` | `args` | 重新渲染当前页 → 客户端重新取树 |
| `CloseModal` | — | 关闭模态框 → `close_modal` |
| `Logout` | — | 结束会话：清 `session` 并让身份失效（[session.md](./session.md) §4） |
| `ClearSession` | — | 只清 `session` 的数据，保留身份 |
| `SetSession` | `session`、`user` | **兼容写法**：`session` 写已声明的 `session.*` 槽；`user` 不在语言层设置（认证归宿主，写 `user` 是编译错误） |

### 5.5 流控容器

出现在**命令位置**，体是命令列表（不是子对象）。完整语义见 [flow.md](./flow.md)。

| 对象 | 常用属性 | 说明 |
|---|---|---|
| `Branch` | `when`、`otherwise`；子对象是主体 | 条件执行一段命令 |
| `Each` | `over`、`alt`、`when`、`index`；子对象是命令体 | 逐项执行；绑定 `it` |
| `InvokeFunction` | `name`、`args`、`into`、`when` | 调用纯函数并落地结果（§3.6） |
| `InvokeRoutine` | `name`、`when` | 展开所在对象里的 `Routine`（§3.7） |

单条命令的条件不用容器，直接在该命令上加 `when`。

## 6. 事件与钩子

### 6.1 是什么

事件是**元素**上的属性，值是一条命令（或命令列表）。它回答"用户点了这个按钮之后
跑哪些命令"。钩子是**页面/对象级**的同类东西，回答"什么时候、在什么条件下跑"。

```hola
Button {
    text: "Done"
    events: { click: UpdateObject { name: "object.todo" object_id: {{ locals.todo_id }} value: { done: true } } }
}
```

### 6.2 值的形状

| 写法 | 含义 |
|---|---|
| `click: Cmd { … }` | 一条命令 |
| `click: [ Cmd { … } Cmd2 { … } ]` | 按顺序执行（**没有原子性**，见 [data-objects.md](./data-objects.md) §4.6） |
| `click: []` | 什么也不做 |

命令**不能**在里面再包命令（`Cmd { … Cmd { … } }` 是编译期错误）——要顺序执行就
用列表。

### 6.3 执行语义

| 问题 | 规定 |
|---|---|
| 谁触发 | 渲染器/客户端，不是语言层 |
| 怎么路由回来 | 客户端只回对象的 `name`（**有 `events` 的对象必须有 `name`，页面内唯一**）；参数靠 `meta` 原样回传（[page.md](./page.md) §4） |
| 在哪执行 | 服务端一次执行（与 `Program` 同一条执行路径，见 [design.md](./design.md) §4） |
| 顺序 | 列表按书写顺序，逐个 `await` 完毕再下一个 |
| 失败 | 一条命令失败 → 该事件剩余的命令不执行，整个执行失败；该元素上写了 `on_error` 则就地处理（[failure.md](./failure.md)） |
| 能读什么 | `locals`、`values`（整页表单快照）、`meta`（该节点的参数快照）（[page.md](./page.md) §4）；`it` **不存在** —— 它在渲染时就结束了，要跨过来就把值写进 `meta` |
| 能写什么 | `into:` 写该元素的 `locals`；数据命令写存储 |
| 返回值 | 事件没有返回值；最后一条命令的返回值被丢弃 |
| 幂等 | 由命令自己保证（数据写入用 `if_version`/`idempotency_key`） |

### 6.4 事件名

常见事件名：`click`、`change`、`changed`、`check`、`toggle`、`select`、`input`。
名字由渲染器定义：语言层不校验，未知事件名不报错（渲染器不认识就不触发）。

兼容写法：`handlers: { click: … }` 与 `events` 等价。

`refresh` / `unload` 不是节点事件（它们没有 `name`，由客户端定时器与离页触发），
见 [page.md](./page.md) §4.4。

### 6.5 钩子 `hooks`

页面级钩子：

```hola
Page {
    name: "home"
    hooks: {
        load: {
            condition: {{ locals.ready == false }}
            handlers: [ Query { from: "object.todo" into: "todos" } ]
        }
    }
}
```

| 属性 | 说明 |
|---|---|
| 键名 | 钩子名；`load` / `refresh` / `unload` 的时机定在 [page.md](./page.md) §2.3（其他名字由渲染器定义） |
| `condition` | 可省略；为 `false` 时不执行（本版未接入，见下） |
| `handlers` | 一条命令或命令列表 |

> `hooks[].condition` 与旧文档里的 `Property.condition` 一样，属于**未接入**的
> 兼容槽位：它们是字符串表达式，本版不求值（[expressions.md](./expressions.md)
> §6.3）。写 `{{ … }}` 也不会被求值 —— 这个位置还没有实现。

### 6.6 本版状态

`Page` 的 `events` 已编译成独立事件 Program，POST 返回 `effects` 并重渲染；
`hooks.load`、`Page.valid`、`refresh`、`Modal` 树与 `open_modal` 已接入；
其它 hook、`ComponentUse` 与客户端资源协商仍在 P6。

## 7. 内置函数（`fn.*`）

> 这些是当前平台的遗留命名空间。新代码建议逐步迁移到 `std.*`；
> 过渡期内 `fn.*` 继续可用。

**将来**：`divide(a, b, precision, mode)` —— 十进制除法，精度与舍入可显式指定
（默认参数见 [types.md](./types.md) §9.4）。纯函数，但 `decimal` 还不存在，所以
排在它之后。

**实现状态**：已实现的是只依赖参数的那批（下表 + 上面的值层函数），且不带
`fn.` 前缀的写法同样可用（`len(x)` 与 `fn.len(x)` 是同一个函数）。它们随 `App`
自动安装（`hola_bytecode::builtins`）。其余函数都需要能力：`fn.now`/`fn.today` 要
时钟、`fn.random` 要随机源、`fn.format_datetime` 要时区 —— 这些属于
`hola_system`，按需安装，目前都还没有实现。变参已经支持
（`Arity::AtLeast`），`fn.coalesce(...)` 就是靠它。

| 已实现 | 说明 |
|---|---|
| `len(value)` | 字符串按**字符**数，容器按元素数；`null` 得 `null` |
| `str(value)` | 转字符串（对象的显示形式） |
| `int(value)` | 转整数（浮点截断，字符串可解析） |
| `float(value)` | 转浮点 |
| `bool(value)` | 转布尔（按真值表） |
| `abs(number)` | 绝对值 |
| `is_empty(value)` | 长度为零；`null` 为 `true` |
| `join(list, separator)` | 元素的字符串形式拼接 |
| `clamp(value, min, max)` | 限制在区间内 |
| `round_to(value, decimals)` | 舍入到指定小数位；`decimals` ≤ 0 得整数。`decimal` 用 half-even；`float` 仍是浮点路径的舍入（[types.md](./types.md) §9.4） |
| `coalesce(a, b, …)` | 第一个非 `null` 的参数；全为 `null` 得 `null` |

**值层函数也已落地**：`trim` / `upper` / `lower` / `split` / `replace` /
`starts_with` / `ends_with` / `index_of` / `pad_start` / `pad_end`（字符串），
`sort` / `unique` / `reverse` / `flatten` / `sum` / `avg` / `min` / `max` /
`take` / `skip`（集合），`format_number`（数字显示），`matches`（正则）。
语义与边界以 [values.md](./values.md) §2、§3、§5、§7 为准；`fn.` 前缀与裸名等价。

| 函数 | 说明 |
|---|---|
| `fn.random(start, end)` | 区间随机整数 |
| `fn.random_color()` | 主题随机颜色 |
| `fn.lastdays(count)` | 最近 N 天日期列表 |
| `fn.join(list, separator)` | 字符串连接 |
| `fn.version_greater_than(a, b)` | 版本比较 |
| `fn.format_datetime(format, datetime)` | 日期格式化 |
| `fn.now()` | 当前时间戳（毫秒） |
| `fn.now_iso()` | 当前 ISO 时间 |
| `fn.today()` | 今天日期 |
| `fn.is_empty(value)` | 是否为空 |
| `fn.coalesce(...)` | 第一个非空值 |
| `fn.clamp(value, min, max)` | 限制范围 |
| `fn.round_to(value, decimals)` | 四舍五入到指定小数位 |
| `fn.age(birthdate)` | 计算年龄 |
| `fn.abs(number)` | 绝对值 |
| `fn.len(value)` | 字符串/列表/对象长度 |
| `fn.int(value)` | 转整数 |
| `fn.float(value)` | 转浮点数 |
| `fn.str(value)` | 转字符串 |
| `fn.bool(value)` | 转布尔 |

### 集合辅助写法

旧代码中常见：

```hola
formula: "len(filter(meta.todos).done == true) * 100 / len(meta.todos)"
formula: "every(meta.todos).done == true"
```

这里的 `filter` / `every` 不是普通函数，而是**查询辅助写法**：

- `filter(collection).field == value`：筛选；
- `every(collection).field == value`：判断是否全部满足；
- `len(...)`：取长度。

新脚本建议使用更明确的集合方法（设计中的 `std.list.*`），例如
`meta.todos.where(...)` / `meta.todos.count(...)`。

## 8. 已知实现差异

新的 `highorder` Web 客户端仍在迁移中，部分渲染器接受别名：

| 语言规范写法 | 兼容别名 |
|---|---|
| `Row` | `row_line` |
| `Navbar` / `NavBar` | `nav_bar` |
| `Progressbar` / `ProgressBar` | `progress_bar` |
| `Divider` | `separator` |
| `DataTable` 的子对象 | 部分渲染器读取 `columns` |
| `Menu` 的子对象 | 部分渲染器读取 `items` |

**语言层面的规范写法**是「子对象」；编译后渲染树统一落到 `children`。别名只用于
兼容旧渲染器，不应在新代码中使用。

## 9. 相关文档

- [language-spec.md](./language-spec.md)：语法
- [expressions.md](./expressions.md)：表达式规范
- [query-objects.md](./query-objects.md)：查询、表达式与模板对象
- [ui-objects.md](./ui-objects.md)：界面对象
- [namespace.md](./namespace.md)：命名空间
