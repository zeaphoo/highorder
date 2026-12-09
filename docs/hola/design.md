# Hola 设计约定

> 本文记录语言与运行时之间的边界，不重复语法和对象清单。
> 语法见 [language-spec.md](./language-spec.md)，表达式见
> [expressions.md](./expressions.md)，控制台对象见
> [io-objects.md](./io-objects.md)。

## 1. 文档层与运行时

- **文档层**只定义结构和值，不定义具体业务语义。
- **运行时对象**（`Page`、`Modal`、`Action`、`ObjectMeta` 等）由 HighOrder
  解释；类型名通常从 PascalCase 编译为 kebab-case，例如 `ObjectMeta` →
  `object-meta`。
- 语言规范不枚举所有内置对象；对象由 runtime 提供，名称开放，平台可扩展。
- **可序列化优先**：对象树应保持 JSON 可序列化、可分析、可视觉化编辑。

## 2. 声明，不是语句

HOLA **没有语句层**：没有赋值（`x = 1`、`a.b = 1`）、没有 `if`/`while`/`for`、
没有 `try`、没有 `return`。语言只有两类东西：

- **声明**：对象与属性（`locals: { n: 0 }`、`name: "x"`）；
- **表达式**：`{{ ... }}`，纯计算。

状态因此不是"赋"出来的，而是：

| 要做的 | 用什么 |
|---|---|
| 声明一组局部值 | `locals: { ... }` |
| 读取局部值 | `{{ locals.x }}` |
| 让命令的结果成为局部值 | 命令的 `into: "x"`（编译器写入 `locals.x`），见 [io-objects.md](./io-objects.md) §5 |
| 修改平台持有的状态 | 对象（`Variable`、`UpdateObject`、`SetSession`…），由 runtime 解释 |
| 分支 | 表达式里的 `?:`；流程分支用对象 |
| 重复 | 集合对象（`Foreach`/`Query`），由 runtime/编译器展开 |

这条决定的代价与收益都记在这里：

- VM 里有 `AssignArithmetic`/`AssignBitwise`/`AssignShift`/`Move`/`Swap`/`Drop`/
  `ObjectIndexSet`/`TupleIndexSet` 这些指令，但 **HOLA 不会给它们生产者** —— 它们
  是 ISA 照着 rune 的契约留下的，只有 VM 自己的测试在覆盖。不要等语言层来接。
- 顺序不靠语句，靠**文档顺序**：子对象按书写顺序执行（§3）。
- "改一个变量" 只能通过 `into:` 重新绑定或通过对象命令；因此 `locals` 里的值
  一旦声明就是不可变的绑定，值本身可以共享（见 [types.md](./types.md) §5.3）。

## 3. 表达式

- `{{ ... }}` 是唯一规范表达式入口，纯计算，不包含语句。
- `Expr` 是保留的内置表达式对象，不是第二种表达式语法。
- `Format` 是保留的模板对象，不是表达式。
- 旧字符串槽位（`filter`、`formula`、`condition`）只用于兼容；
  新代码迁移到 `{{ ... }}`。

## 4. 流程与执行

- 逻辑/流程当前用对象表达，例如 `Action`、`DataProcess`、`events`、`hooks`。
- **所有执行都经过编译器 → VM**：编译器把 AST 编译为 `hola_bytecode::Module`，
  VM 执行字节码；runtime 只通过 `Host` 提供系统对象实现，不做 AST 遍历。
- **依赖方向**：compiler、runtime、vm 都只依赖 `hola_bytecode` 契约；
  compiler 不依赖 vm，runtime 也不依赖 vm。
- 通用程序入口用 `Program`，控制台输入输出用 `ConsoleOut` / `ConsoleInput`，
  详见 [io-objects.md](./io-objects.md)。
- 命令对象统一 lowering 为 `Call { hash = type_hash([name]) }`；编译器不硬编码具体的
  系统对象，runtime 决定实现哪些对象。
- 函数/脚本化表示仍在设计中，尚未纳入本版文档。
- 执行顺序默认按对象子节点的文档顺序，不引入隐式并发。
- **并发是系统对象的能力，不是语言特性**：语言层没有 `spawn`/`task`/`Race`
  语法；需要并行的操作写成一个命令（如 `Fetch { sources: [...] }`），
  它对外返回**一个**未就绪的值，VM 只等一次。并发度、限流、超时都在该命令的
  handler 里，与 VM 无关。
- **异步只影响“何时让出”，不影响“谁先谁后”**：语言没有 `async`/`await` 语法，
  但任何系统对象都可能返回尚未就绪的值；编译器在每个调用后让出，VM 在值就绪后
  从原处继续。详见 [vm-async.md](./vm-async.md) §3。

## 5. 系统对象边界

- **纯函数**（`str`、`len`、`fn.now` 等）无副作用，可在表达式中调用。
- **有副作用的能力**（控制台、文件、网络）必须是 runtime 提供的对象/命令，
  不能藏在表达式里。
- **能力分两层**：进程级依赖（连接池、配置）在注册时捕获；请求级上下文
  （取消、配额、跟踪、`locals`）从 `HostCtx` 参数拿。
- VM 通过 `HostCtx` 调用系统对象；runtime 实现 `HostCtx`，不直接执行 AST。
- 系统对象的具体清单和签名由 runtime 维护；语言文档只描述约定，
  不把每个实现细节写进规范。
