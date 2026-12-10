# 流控：分支、循环、函数

本文定义**一个值怎么选、一段命令跑几次、一段逻辑怎么复用**。

> 状态：**规范草案，全部未实现**。本版已实现的流控只有表达式里的 `?:` / `??` /
> `&&` / `||` 和 `JumpIf*` 指令（[expressions.md](./expressions.md) §5.1、§5.4）。本文的
> `when`、`Branch`、`Each`、`Function` 都还没有生产者。
>
> 相关：[design.md](./design.md) §2（声明而不是语句）、
> [expressions.md](./expressions.md) §6（作用域）、
> [query-objects.md](./query-objects.md)（`Match` / `Foreach`）、
> [data-objects.md](./data-objects.md)（数据命令与 `Transaction`）。

## 1. 准入规则

一个流控构造要被收进语言，必须同时满足：

1. 能用"参数、语义、失败、可见性"四句话写完（[spec-status.md](./spec-status.md) §6）；
2. **不引入新的求值顺序概念**——顺序仍然只有一个：文档顺序 / 列表顺序；
3. 不需要可变绑定：它能读 `locals`、能写 `into:`，但不能"先赋值再改"。

凡是靠"逐句执行 + 中途改状态"才成立的构造（`while`、`break`、`continue`、
`return`、`try`、赋值、闭包），一律不进语言。这不是"以后再说"，是与
[design.md](./design.md) §2"没有语句层"直接冲突。

按这条规则，缺的只有三件事：**选一条路**、**跑 N 次**、**复用一段**。

## 2. 分支

### 2.1 表达式内（已实现）

`?:`、`??`、`&&` / `||`。值的选择用它们，不需要任何对象。

### 2.2 单条命令：`when`

任何命令都可以带一个 `when`：

```hola
CreateObject {
    when: {{ locals.ready }}
    name: "object.todo"
    value: { title: {{ locals.title }} }
}
```

| 方面 | 规定 |
|---|---|
| 值 | 一个表达式；按 [expressions.md](./expressions.md) §5.1 的真值表判断 |
| 真 | 命令按原样执行 |
| 假 | 命令**不执行**，`into:` 绑 `null`（与"命令没有返回值"一致） |
| 求值失败 | `when` 里的表达式出错 → **整个执行失败**，不是静默当 `false` |
| 谁处理 | **编译器**：`when` 是包在命令外面的一个 `JumpIfNot`，不传给 handler |

最后一条是硬规定：`when` 属于**语言层**，不是命令参数。命令 lowering 成
`Call { hash }` 时，`when` 必须被剥掉，否则每个 handler 都得自己判一次、
且行为不一致。

`when` 可以出现在任何**命令**上：`Program` / `Action` / `Service` / `Routine` 的子对象、
`Branch` / `Each` 的主体、`otherwise` / `alt` / `click` 这些命令列表里。
（分支决定"走不走"；"失败了怎么办"是另一件事，见 [failure.md](./failure.md)。）
**不能**出现在 `Transaction` 的步骤上（子对象和 `steps:` 都一样）：整份步骤清单在
进入事务**之前**就求值完（[data-objects.md](./data-objects.md) §4.2），`when` 的条件
只能被算一次、且算在"还没进事务"的时候，与"命令即将执行时求值"冲突 —— 写进去是
编译期错误。

### 2.3 一段命令：`Branch`

一段命令要共用一个条件时，用容器，不要给每条都抄一遍 `when`：

```hola
Branch {
    when: {{ locals.ready }}

    CreateObject { name: "object.todo" value: { title: {{ locals.title }} } }
    UpdateObject { name: "object.draft" object_id: {{ locals.draft_id }}
                   value: { saved: true } }
    ConsoleOut   { text: "saved" }

    otherwise: [
        ConsoleOut { text: "not ready" }
    ]
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `when` | ✅ | 条件表达式，**只求值一次** |
| 子对象 | ✅ | 条件为真时按文档顺序执行的**命令**（就是它的主体，不需要 `then:`；三段式顺序见 [language-spec.md](./language-spec.md) §4.1） |
| `otherwise` | | 条件为假时执行的命令列表；省略等于什么都不做 |

- **主体是子对象**：对象的 child 默认有意义，命令容器的 child 就是命令。只有"第二条序列"
  （`otherwise`）才当属性——一个对象只能有一个 children 区；
- `Branch` 是容器，不是命令：它的 child 是命令，而命令**不接受** child
  （[builtin-objects.md](./builtin-objects.md) §6.2）；
- `Branch` 自身**不产生值**，不接受 `into:`（要值就在叶子命令上 `into:`）；
- 某一侧执行失败 → 后面不再执行，`Branch` 失败，调用者的剩余命令也不执行
  （与普通命令序列一致；要就地处理失败，见 [failure.md](./failure.md) 的 `on_error`）；
- `Branch` 可以出现在任何命令位置，包括另一个 `Branch` 的 `otherwise` 里。

`otherwise` **必须存在**，不是语法糖。理由：条件**不保证是纯的** ——
`{{ fn.now() > locals.deadline }}`、`{{ fn.random(1, 6) == 6 }}` 每次求值都可能
不同（[expressions.md](./expressions.md) §7 明确允许不确定函数）。写成两条互斥的
`when:` 会求值两次，于是可能出现"两个分支都没走"或"都走了"。`Branch` 规定
**条件只求值一次**，这条路被堵死。

### 2.4 值内：`Match`

多分支**取值**用 `Match`（[query-objects.md](./query-objects.md) §1.4），不是命令：

```hola
Match {
    value: {{ locals.state }}
    default: "unknown"
    CaseValue { case: "draft" value: "草稿" }
    CaseValue { case: "done"  value: "完成" }
}
```

`when` / `Branch` 解决的是"执行或不执行"，`Match` 解决的是"取哪个值"。两者不互相
替代，也不允许对方越界：`Match` 不做命令，`Branch` 不返回值。

### 2.5 多路分支

不新增构造，嵌套就是 else-if：

```hola
Branch {
    when: {{ locals.state == "draft" }}
    …做点什么…
    otherwise: [
        Branch {
            when: {{ locals.state == "done" }}
            …做点什么…
        }
    ]
}
```

三段以上说明该提取：写成一个 `Action`，用 `InvokeAction { args: { state: … } }`
调用，让它自己的 `Branch` 去分。和"循环体要有名字"是同一条纪律。

## 3. 循环

### 3.1 `Each`：命令位置

```hola
Each {
    over: {{ locals.drafts }}

    CreateObject { name: "object.todo" value: { title: {{ it.title }} } }
    ConsoleOut   { text: {{ "saved " + it.title }} }

    alt: [ ConsoleOut { text: "nothing to save" } ]
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `over` | ✅ | 集合；求值一次后取**快照** |
| 子对象 | ✅ | 每个元素按文档顺序执行的**命令**（主体就是子对象，不需要 `steps:`） |
| `alt` | | 空集合（长度 0）时执行的命令列表 |
| `index` | | 可选：绑定 0 起下标的**变量名**，写进当前对象的 `locals`（见 §3.4） |
| `when` | | 可选；为假时整个循环跳过（`alt` 也不跑） |

- 顺序：元素顺序 = 集合顺序，逐项执行完再下一项，不并行；
- `over` 不是集合（数字、字符串、`null`）→ **错误**，不静默跳过；
- 迭代期间集合被改（子对象里 `CreateObject` 到同一张表）→ **看不到**，因为
  `over` 取的是快照。要"边遍历边追加"，先把目标写进另一个表；
- `Each` 不产生值，不接受 `into:`。

### 3.2 `Foreach`：值 / 渲染位置

`Foreach`（[query-objects.md](./query-objects.md) §1.3）是同一个想法在**值位置**的
形态：`model` + 元素模板 + `alt`，产出渲染结果，不做副作用。

| | `Each` | `Foreach` |
|---|---|---|
| 位置 | 命令位置 | 值 / 渲染位置 |
| 体 | 子对象（命令） | 子对象（元素模板） |
| 用途 | 副作用（写数据、打印） | 产出界面 |
| 空集合 | `alt` | `alt` |
| 失败 | 一条失败则整个失败 | 单个元素失败 → 该元素显示错误占位，不影响其他（[expressions.md](./expressions.md) §7） |

一个 `Each` 里可以放 `Foreach`，反之不行（`Foreach` 的模板不是命令位置）。

### 3.3 `it` 的绑定

`it` 是**唯一**由循环引入的根变量：

| 问题 | 规定 |
|---|---|
| 在哪存在 | `Each` 的子对象与 `alt`、`Foreach` 的元素模板、`Query.filter`（[query.md](./query.md) §3）里；其余位置写 `it` 仍是 `unknown variable` |
| 内层遮蔽 | 允许嵌套；内层 `it` 覆盖外层，外层用不回来（需要两者时，先 `into:` 存进 `locals`） |
| 类型 | 就是这个元素本身，没有包装 |

这条把 [expressions.md](./expressions.md) §6.2 的规则落到了实处："一个根变量只有
在它出现的位置真的会绑定它时才存在"。

### 3.4 序号

编号输出很常见，所以 `Each` 提供一个可选的 0 起下标：

```hola
Each {
    over: {{ locals.drafts }}
    index: "i"
    ConsoleOut { text: {{ str(locals.i + 1) + ". " + it.title }} }
}
```

`index` 的值是一个**变量名**（字符串），落进当前对象的 `locals`：

- 写入位置与 `into:` 相同，因此读取写 `{{ locals.i }}`（不是 `{{ it.i }}`）；
- 元素本身是 `it`（根变量，由容器提供），下标是你起的名字（落进 `locals`）——
  两者位置不同是有意的：`it` 只有一个，名字不能改；下标的名字需要你选；
- 从 0 开始，每次迭代加一；循环结束后这个键仍然在（和 `into:` 一样，不回收）。

### 3.5 没有 `while` / `break` / `continue`

| 构造 | 为什么没有 |
|---|---|
| `while` | 没有可变绑定，循环条件无法向终止推进。要"跑到某个条件为止"，用 `Each` + `when` |
| `break` | 需要"跳出"这个控制流概念，而语言里没有控制流节点 |
| `continue` | 同上；用子对象里每条命令的 `when` 表达"这一项跳过后续步骤" |

要提前结束，两条正路：把条件写进 `Each.when`（整体跳过），或把子对象里不该跑的
命令加上 `when`。

## 4. 函数

函数分成三种，按**作用域**切分：自己的（`Function` / `Action`）和调用者的（`Routine`）。

### 4.1 `Function`：纯函数

```hola
Function {
    name: "full_name"
    locals: { first: "" last: "" }
    result: {{ locals.first + " " + locals.last }}
}

Program {
    locals: { a: "Ada" b: "Lovelace" }
    ConsoleOut { text: {{ full_name(locals.a, locals.b) }} }
}
```

| 属性 | 必填 | 说明 |
|---|---|---|
| `name` | ✅ | 调用名，必须是 `ident`（字母/数字/下划线，见 §4.4） |
| `locals` | | **参数就是它**：键是参数名，值是默认值；省略等于无参函数 |
| `result` | ✅ | 一个表达式，函数的返回值 |

规则：

| 方面 | 规定 |
|---|---|
| 参数 | 调用处的第 N 个实参写进函数 `locals` 的第 N 个键（按声明顺序）；少传的用声明值 |
| 作用域 | 函数只看得到自己的 `locals`（[design.md](./design.md) §2.1 的 `into:` 不写调用者） |
| 纯 | `result` 里不能调用命令、不能写任何东西；只有表达式与内置纯函数 |
| 参数个数 | 编译器知道每个 `Function` 的元数 → 个数不对是**编译期错误**（内置函数是运行期错误） |
| 递归 | 允许；深度由执行预算兜住 |
| 失败 | `result` 求值出错 → 该表达式出错，与直接写那段表达式的行为一致 |

`Function` 不需要新指令：`UnitFn::Offset` 已经带 `args` / `captures`
（`crates/hola_bytecode/src/unit.rs`），`Program` 自己就是一个无参函数。

#### 两种调用写法

同一个函数有两个入口，落到同一件事：**实参 → 函数 `locals` 的键**。

| | 表达式里 | 命令位置 |
|---|---|---|
| 写法 | `{{ full_name(locals.a, locals.b) }}` | `InvokeFunction { name: "full_name" args: { first: {{ locals.a }} last: {{ locals.b }} } into: "who" }` |
| 参数 | **位置**：第 N 个实参 → 第 N 个键（按 `locals` 的声明顺序） | **命名**：按 key 传，可以只给一部分 |
| 缺参数 | 编译期错误（位置对不齐） | 用声明里的默认值 |
| 结果 | 直接参与表达式 | `into:` 落地，之后读 `{{ locals.who }}` |
| 有副作用吗 | 没有 | 没有（它是命令外壳，payload 仍是纯的） |

`InvokeFunction` 的属性：

| 属性 | 必填 | 说明 |
|---|---|---|
| `name` | ✅ | `Function.name`；编译期解析，拼错报 `no function named …` 并给建议 |
| `args` | | 命名参数；省略的键取声明里的值 |
| `into` | ✅ | 命令位置必填——不落地就没有意义（与 `Query.into` 同一条规则） |
| `when` | | 任意命令都能带；假 → 跳过、`into:` 绑 `null` |

**它存在的理由只有一个：给纯值起名字。** 表达式的结果没有写入口（`into:` 只挂在命令上），
所以"算一次、后面复用"必须先 `InvokeFunction`。这里的形状是 `Call` + 一条 `Await`
（对非 Future 的值是空操作，[vm-async.md](./vm-async.md) §3），没有新指令。

**用法约定**：一次性的计算直接写在表达式里，不要为了拿值而多写一条命令。

```hola
ConsoleOut { text: {{ "hi " + full_name(locals.a, locals.b) }} }     // ✅ 直接算
```

```hola
InvokeFunction { name: "full_name" args: { first: {{ locals.a }} last: {{ locals.b }} } into: "who" }
ConsoleOut { text: {{ "hi " + locals.who }} }
ConsoleOut { text: {{ "bye " + locals.who }} }                      // ✅ 复用同一个值
```

这也是语言里唯一"值也需要名字"的地方：循环体要有名字（`Action`），分支体要有名字
（`Action`），要复用的值要有名字（`Function`）。

### 4.2 `Action`：效果，`InvokeAction` 调用

`Action` 已经定义好了（[builtin-objects.md](./builtin-objects.md) §3.5）：自己的
`locals` + 命令步骤 + `args` 绑定。它就是效果世界的函数。

> 未实现的部分与本文无关：`Action` 需要一个"在执行内部调用一段命令树"的能力，
> 而当前 VM 只有"调用函数"。

### 4.3 三者的关系

| | `Function` | `Action` | `Routine`（§4.6） |
|---|---|---|---|
| 作用域 | 自己的（= 形参） | 自己的（= `args`） | **调用者的（透明）** |
| 返回 | 一个值 | 最后一条命令的值（通常没人用） | 无 |
| 有副作用吗 | **没有** | 有 | 有 |
| 在哪调用 | 表达式里 `{{ full_name(locals.a, locals.b) }}`，或命令位置 `InvokeFunction { … }` | 命令位置：`InvokeAction { … }` | 命令位置：`InvokeRoutine { … }` |
| 参数 | `locals` 的键（位置 / 命名两种写法） | `locals` 的键（由 `args` 覆盖） | **无**（直接读写调用者的 `locals`） |
| 名字形态 | `ident`（`full_name`） | 字符串（`make-todo-done`） | 字符串（`save_draft`） |

三句话：

- **`Function` = 有返回值、无副作用的 `Action`；`Action` = 有副作用、无返回值的
  `Function`。** 不要把两者合并：让命令进表达式就会引入"表达式里有副作用"，
  [design.md](./design.md) §5 明确禁止。
- **`Routine` = 透明的 `Action`**：`Action` 拿自己的一份 `locals`，`Routine` 用声明它的
  那个对象的 `locals`。
- 想"共享写"就只能 `Routine`；想"隔离开、靠参数进出"就用 `Action`；想在表达式里算就用
  `Function`。三者的边界是作用域，不是功能。

失败怎么处理（`on_error` / `OnError` / `error`）不在这三个里：它是**对象级的属性**，
见 [failure.md](./failure.md)。

### 4.4 命名

`Function.name` 必须是一个**能出现在表达式里**的名字：一个 `ident`
（`ident = letter { letter | digit }`，`letter` 含下划线，[grammar.ebnf](./grammar.ebnf)），
或**点分名**（每段都是 `ident`，因为调用点本来就允许 `{{ a.b(x) }}`）。所以：

- ✅ `full_name`、`formatMoney`、`shop.total`；
- ❌ `full-name`（横线不是标识符的一部分，`{{ full-name(...) }}` 会被读成减法）；
- 点号用来**分组**，与目录无关（[modules.md](./modules.md) §4）。

这条与其它对象的 `name` 不同（`Page.name: "home"`、`Action.name: "make-todo-done"`
是**字符串**，不参与表达式解析）。两者形态不同是有意的：一个要参与语法，一个只被引用。

### 4.5 没有匿名函数、没有闭包

| 不提供 | 理由 |
|---|---|
| 匿名函数 / lambda | 会引入"值可以是代码"，而值必须可序列化（[data-model.md](./data-model.md) §8） |
| 闭包捕获 | 捕获 = 隐式读别人的 `locals`，与"读不到调用者的 locals"冲突；要传就显式进 `locals` |
| 重载 | 按名字 hash 调用（[expressions.md](./expressions.md) §5.6），没有签名参与 |

复用不靠闭包，靠**起名字**：`Function`（值）、`Action`（效果）、`Shape`（数据形状）。

### 4.6 `Routine` / `InvokeRoutine`：共享作用域的命名命令块

```hola
Program {
    locals: { title: "" }

    Routine {
        name: "save_draft"

        Update { to: "memory.form" value: { title: {{ locals.title }} } into: "form" }
        ConsoleOut { text: "saved" }
    }

    InvokeRoutine { name: "save_draft" }
    InvokeRoutine { name: "save_draft" when: {{ locals.title != "" }} }
}
```

| 方面 | 规定 |
|---|---|
| 声明位置 | **在对象内部**：是拥有 `locals` 的那个对象的子对象（`Program` / `Action` / `Page` / `Modal` / `Component`） |
| 不能声明在 | 顶层；`otherwise` / `alt` 列表里；`Transaction` 的步骤里（那里没有 `locals`）；`Branch` / `Each` 内部（它们没有自己的 `locals`） |
| 名字 | `name`，字符串（与 `Action.name` 同形），在**声明它的那个对象内部**唯一 |
| 可见范围 | 声明处之后、该对象内部的任何命令位置（包括 `Branch` / `Each` 的主体里的 `InvokeRoutine`） |
| 看不到 | 别的 `Program` / `Action` 里的 `Routine`；反过来，`Program` 里的 `Routine` 在它包含的 `Action` 里也不可见 |
| 参数 | 无 |
| 返回值 | 无；`into:` 直接写调用者的 `locals` |
| 自己的 `locals` | 没有；声明 `locals` 是编译期错误 |
| 递归 | 不允许：调用链成环（含间接）是编译期错误 |
| 声明会执行吗 | 不会。声明不产生指令，**位置不影响执行顺序**（约定写在开头只是便于阅读） |
| `it` / `index` | 展开点能看见：在 `Each` 的主体里展开的 routine，其体内的 `it` 就是那个元素 |

为什么必须放对象内部，而不是像 `Action` / `Function` 那样顶层声明：

- **透明性决定了合法范围**：一个只读写调用者 `locals` 的块，离开那个对象就没有意义；
- **顺手解决了命名空间**：`name` 只需在对象内唯一，两个 `Program` 可以各自有
  `save_draft`，不需要全局前缀；
- **消掉了跨文件可见性问题**：`Routine` 不存在"声明在哪个文件"这回事，它是对象的内部
  结构（对比：`Memory` / `Store` / `Shape` 需要链接时合并，因为它们是全应用级的）；
- **代价必须明说**：`Routine` **不能**跨对象共享。要"多处复用同一段逻辑"，用 `Action`
  （把值通过 `args` 传进去）；要"共享写"，就只能在同一个对象里用 `Routine`。

这条与"声明 vs 命令"的顺序无关紧要：`Routine` 是**声明**，和 `locals:` 一个层级；
编译器先收集，再编译命令，所以写在中间也不改变语义。

## 5. 聚合不是循环

`Each` / `Foreach` 都**不产生标量结果**。求和、计数、分组这类事不用循环写：

| 要的 | 用什么 |
|---|---|
| 计数 / 求和 / 最值 | 内置聚合函数，或 [`Query.group_by`](./query-objects.md)（📝 已定义） |
| 一次表达式能算完的 | `{{ … }}` 直接算 |
| 真需要逐项累加 | `Function` + 内置的高阶函数（将来，见 §8） |

**为什么不允许 `sum = 0; for … sum += x`**：那需要可变绑定。语言里"能变的东西"只有
`locals` 的 `into:` 重绑定和容器里的值，没有第三条路。

真要在 HOLA 里显式累加，唯一合法路径是**把累加器变成数据**：

```hola
Memory {
    Shape { name: "total"  Property { name: "amount" data_type: "int" default: 0 } }
}

Program {
    Load { from: "memory.total" into: "total" }

    Each {
        over: {{ locals.orders }}

        Update {
            to: "memory.total"
            value: { amount: {{ locals.total.amount + it.amount }} }
            into: "total"
        }
    }
}
```

`Update` 要再 `into: "total"` 一次，否则 `locals.total` 还是累加前的值（`locals`
不会自己跟着 `Memory` 变，见 [data-model.md](./data-model.md) §6.3）。

这不是"变量"，是一个有 `Shape`、能校验、能被检查的数据槽 —— 循环看得见、状态查得到。
**能用声明式聚合就别用它**：它是最后手段，不是常用写法。

## 6. 不进入语言的清单

| 构造 | 与哪条冲突 |
|---|---|
| `while` / `loop` | 无可变绑定 → 无法推进终止条件 |
| `break` / `continue` | 需要控制流跳转节点，语言只有文档顺序 |
| `return` | 返回值由命令的 `into:` / `Function.result` 表达 |
| `try` / `catch` | 失败默认中止；就地处理用 `on_error`，故意失败用 `Assert`，都不是块（[failure.md](./failure.md)） |
| 赋值 `x = …` | [design.md](./design.md) §2 |
| `Cmd { … Cmd { … } }` 嵌套 | 命令不接受子对象；顺序用兄弟或容器（容器的子对象才是命令） |
| 匿名函数 / 闭包 | §4.5 |
| 宏 / 元编程 | 对象树已经能被生成、diff、校验（README 的三条卖点之一），不需要第二层 |

这份清单是**约定**，不是"暂时没做"。加一项要同时改本节、`spec-status.md` 和
[design.md](./design.md) §2 —— 三处不一致就说明这条线被打破了。

## 7. 落地：编译器 / VM 映射

| 构造 | 指令 | 现状 |
|---|---|---|
| 表达式 `?:` / `??` / `&&` / `||` | `JumpIf` / `JumpIfNull` / `JumpIfNot` | ✅ 编译器已发（`compiler.rs:815-831`） |
| 命令上的 `when` | `JumpIfNot` 包住整条命令 | ❌ 待接 |
| `Branch` | 同上 + `Jump` 跳过 `otherwise` | ❌ 待接 |
| `Each.over` | `IterNext`（跳到 `jump` 即迭代结束）+ 一个计数器槽（`index`） | ❌ 指令已有（`inst.rs:659`），**没有生产者** |
| `Each.alt` | 循环前判空 → 跳转 | ❌ 待接 |
| `Foreach` | 渲染层展开，不进字节码 | ❌ 待接（无渲染器） |
| `Function` | `UnitFn::Offset { args, captures: None }` + 体尾 `Return { addr }` | ❌ 指令契约已有 |
| `InvokeFunction` | `Call` + 一条 `Await` + `IndexSet` 写 `into:`（与普通命令同形） | ❌ 待接 |
| `InvokeRoutine` | **无**：编译期把命令体展开到调用点（与 `Branch` / `Each` 的主体一样是内联） | ❌ 待接 |
| `Match` | 值位置：`JumpIf` 链 + 结果槽 | ❌ 待接 |

字段处理顺序：**`when` 先于一切**（包括 `into:` 的写入）；`Branch` / `Each` 的
`when` 是外层，内部的子对象再逐条判各自的 `when`。

## 8. 未定

- **`Each` 的 `as`**：给元素换个名字（`as: "row"`）只能靠 `it` → `locals` 中转一次。
  值不值得加，取决于嵌套两层的实际频率；
- ~~`Foreach` 的序号~~：已定 —— 渲染位置叫 `it_index`（从 0 开始）；事件位置拿不到它，要跨请求就把 `{{ it_index }}` 写进节点的 `meta`（[page.md](./page.md) §2.2、§4.2）；
- **`Match` 进命令位置**：现在只能取值。若真需要"按值选一段命令"，是复用 `Match`
  还是 `Branch` 加 `is:` 比较，未定；
- **高阶函数**：`map` / `filter` / `reduce` 需要"把函数当值"，与 §4.5 冲突；
  候选是只允许**具名**函数作参数（`reduce(full_name, …)`），语义上不是闭包；
- **`Function` 的失败报告**：`result` 出错时要不要带函数名与参数位置
  （现在只按表达式边界报）；
- **`Each` 的并发**：本版严格串行。`Fetch` 的"一个命令一次等待"（[vm-async.md](./vm-async.md)）
  已经是并发的唯一入口，`Each` 不打开第二条；
- **`Routine` 能不能嵌套声明**：现在只允许对象内部的**一层**（不能在一个 `Routine` 里
  再声明 `Routine`）。放开会让"这个 `InvokeRoutine` 解析到哪个声明"需要作用域链，
  收益不明，暂不做；
- **`Routine` 与 `include` 的区别要不要写**：`Routine` 是"在原地展开"而不是"调用一次"，
  所以命令体里的 `into:` 落在调用者身上、`it` 也是调用者的。如果将来有人把两者混用，
  这条要在文档里反复强调。

## 9. 相关文档

- [design.md](./design.md)：声明而非语句、`into:`、文档顺序
- [expressions.md](./expressions.md)：表达式、真值、作用域、函数调用
- [query-objects.md](./query-objects.md)：`Match` / `Foreach` / `Query`
- [data-objects.md](./data-objects.md)：数据命令、`Transaction`（body 是已求值的步骤清单）
- [data-model.md](./data-model.md)：`Shape` / `Memory` / `Store`
- [builtin-objects.md](./builtin-objects.md)：`Action` / `InvokeAction` / 内置函数
- [spec-status.md](./spec-status.md)：哪些已经定义
