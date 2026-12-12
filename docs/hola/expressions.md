# Hola 表达式规范（草案）

> 状态：目标规范 + 实现现状。
>
> 本文定义 Hola 表达式的入口、语法、求值语义和兼容方式。
> 结构语法见 [language-spec.md](./language-spec.md)，内置对象见
> [builtin-objects.md](./builtin-objects.md)。

## 1. 结论：`{{ ... }}` 是唯一规范表达式入口

先明确几个概念：

- **`"..."` 本身只是字符串字面量，不是表达式。**
- **`{{ ... }}` 是唯一规范表达式入口。**
- **`Expr { expr: "..." }` 是保留的内置对象**，用于少数需要显式表达式节点的
  API 或兼容场景；它不是第二种规范表达式语法。
- **`Format { format: "..." }` 是保留的模板对象**，不是表达式。
- `formula: "..."`、`condition: "..."` 是历史兼容槽位（`filter` 已经改用 `{{ }}`，
  见 [query.md](./query.md)），
  最终应迁移到 `{{ ... }}`。
- 编辑器没有第二份 JS parser：它通过 wasm 使用同一个 Rust parser
  （[editor-support.md](./editor-support.md)）。

| 写法 | 是什么 | 由谁解析 | 现状 |
|---|---|---|---|
| `"1 + 2"` | 字符串字面量 | Hola 解析器 | ✅ 不会自动求值 |
| `{{ 1 + 2 }}` | **唯一规范表达式** | Hola parser → 编译器 → VM | ✅ 全语法；编辑器复用同一 parser |
| `Expr { expr: "1 + 2" }` | 兼容表达式对象 | 统一 parser | ✅ 不是第二套语法 |
| `filter: {{ it.done == true }}` | 查询过滤（**已规范化**） | Hola 编译器 | ✅ 见 [query.md](./query.md) |
| `formula: "..."` | 派生字段兼容槽位 | 无求值器 | ❌ 不实现；不产生效果 |
| `condition: "..."` | 条件兼容槽位 | 无求值器 | ❌ 不实现；不产生效果 |
| `Format { format: "{it.name}" }` | 兼容模板对象 | 命名占位符展开 | ✅ 模板，不是表达式 |

所以规范上只有**一种表达式语法**：`{{ ... }}`。
`Expr` 是对象层的特殊载体，`Format` 是模板；旧字符串槽位只用于兼容。

## 2. 表达式入口

### 2.1 `{{ ... }}`：唯一规范入口

```hola
PlainText {
    visible: {{ "admin" in user.roles }}
    text: {{ user.profile?.display_name ?? user.name }}
}
```

- 只能作为**值**出现：属性值、列表元素、参数值等。
- 编译期解析为表达式 AST。
- 纯计算，不包含赋值、分支语句、循环或函数定义 —— 语言没有语句层
  （[design.md](./design.md) §2）。
- 所有新代码都使用这一形式。

### 2.2 `Expr`：保留的内置对象

`Expr` 是内置对象，不是新的表达式语法：

```hola
value: Expr { expr: "it.done" }
```

适用场景：

- 某些既有 API 明确要求一个 `Expr` 对象，而不是直接值；
- 需要在对象树中显式保留一个表达式节点；
- 兼容旧应用。

约束：

- `expr` 字符串仍由**同一套表达式 parser**解析；
- 常规代码优先写 `{{ ... }}`，不要用 `Expr` 作为默认写法；
- `Expr` 不废弃，但也不再扩展为第二套语法；当前实现不读取 `Expr.expr`。

### 2.3 `Format`：保留的模板对象

```hola
Format { format: "{it.name}" }
```

`{path}` 是字段占位符，不是完整表达式。模板可以理解为：

```text
"{it.name}"  ≈  "" + str(it.name)
```

`Format` 保留为模板对象。模板的正式语法可以后续扩展为 `{expression}`，
但应与表达式 parser 共用 AST，而不是继续用字符串替换。

### 2.4 旧字符串槽位：仅兼容

以下属性在历史对象中表示表达式：

| 对象/属性 | 上下文 | 说明 |
|---|---|---|
| `Query { filter: {{ ... }} }` | `it`、`user`、`locals` | 查询过滤；**已规范化**，见 [query.md](./query.md) |
| `Property { formula: "..." }` | `meta`、`this` | 派生字段 |
| `hooks[].condition` | `route`、`user`、`page` | 页面钩子条件 |
| `ConditionCheck { condition: "..." }` | 当前上下文 | 条件检查 |

兼容规则：

- 用同一套表达式 parser 解析；
- 允许旧别名：`and` / `or` / `not`、`$var`、`a if cond else b`；
- `$var` 是**冻结**的旧别名：不再新增 `$` 开头的语法（[language-spec.md](./language-spec.md) §7）；
- 未加 `{{ }}` 的普通字符串仍然是字符串，不会自动变成表达式；
- 新代码迁移到 `{{ ... }}`；`Expr` 保留用于特殊情况。

## 3. 表达式语法（EBNF）

```ebnf
expression      = conditional ;

conditional     = nullCoalescing ,
                  [ "?" expression ":" expression ] ;   (* 右结合 *)

nullCoalescing  = logicalOr , { "??" logicalOr } ;          (* 左结合 *)

logicalOr       = logicalAnd , { ( "||" | "or" ) logicalAnd } ;

logicalAnd      = equality , { ( "&&" | "and" ) equality } ;

equality        = relational , { ( "==" | "!=" ) relational } ;

relational      = additive ,
                  { ( "<" | "<=" | ">" | ">="
                    | [ "not" ] "in" ) additive } ;

additive        = multiplicative , { ( "+" | "-" ) multiplicative } ;

multiplicative  = unary , { ( "*" | "/" | "%" ) unary } ;

unary           = ( "!" | "not" | "-" | "+" ) unary
                | power ;

power           = postfix , [ "**" unary ] ;                (* 右结合 *)

postfix         = primary , { memberSuffix } ;

memberSuffix    = "." identifier
                | "?." identifier
                | "[" expression "]"
                | "[" [ expression ] ":" [ expression ] "]"
                | "(" [ arguments ] ")" ;

primary         = literal
                | identifier
                | "(" expression ")"
                | listLiteral
                | objectLiteral ;

literal         = nullLiteral
                | boolLiteral
                | numberLiteral
                | stringLiteral
                | colorLiteral ;

listLiteral     = "[" [ expression { "," expression } ] "]" ;

objectLiteral   = "{" [ property { "," property } ] "}" ;

property        = ( identifier | stringLiteral ) ":" expression ;

arguments       = expression { "," expression } ;
```

### 运算符优先级

从高到低：

| 优先级 | 运算符 | 结合性 | 说明 |
|---|---|---|---|
| 1 | `.` `?.` `[]` `()` | 左 | 成员、索引、调用 |
| 2 | `**` | 右 | 幂 |
| 3 | `!` `not` `-` `+` | 右 | 一元 |
| 4 | `*` `/` `%` | 左 | 乘除 |
| 5 | `+` `-` | 左 | 加减 |
| 6 | `<` `<=` `>` `>=` `in` `not in` | 左 | 比较/成员 |
| 7 | `==` `!=` | 左 | 相等 |
| 8 | `&&` `and` | 左 | 逻辑与 |
| 9 | \|\| / `or` | 左 | 逻辑或 |
| 10 | `??` | 左 | 空值合并 |
| 11 | `?:` | 右 | 条件表达式 |

`-2 ** 2` 解析为 `-(2 ** 2)`；`2 ** 3 ** 2` 解析为 `2 ** (3 ** 2)`。

## 4. 值类型

| 类型 | 字面量示例 | 说明 |
|---|---|---|
| `null` | `null` | 空值 |
| `bool` | `true`、`false` | 布尔 |
| `int` | `42`、`1_000` | 64 位整数 |
| `bigint` | `99999999999999999999` | 任意精度整数（超出 `i64` 自动升级） |
| `decimal` | `3.14`、`0.5`、`12.50` | 任意精度十进制；scale 来自字面量 |
| `float` | `3.14 as float` | 浮点数；**没有面量**，要显式 `as` |
| `string` | `"hi"`、`'hi'` | UTF-8 字符串 |
| `color` | `#FF8800`、`#abc` | 颜色 |
| `list` | `[1, 2, 3]` | 有序列表 |
| `object` | `{ id: 1, done: false }` | 键值对象 |

数字不使用 JavaScript 的 number 语义；`int` / `bigint` / `decimal` / `float`
分开处理，只允许精确提升（[types.md](./types.md) §9.2）。

## 5. 语义约定

> 值类型本身（有哪些类型、相等、显示、`is`/`as`）见 [types.md](./types.md)；
> 本节是运算与求值层面的约定。

### 5.1 真值

以下值在条件中为 `false`：

- `null`
- `false`
- `0`、`0.0`
- `""`
- `[]`
- `{}`

其他值为 `true`。

### 5.2 空值传播

- `?.`：左侧为 `null` 时短路返回 `null`。
- 算术、比较、索引遇到 `null` 时返回 `null`（`==` / `!=` 除外）。
- `??`：左侧为 `null` 时返回右侧，否则返回左侧。
- 缺失字段返回 `null`；未知根变量是错误，不是 `null`。

> 实现状态：全部已落地。算术、比较、索引、切片遇到 `null` 都返回 `null`，不是
> 报错；`?.` 已能解析。
>
> 注意 `?.` 与 `.` 目前**行为相同**：`.` 遇到 `null` 左侧本来就返回 `null`，
> 所以 `?.` 现在只是给读代码的人看的显式写法。真正的区别要等静态检查区分两者
> （`. 要求对象、?. 允许缺失`）—— 这是语言层将来的事，不是 VM 的事。
> 决策与理由见 `vm-migration.md` R5。

```hola
{{ user.profile?.age ?? 0 }}
```

### 5.3 相等

- `null == null` 为 `true`；
- 不同基础类型不相等；
- `int` / `float` 按数值比较（`1 == 1.0`），二进制浮点遵循 IEEE 754：
  `NaN != NaN`、`-0.0 == 0.0`（与 Rust 的 `PartialEq` 一致）；
- 字符串按内容比较；
- 列表/元组按深度比较；对象按键和值的集合比较，键顺序无关；
- `some(x) == some(y)` 当且仅当 `x == y`；
- 同一个共享实例先按指针判等，不下降；
- `!=` 是 `==` 的反面。

深度有上限：比较最多下降 64 层容器（`depth::MAX_VALUE_DEPTH`，恰好 64 层仍可比，
第 65 层报 `MaxValueDepth`），超过报错而不是爆栈 —— 值图是运行期用循环拼出来的，
深度和源码无关。
格式化同一个图时超过上限读作 `…`（格式化不能返回错误）。

### 5.4 运算

| 运算 | 规则 |
|---|---|
| `+` | 数字相加；字符串拼接；列表拼接；其他组合报错 |
| `-` `*` `/` `%` `**` | 只接受数字；`/` 返回浮点；除零报错。**会变**：`decimal` 落地后 `/` 返回精确十进制，`int`/`float` 不再隐式混算（[types.md](./types.md) §9.2） |
| `<` `<=` `>` `>=` | 数字或字符串比较；其他类型报错 |
| `in` | 列表成员、对象 key、字符串子串；`null` 为 `false` |
| `&&` / \|\| | 短路，返回布尔值 |
| `??` | 只判断 `null`，返回左值或右值 |
| `?:` | 条件为真时求值左分支，否则右分支；惰性求值 |

字符串与数字混合相加报错，需显式 `str(number)`。

### 5.5 索引与切片

- `list[i]`、`string[i]`、`object[key]`；
- 负索引从末尾开始；
- 越界或缺失返回 `null`；字符串按**字符**取（`"héllo"[1]` 是 `é`），
  不是字节；
- `?.` 读到 `null` 时短路，取 `null`。

### 5.5.1 切片

- `list[start:end]`、`string[start:end]`、`tuple[start:end]`，`end` 不包含；
- 两端都可省略：`[1:]`、`[:2]`、`[:]`；
- 负值从末尾算（`[-2:]` 是最后两个）；
- 越界**截断**而不是报错（`[0:999]` 是整个值），`start > end` 得空值；
- 字符串按**字符**切（`"héllo"[1:3]` 得 `él`，2 个字符 3 个字节）；
- 左边是 `null` 得 `null`（§5.2），不可切的值（数字等）是错误。

```hola
{{ title[:8] }}     {{ items[1:] }}     {{ path[-3:] }}
```

### 5.6 调用

- `名字(参数…)`，名字可以带点：`len(x)`、`fn.now()`；
- 参数从左到右求值，按值传递，先全部求完再进入函数；
- 参数个数/类型由函数自己定义，个数不对是运行期错误；
- 未知函数**编译期**就报错，带行列与名字：
  `demo.hola:2:25: no function named \`fn.now\``（宿主声明它实现了哪些函数，
  编译器照着查；命令同理，拼错时会给建议）；
- 调用**不插入 `Await`**：能直接返回值的函数是纯函数，只有*命令*可能异步
  （见 `vm-async.md` §3）；
- 编译器不认识任何函数名 —— 调用和命令一样 lowering 成 `Call { hash }`，
  由运行时决定谁应答，所以加一个 `fn.today` 只是宿主的事，不动编译器；
- 用户自定义函数尚未支持。

纯函数（`len`/`str`/`int`/`float`/`bool`/`abs`/`is_empty`）由
`hola_bytecode::builtins` 提供，装了 `App` 就一定有；有副作用或需要能力的
（`fn.now`、控制台、网络）由宿主安装，见 `builtin-objects.md` §7。

## 6. 上下文与作用域

### 6.1 根变量，以及它们存在的位置

| 变量 | 是什么 | 在哪存在 | 可写吗 | 状态 |
|---|---|---|---|---|
| `locals` | 当前对象作用域的局部值 | 全程序 | `into:` 写 | ✅ 已实现（`Program.locals`，[design.md](./design.md) §2.1） |
| `user` | 当前请求的身份 | 全程序 | ❌ 只读 | ✅ 默认匿名 + 宿主注入 + HTTP 身份头/吊销（[session.md](./session.md) §3） |
| `it` | 当前行 / 元素 | `Query.filter`、`Aggregate.filter`、`Each` 体、`Foreach` 体 | ❌ | ✅ [flow.md](./flow.md) §3.3、[query.md](./query.md) §3 |
| `it_index` | `Foreach` 当前行序号（从 0 开始） | `Foreach` 体（渲染位置） | ❌ | ✅ [page.md](./page.md) §2.2 |
| `error` | 当前失败的描述 | `on_error` 体 | ❌ | ✅ [failure.md](./failure.md) §6 |
| `values` | 整页表单的当前值（输入对象的 `name` → 值） | **事件处理器** | ❌ 只读 | ✅ [page.md](./page.md) §4.3 |
| `meta` | 触发节点的参数快照（客户端原样回传） | **事件处理器** | ❌ 只读 | ✅ [page.md](./page.md) §4.2 |

**一个根变量只有在它出现的位置真的会绑定它时才存在**；在这七个之外写任何一个名字都是
编译期错误（`unknown variable`），不是 `null`。

两个容易混的地方：

- `meta` 既是**根变量**（事件处理器里读）又是**属性**（动作节点上写，值在渲染时求值，
  能用 `it`/`it_index`）。属性侧写的是“什么进快照”，变量侧读的是“快照里有什么”；
- `values` 是整页表单快照，与 `locals` **不合并**：要用输入值就显式读 `values.x`，
  要落到页面状态就用命令 `into:`。

其它曾经出现过的名字（`route` / `params` / `field` / `value` / `app` /
`platform` / `page_size`）见 §6.2。

`locals` 的形状与生命周期：

- 每次执行一份（一个请求/一次 `run`），不跨执行保留；`Page` 的一次渲染也是一次执行
  （[page.md](./page.md) §2）；
- 由 `Program.locals`（或 `Action.locals`）声明，没有声明就是 `{}`；
- 表达式**读**它；命令用 `into:` 写它；这是唯一的写入口。

### 6.2 其余上下文变量：**还没有定义**

下面这些名字在旧文档、旧表达式（`filter`/`formula`）和平台扩展里出现过。它们
不在这版语言里 —— 既没有实现，也没有定义语义。列出来是为了让读到旧代码的人
知道它们**不该被依赖**，以及将来它们各自要意味着什么：

| 名字 | 将来会是什么 | 需要先有什么 |
|---|---|---|
| `app` | 当前应用信息 | 宿主注入（还没有） |
| `route` | 当前路由 | **不做**：URL 的路径参数与 query 直接绑进 `locals`，没有单独的 `route`/`params` 根变量（[page.md](./page.md) §2） |
| `platform` | 平台信息（`Page.valid` 用） | 客户端上报的事实，由服务端判断（[page.md](./page.md) §5.5） |
| `page_size` | 屏幕尺寸分档（`Page.valid` 用） | 同上 |
| `field` | 当前表格单元格 | `TableColumn` 渲染（还没有） |
| `value` | 当前输入值（单数） | **已改名**：用 `values`（§6.1），旧的 `value` 不再引入 |
| `player` | 应用用户档案（已删除的类型） | —— 不要再用 |

已经定下来的（不在本表）：`it_index`、`values`、`meta` 见 §6.1。

**规则**（同 §6.1）：一个根变量只有在**它出现的位置真的会绑定它**时才存在。`value` 将来
只在输入事件里，`route` / `params` 将来只在 `Page` 里；在这些位置之外使用它们，仍是
`unknown variable`。不做"全局命名空间里塞一堆 null"。
### 6.3 兼容槽位

`filter`、`formula`、`condition` 这些属性在旧文件里是**字符串表达式**
（`"it.done == false"`），历史上由另一个求值器执行。本版把它们视为**兼容槽位**：

- 它们是字符串，不是表达式，**不会自动求值**；
- 新代码用 `{{ ... }}`；一个槽位里的字符串在实现前不会产生任何效果；
- 相关对象（`Expr`、`Format`）的状态见 [query-objects.md](./query-objects.md) §1.5。

## 7. 求值与错误

- 表达式是纯计算，不能写状态、不能调用有副作用的操作；
- `now()`、`random()`、`today()` 等是不确定函数，由宿主提供；
  测试/回放时可注入固定时钟和随机源；
- 求值错误产生结构化诊断（位置、代码、消息）；
- 单个绑定失败不应导致整页崩溃，UI 应显示错误占位；
- 编译期能判定的错误（未知根变量、未知函数、类型明显不符）应尽早报错；
- 运行期错误（类型不匹配、除零、越界）由表达式边界捕获。

## 8. 兼容模式

旧字符串槽位按以下规则解析：

| 旧写法 | 规范写法 |
|---|---|
| `a and b` | `a && b` |
| `a or b` | `a` \|\| `b` |
| `not a` | `!a` |
| `x in list` | `x in list` |
| `a if cond else b` | `cond ? a : b` |
| `$user.name` | `user.name` |
| `it.done == true` | 同义 |

`Format` 不进入表达式 parser；它使用独立的模板语法。

## 9. 实现现状

| 入口 | Parser | Evaluator | 状态 |
|---|---|---|---|
| Rust `{{ ... }}` | `hola_parser` 的完整表达式文法 | 编译为字节码、由 `hola_vm` 求值 | ✅ |
| 编辑器 `{{ ... }}` | 同一个 `hola_parser`（`hola_wasm`） | 不执行用户代码；只高亮/lint | ✅ |
| `Expr.expr` | 字符串拆分 | 统一表达式 compiler | ✅ |
| `Query.filter` | `{{ ... }}` | 编译器 → store 契约 | ✅ 见 [query.md](./query.md) |
| `Property.formula` | 字符串 | 不求值 | ❌ 保留槽位，无效果 |
| `hooks[].condition` | 字符串 | 不求值 | ❌ 保留槽位，无效果 |
| `Format.format` | 模板字符串 | 命名占位符展开 | ✅ |

Rust 表达式 parser 当前支持：

- 字面量、变量、成员访问 `a.b`、可选访问 `a?.b`、索引 `a[i]`、切片 `a[1:3]`、列表；
- `+ - * / %`、`**`（右结合）、比较、`in`、`is` / `as`、`&& || !`、一元 `-`、分组；
- `??`（`null` 合并）与 `?:`（三元，右结合，惰性）；
- `&&` / `||` 已按 §5.4 短路求值（`false && (1 / 0)` 不会求值右侧）；
- 调用 `f(...)`，含点分名 `fn.len(...)` 与应用内 `Function.name`；
- `and` / `or` / `not` 是旧兼容写法，规范写法是 `&&` / `||` / `!`；
- 表达式内对象字面量（`{{ { a: 1 } }}`）不在当前文法里；对象写在属性值或
  `locals` 位置；字符串模板 `${}` 也不存在，`"..."` 就是字面文本。

求值侧：`{{ }}` 编译为 `Unit` 字节码，由 `hola_vm` 执行；运算/比较/索引/迭代
走协议（字符串与列表的 `+`、字符串比较、`list[i]`、`obj[key]` 均已可用）。
运行期错误带对象树路径（如 `Program.ConsoleOut.text`）与指令位置。

旧字符串 evaluator 已删除；`Property.formula` / `hooks[].condition` 保留为无效果
兼容槽位；`Expr`/`Format` 已接入，但新代码仍应使用 `{{ }}`。

## 10. 迁移建议

1. **一套 parser/AST**：Rust 实现，编译为 WASM 供浏览器使用。
2. **共用语义**：`{{ }}`、`Expr` 与旧字符串槽位都解析到同一 AST；
   旧槽位启用 compat 模式。
3. **先补纯表达式**：`%`、`**`、`in`、`??`、`?.`、`?:`、切片、对象字面量。
4. **替换 ad-hoc evaluator**：删除字符串拆分式求值。
5. **`Format` 独立**：模板编译为字符串拼接 + 表达式。
6. **一致性测试**：Rust 与 JS/WASM 跑同一批表达式用例。
7. **迁移旧槽位**：`formula`/`condition` 新代码使用 `{{ }}`（`filter` 已迁移）；
   `Expr` 保留为内置对象，用于特殊情况。

## 11. 示例

```hola
// UI 绑定
PlainText {
    visible: {{ "admin" in user.roles }}
    text: {{ user.profile?.display_name ?? user.name }}
}

// 派生字段
Property {
    name: "progress"
    formula: {{ meta.total == 0 ? 0 : meta.done * 100 / meta.total }}
}

// 查询过滤（新写法）
Query {
    from: "object.todo"
    filter: {{ it.owner == user.user_id && !it.done }}
}

// 保留的模板对象：不是表达式
PlainText {
    text: Format { format: "{it.content}" }
}

// 保留的内置表达式对象：特殊场景使用
value: Expr { expr: "it.done" }

// 列表/对象字面量
value: {{ { id: it._id, done: it.done } }}
```

## 12. 相关文档

- [language-spec.md](./language-spec.md)：结构语法
- [builtin-objects.md](./builtin-objects.md)：对象、命令、内置函数
- [query-objects.md](./query-objects.md)：`Query`、`Filter`、`Formula` 等
- [ui-objects.md](./ui-objects.md)：界面对象
