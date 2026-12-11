# Hola 控制台对象：输入输出（v0）

> 状态：**v0 已实现**（编译器 + VM + system host）。
>
> 目标：先跑通 **读取 `.hola` 文件 → 编译 → 执行 → 输出**。
> v0 只覆盖控制台输入输出，不涉及文件、网络、错误对象和 UI。
> 语法见 [language-spec.md](./language-spec.md)，表达式见
> [expressions.md](./expressions.md)。

## 1. 范围

- v0 只做两件事：**往控制台写**、**从控制台读**。
- 输出不区分 stdout / stderr。
- 不做文件、环境变量、进程、能力模型。
- 不引入错误对象；宿主错误直接中止进程。
- 语言本身不新增语句，流程用对象子节点的顺序表达。

## 2. 对象

runtime 只需提供三个对象：

| 对象 | 角色 | 作用 |
|---|---|---|
| `Program` | 入口 | 按顺序执行子命令 |
| `ConsoleOut` | 命令 | 输出文本 |
| `ConsoleInput` | 命令 | 读取一行，绑定到 `locals` |

作用域只有一个：`locals`。命令通过 `into` 把结果写进去。
多条命令就是**兄弟**（按文档顺序执行），或属性值里的**命令列表** `[A, B]`；
语言里没有"命令块"这种构造。

编译器**不硬编码** `ConsoleOut` / `ConsoleInput`：每个命令对象都 lowering 为
`Call { hash, addr, args }`，由 runtime 决定实现哪些对象。

## 3. Program

```hola
Program {
    ConsoleOut { text: "Hello, Hola" }
}
```

- 子对象按文档顺序执行。
- `name` 始终可省略；省略时编译期给出警告（无法按名字选择）。多个
  `Program` 时，缺名或重名是编译期错误。
- `locals` 可选，用作初始局部值：

```hola
Program {
    locals: { greeting: "Hello" }
    ConsoleOut { text: {{ locals.greeting }} }
}
```

- `Program` 正常结束时退出码为 `0`。
- 一个文件可以只有 `Program`（命令行程序），也可以只有 `Page`（界面程序）。
- 默认执行方式看**是不是应用**：只有 `Program` 才到控制台；声明了 `Page`、
  `Service`、`Modal` 或 `Serve` 就起服务，即使同时有 `Program` 也以服务为准。
- `--program <name>` 显式指定控制台入口：即使同时有 `Page`/`Service`，也跑这个
  `Program` 而不起服务。
- `--serve` 可以强制起服务，包括只有 `Program` 的输入；它与 `--program` 不能同时用。

### 3.1 多个 Program 与入口选择

一个 `.hola` 文件可以有多个顶层对象：`Program`、`Page`、`Component`、`Action` 等。
只有**顶层 `Program`** 是控制台执行的候选入口；嵌套在其他对象里的 `Program` 不参与选择。

| 情况 | 规则 |
|---|---|
| 只有 1 个 `Program`，有 `name` | 直接运行；也可用 `--program <name>` 指定 |
| 只有 1 个 `Program`，无 `name` | 直接运行；编译期警告“无法按名字选择” |
| 有多个 `Program` | 每个都必须有唯一 `name`，用 `--program <name>` 选择 |
| 多个 `Program` 中有缺名 | 编译期错误 |
| 多个 `Program` 中有重名 | 编译期错误 |
| 有 `Page` / `Service` / `Modal` / `Serve` | 默认起服务；`Program` 不作为控制台入口 |
| 有应用，但指定了 `--program <name>` | 在控制台执行该 `Program`，不起服务 |
| 没有 `Program` 且不是应用 | 编译期报错 |

```bash
# 唯一 Program：直接运行
highorder examples/hello.hola

# 多个 Program：必须指定名字
highorder examples/multi.hola --program hello
highorder examples/multi.hola --program bye

# 应用里也有 Program：--program 显式选择控制台入口
highorder shop.hola --program healthcheck

# 省略 --program：报错并列出可用名字
highorder examples/multi.hola
# error: multiple programs in examples/multi.hola
#   available: hello, bye
#   use: highorder <file> --program <name>
```

规则：

- `--program` 只匹配顶层 `Program.name`，大小写敏感。
- 指定不存在的名字 → 报错并列出可用名字。
- `Program.name` 只在 `Program` 之间要求唯一，不与 `Page`、`Action` 等冲突。
- 唯一 `Program` 没有 `name` 时，显式传 `--program` 视为错误，提示去掉该参数。
- `--serve` 沿用现有的 `Page` 路由匹配，不增加入口选择参数；它强制服务模式。
- 入口选择发生在执行前；选不中时不执行任何命令。

编译期诊断：

| 代码 | 级别 | 条件 |
|---|---|---|
| `program.unnamed` | warning | 唯一 `Program` 没有 `name` |
| `program.missing_name` | error | 多个 `Program` 中有缺名 |
| `program.duplicate_name` | error | 多个 `Program` 重名 |

警告不阻止运行；错误阻止编译。警告文案要说明“单入口仍可直接运行，但无法用
`--program` 选择”，避免让 `hello.hola` 这类单入口程序看起来不可用。

`examples/multi.hola`：

```hola
Program {
    name: "hello"
    ConsoleOut { text: "hello" }
}

Program {
    name: "bye"
    ConsoleOut { text: "bye" }
}
```

## 4. ConsoleOut

输出一段文本。

```hola
ConsoleOut { text: "Hello, Hola" }
```

| 属性 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `text` | any | 是 | 要输出的内容；非字符串按 `str()` 规则转换 |
| `end` | string | 否 | 末尾追加的文本，默认 `"\n"`（即默认换行） |
| `mode` | string | 否 | **预留**：`"text"`（默认）/ `"binary"`；v0 只实现 text |

- 默认每次输出一行；不想要换行时写 `end: ""`。
- v0 只处理文本，输出编码固定为 UTF-8。
- `mode` 先作为预留属性写进注册表，等字节 I/O 需要时再启用；启用前
  写 `mode: "binary"` 会报“暂不支持”。

```hola
// 不换行
ConsoleOut { text: "name? ", end: "" }

// 显式换行（等价于默认行为）
ConsoleOut { text: "done", end: "\n" }
```

## 5. ConsoleInput

读取一行输入。

```hola
ConsoleInput { into: "line" }
```

| 属性 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `into` | string | 是 | 把结果绑定到 `locals.<name>`；必须是单段标识符 |
| `prompt` | any | 否 | 读取前先输出的提示文本；不追加换行 |

- 读取一行，结果不包含行尾换行。
- 空行绑定为 `""`。
- 到达 EOF 绑定为 `null`。
- `prompt` 只在读取前输出一次，相当于 `ConsoleOut { text: prompt, end: "" }`；
  不需要提示时省略即可。

## 6. 执行语义

1. **顺序**：`Program` 的子对象按文档顺序执行。
2. **求值时机**：命令执行时才求值属性中的 `{{ ... }}`。
3. **绑定**：`into: "line"` 写入 `locals.line`，后续表达式立即可见。
4. **作用域**：只有 `locals`；未知根变量是编译期错误。
5. **输出**：`ConsoleOut` 默认一行，`end` 可改；`ConsoleInput.prompt` 不换行；
   不自动打印 `locals` 或其他值。
6. **失败**：v0 不做错误对象；读取失败等宿主错误直接中止进程并返回非零退出码。

## 7. 示例

### 7.1 hello

`examples/hello.hola`：

```hola
Program {
    ConsoleOut { text: "Hello, Hola" }
}
```

```bash
highorder examples/hello.hola
# Hello, Hola
```

### 7.2 echo

`examples/echo.hola`：

```hola
Program {
    ConsoleInput { prompt: "type something: ", into: "line" }
    ConsoleOut { text: {{ locals.line }} }
}
```

```bash
echo "hi" | highorder examples/echo.hola
# type something:
# hi
```

### 7.3 greet

```hola
Program {
    ConsoleInput { prompt: "name? ", into: "name" }
    ConsoleOut { text: {{ "Hello, " + locals.name }} }
}
```

这三个例子覆盖：

- 入口 `Program`；
- 输出 `ConsoleOut`（含换行控制）；
- 输入 `ConsoleInput`（含 `prompt`）；
- 绑定 `into` → `locals`；
- 表达式 `{{ locals.line }}`、字符串拼接 `+`。

## 8. 实现（v0）

v0 的链路是 **编译器 → VM → system host**，执行不经过 AST 遍历：

```text
highorder file.hola
  ├─ 1. 读取文件
  ├─ 2. hola_parser 解析为 AstRoot
  ├─ 3. hola_compiler 编译每个 Program 为 hola_bytecode::Module
  │      ├─ locals 对象 → 字节码
  │      ├─ {{ ... }} → 字节码（Add / ObjectGet / IndexGet / ...）
  │      └─ 每个命令对象 → Call { hash = type_hash([name]) }
  ├─ 4. 按名字选择 Program（见 3.1）
  ├─ 5. hola_vm::Vm 执行 Module
  │      └─ Call → hola_system::ConsoleHost 注册的 FunctionHandler
  │             ├─ ConsoleOut
  │             └─ ConsoleInput
  └─ 6. 返回退出码
```

实现位置：

| 组件 | 位置 |
|---|---|
| 数据契约（`Inst`/`Unit`/`Value`/`Stack`/`VmError`/handler） | `crates/hola_bytecode/src/`，清单见 `vm-architecture.md` §1.1 |
| AST → 字节码、入口表 | `crates/hola_compiler/src/compiler.rs` |
| 执行循环、`Vm::execute` | `crates/hola_vm/src/vm.rs`、`crates/hola_vm/src/vm/ops.rs` |
| 系统对象实现 | `crates/hola_system/src/host.rs` |
| 控制台抽象 | `crates/hola_system/src/console.rs` |
| 装配（编译产物 + `RuntimeContext`，一次） | `crates/highorder_core/src/app.rs` |
| `highorder` | `crates/highorder_core/src/run.rs`、`crates/highorder/src/main.rs` |
| 测试 | `crates/hola_vm/tests/`（按阶段 + 指令级）、各 crate 的 `#[cfg(test)]` |

依赖方向：

```text
hola_parser ──▶ hola_compiler ──▶ hola_bytecode ◀── hola_vm
                                        ▲
                                  hola_system

highorder_core ──▶ hola_compiler + hola_vm + hola_system
```

`hola_compiler` 和 `hola_system` 都**不依赖 `hola_vm`**：它们只共享
`hola_bytecode` 的字节码与 `Host` 契约。

行为约定：

- `Program.name` 缺失：单入口 warning，多入口 error。
- `ConsoleInput.into` 必须是单个标识符（`[A-Za-z_][A-Za-z0-9_]*`）。
- `ConsoleOut.mode` 只接受 `"text"`；`"binary"` 报暂不支持。
- v0 作用域只有 `locals`；`args` 尚未接入。
- 退出码：成功 `0`，运行期错误 `1`，解析/编译/入口/用法错误 `2`。

> 说明：`hola_parser::compiler` 是旧的 JSON 序列化路径，v0 不经过它；
> `hola_compiler` 直接消费 `AstRoot` 并生成 `hola_bytecode::Module`。

### 8.1 虚拟机实现参考：Rune

Rune（`workspace/actforce/rune`）的分层可以直接借鉴，但建议**参考架构，
不要把 Rune 作为依赖**：Hola 是声明式对象树，语义和 Rune 的通用脚本语言不同。

| Rune 位置 | 作用 | 对 Hola 的参考 |
|---|---|---|
| `crates/rune/src/compile/` | AST → HIR → assembly → `UnitBuilder` → `Unit` | 编译产物与 VM 解耦；入口在编译期确定 |
| `crates/rune/src/runtime/unit.rs` | `Unit`：指令、函数表、常量、静态字符串、调试信息 | Hola 的 `Unit` / `Module` 也应带入口表 |
| `crates/rune/src/runtime/inst.rs` | 固定大小 `Inst`、`Address`、`Output` | 指令用栈地址/常量地址；结果可保留或丢弃 |
| `crates/rune/src/runtime/vm.rs` | `Vm { ip, stack, call_frames, globals, context, unit }`、`run()`、`execute(name, args)` | 入口按名字解析；执行循环与宿主上下文分离 |
| `crates/rune/src/runtime/runtime_context.rs` | hash → 原生函数处理器 | `hola_bytecode::handler::RuntimeContext` + `hola_system::ConsoleHost`，不写死在 VM |
| `crates/rune/src/runtime/vm_execution.rs` | `VmExecution` / `VmOutcome`、预算 | 可暂停、单步、限流，便于嵌入和测试 |
| `crates/rune/src/cli/out.rs`、`modules/capture_io.rs` | `Io` 抽象、`CaptureIo` | 控制台读写走 trait；测试可注入内存输入/输出 |
| `crates/rune/src/modules/io.rs` | `std::io` 由宿主安装，可禁用 | 系统对象由 runtime 提供，可按宿主裁剪 |
| `crates/rune/src/workspace/manifest.rs` | 入口发现（`main.rn`、`bin/*.rn`） | 多入口选择可用“发现 + 过滤 + 唯一化” |
| `crates/rune/src/cli/mod.rs` | `Hash::type_hash(["main"])` 选定入口 | 入口用稳定 key（名字或 hash），不用下标 |

建议的映射：

- Hola `Program.name` → 编译期入口表的一项；`--program` 只是选择 key。
- `ConsoleOut` / `ConsoleInput` → 注册进 `RuntimeContext` 的 `FunctionHandler`，由 `Call` 调用。
- `locals` → 模块的固定栈槽；`into` → `ObjectSet` 写回 `locals`。
- `{{ ... }}` → 编译成表达式指令，而不是运行时解析字符串。
- 每个命令对象 → 一次 `Call`（对象类型 hash + 已求值属性对象）。

v0 已按这个方向落地：`hola_compiler` 对应 Rune 的编译层，`hola_bytecode::Module`
对应 `Unit`，`Call` 对应原生函数调用，`hola_system::ConsoleHost`
对应 `RuntimeContext` 里的原生处理器。

不照搬：结构体/枚举、宏系统、HIR/meta 编译期、`no_std`；语言层不引入
`async` / `await` / `yield` 关键字。

**VM 层改为完整移植 Rune runtime**（含 `CallFrame`、帧相对栈、`VmHalt` 状态机、
`Protocol` 派发、`Future` / `Stream` / `Generator` / `VmExecution`）。
详细契约与阶段见：

- [`vm-architecture.md`](./vm-architecture.md)：运行时模型、分层、类型、指令集、语义契约、与 rune 的偏离清单（§6）
- [`vm-migration.md`](./vm-migration.md)：P0–P8 任务与验收，以及风险决策（R1–R14）
- [`vm-async.md`](./vm-async.md)：异步接入——§3 已定稿：无 `async` 语法，**并发由系统命令提供一个 `Future`**

分阶段建议（与 `vm-migration.md` 对应）：

| 阶段 | 做什么 |
|---|---|
| v0 ✅ | 编译器 + VM；`Program` / 表达式 lowering 为字节码，命令 lowering 为 `Call` |
| v1（P0–P2） | 契约骨架、调用帧与函数表、`Panic`/`Try` 与结构化错误 |
| v2（P3–P4） | 协议与对象系统、宿主 handler 注册、闭包 |
| v3（P5–P6） | async 家族与 `VmExecution`、预算、诊断栈、语料与基准 |

> 当前状态：P0–P5、P6-a/b/c、P7 已完成；P8（`Send` 化、去 TLS、`HostCtx`、
> 取消、单执行 driver）进行中，见 `vm-migration.md`。

> Rune 是 MIT / Apache-2.0；如果复制代码，需要保留许可证。

## 9. 后续（不在 v0）

- `args` 命令行参数；
- `ConsoleOut.mode` 真正启用（v0 仅预留属性）；
- `--list` 列出入口；
- stdout / stderr 区分；
- 文件读写；
- 错误对象与 `on_error`；
- 能力/权限模型。

## 10. 相关文档

- [language-spec.md](./language-spec.md)：对象、属性、值
- [expressions.md](./expressions.md)：`{{ }}` 表达式与作用域
- [builtin-objects.md](./builtin-objects.md)：现有平台对象
