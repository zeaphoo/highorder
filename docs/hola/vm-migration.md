# Hola VM 迁移计划（rune 架构对齐）

> 依据 [vm-architecture.md](./vm-architecture.md)。每个阶段都有**可验收**的
> 目标；阶段内任务按提交粒度拆分，每个任务都能单独 `cargo test` 通过。

## 进度

| 任务 | 状态 |
|---|---|
| P0.1 `hola_core`（Hash/Protocol/Span/Type/Hasher） | ✅ |
| P0.2 `inst.rs`（`Inst`/`Kind` 55 条 + `Display` + `Inst: Copy`） | ✅ |
| P0.3 `unit.rs` + `unit/storage.rs`（含 `ConstValue` 常量池） | ✅ |
| P0.4 `stack.rs`（帧相对、`store` 经 worklist、越界报错） | ✅ |
| P0.5 `value/` + `shared` + `any_obj` + `dismantle`（共享 + 守卫 + 迭代析构） | ✅ |
| P0.6 `error.rs` / `handler.rs`（含状态化 handler） | ✅ |
| P0.7 legacy 移出并**删除**（不再需要 shim） | ✅ |
| P1 `vm.rs` + 调用帧 + 函数表 + 指令集 + 编译器切换 | ✅ |
| P2 `Panic` 值 + 帧回卷 + 错误调用链 + 对象树位置 | ✅ |
| P3 协议派发 + 内置协议 + 迭代 + 关联调用 + 短路 | ✅ |
| P4 闭包（捕获集进 `Function` 值）+ 宿主回调 + 跨机调用 | ✅ |
| P5 async 家族（future/stream/generator/select + `VmExecution`） | ✅ |
| P6-a VM 测试框架（`tests/common`）+ 指令级独立测试（26 个） | ✅ |
| P6-b Miri（197 个用例零 UB）+ `scripts/miri.sh` + CI | ✅ |
| P6-c 属性测试（8 个属性）+ criterion 基准（7 个用例，基线已建） | ✅ |
| P7 值语义：容器相等/对象键序/IEEE 754 + `try_equal`；`depth.rs` 的两个上限（值遍历 64、执行嵌套 32）；`in` 走机器相等 | ✅ |

实现期间确认的细节（与本文的差异都已回写 `vm-architecture.md` 或代码注释）：

- `Shared` 用 `Rc<RefCell>`（`!Send`），对外语义与 rune 的守卫一致；切到原子版是
  `shared.rs` 的局部改动。
- `Stack::at` 越界返回 `Value::empty()`，需要一个 `static`；用 `AssertSync` 包装
  （rune 同款），`Value` 变成 `Sync` 后删除。
- `AnyObj` 无宏：`AnyObj::new::<T>` 要求 `T: Dismantle`，自动安装析构钩子；
  `with_type_info` 供宿主给类型显式命名（如 `["ConsoleOut"]`）。
- `Kind::Constant` 按内容哈希去重（`ConstValue::const_hash`），无需编译器编造名字。

P1 完成情况（验收项全部满足）：

- 递归 `fib(10)`、嵌套调用、逐帧局部变量、后向跳转循环、容器/索引/字符串/格式化、
  全局槽、函数值（`LoadFn`+`CallFn`）、宿主 handler、错误带 ip、预算限制，
  见 `crates/hola_vm/tests/vm_p1.rs`（19 个用例）。
- 编译器改产新 `Unit`/`Inst`：`examples/*.hola` 输出与迁移前一致。
- legacy 契约与旧 VM 已删除：`hola_bytecode::legacy`、`hola_vm/src/{vm_core,opcode,
  value,host,stack,formatter}.rs`、`hola_vm/examples/*.rs`。
- P3.4（`FunctionHandler` 注册化）提前完成，因为 P1.6 必须端到端跑通。

P1 期间确认的新增偏离（已回写 `vm-architecture.md` §6）：

- `VmHalt` 先只有 `Exited`/`Limited`，P5 再加 `Yielded`/`Awaited`/`VmCall`。
- `Stack::store`（宿主、就地覆盖）与 `Stack::store_with`（VM、经 worklist）分开。
- `FunctionHandler::with_state`：无宏条件下让宿主状态（console）可被 handler 访问。
- 编译器为每个函数补 `Allocate` 前导（帧大小在编译完才知道，用 patch 回填）。

P2 完成情况：

- `Panic`/`PanicReason` 在契约层（`hola_bytecode::panic`），`Panic` 是值
  （`Value` → `AnyObj`），`Kind::Try` 对 panic 值重新抛出。
- `Vm::run` 出错时 `unwind`：逐帧 `pop_stack_top` + `dismantle`，记录调用点
  到 `VmError::trace()`，并把机器复位（`ip=0`、栈空、无帧）→ 同一个 `Vm`
  出错后可继续 `call`（`vm_p2.rs` 覆盖）。
- `VmError` 新增 `location`（对象树路径）+ 既有 `ip`/`span` + `trace`；
  Display 形如 `at Program.ConsoleOut.text (instruction 12): divide by zero`。
- `Unit::DebugInfo` 新增 ip → 对象树路径表，编译器在每条指令上记录
  `Program[.name].<Command>.<property>`（HOLA AST 没有源位置）。
- HOLA 的 `/` 现在对 float 除零也报错（`expressions.md` §5.4），与 rune 的
  IEEE 语义不同，记入偏离。
- `Throw`/`TryCatch` 旧操作码已随 legacy 删除；HOLA AST 没有 throw/try 节点，
  P2.4 的“对齐”落实为：`Kind::Panic`（静态原因）+ `Kind::Try`（重抛 panic 值）
  + 宿主返回 `VmError`，结构化 `on_error` 对象仍属后续语言设计。

P2 新增偏离（已回写 `vm-architecture.md` §6）：

- 诊断用对象树路径而非源跨度（AST 无位置）；`VmError` 因此多一个 `location`。
- `Kind::Try` 在 P2 只处理 panic 值；`Result`/`Option` + `Protocol::TRY` 在 P3。

P3 完成情况：

- `hola_bytecode::protocol_impl`：内置协议实现（`ADD`/`SUB`/…、`PARTIAL_EQ`、
  `LT/LE/GT/GE`、`LEN`、`INDEX_GET/INDEX_SET`、`INTO_ITER`、`NEXT`），
  覆盖 `String`/`Vec`/`Tuple`/`Object`/`Range`。
- `hola_vm::protocol_caller`：`ProtocolCaller` trait，`Vm` 的实现先查
  `RuntimeContext`（宿主可注册/覆盖任意类型的协议），再回落到内置实现；
  `NoVm` 给没有机器的场景（格式化/诊断）用。
- `vm/ops.rs` 只剩数字快速路径，其余运算（字符串、列表、宿主类型）全部走协议；
  `vm.rs` 里不再有按 `(Value, Value)` 分派的运算 match。
- `IndexGet`/`IndexSet` 改为协议派发（`null` 传播仍在 VM 前置判断）；
  `Neg`/`Try` 也接协议（`NEG`/`TRY`）。
- 迭代：`Value::iter` + `Iter`/`Opt` 值类型，`INTO_ITER`/`NEXT` 协议，
  `Kind::IterNext` 按 rune 语义读 `Opt` 决定是否跳出循环。
- 关联调用：`Kind::CallAssociated` 解析 `associated_function(type, hash)`，
  先查单元/上下文，再回落协议；`Kind::LoadInstanceFn` 产出 `Type`，
  `CallFn` 对 `Type` 值按关联函数派发。
- 编译器：`&&`/`||` 改为短路 lowering（前置标签 + 回填跳转），`false && (1/0)`
  与 `true || (1/0)` 不再求值右侧。

P3 验收：`crates/hola_vm/tests/vm_p3.rs` 12 个用例（宿主类型协议、覆盖内置、
内置协议索引/比较/加法、迭代循环与空集合、`IterNext` 缺失 `Opt` 的报告、
`LoadInstanceFn`+`CallFn` 派发、嵌套值析构），加上 `highorder_core` 的短路
端到端测试与 `hola_compiler` 的跳转存在性测试。

P3 新增偏离（已回写 `vm-architecture.md` §6）：

- 协议实现目前只有两条通道：宿主 `FunctionHandler` 注册 与 内置实现；
  字节码函数实现协议（rune 的 `impl` 块）留到有用户自定义类型时。
- `IterNext` 的 `Opt` 由 `NEXT` 协议产生；`Foreach` 这类“命令对象”的迭代
  仍由宿主解释（HOLA 的 `Foreach` 是命令，不是语言循环）。

P4 完成情况：

- `Function` 增加闭包变体：`FnOffset` + `environment: Vec<Value>`，
  捕获集作为**隐藏的最后一个参数**（一个元组）传给函数体，与 rune 一致
  （`args` 仍是外部参数个数，`UnitFn.args` 不含环境）。
- `Kind::Closure { hash, addr, count, out }`：校验 `UnitFn.captures`，从栈上
  取走 `count` 个捕获值，构造闭包值。
- `Kind::Environment { addr, count, out }`：把 `count` 个值收成一个元组。
- `Function::call_with_vm`：
  - 同一 `context`/`unit`/`globals` → 快路径（入帧 + 追加环境参数）；
  - 不同 → 建嵌套机器执行（对应 rune 的慢路径；`VmCall` halt 版本留给 P5 的
    异步 `splice_call`）。
- `Function::call(args)` 对外 API：宿主拿到函数值可直接回调（handler 与
  单元函数都支持），`is_closure()`/`arity()`/`call_convention()` 可查询。
- `Kind::Call`/`Vm::call`/`Vm::execute` 拒绝直接调用带捕获的函数
  （`VmErrorKind::MissingEnvironment`），必须经 `Closure` 取值。
- `Dismantle for Function` 把捕获集交给 worklist，闭包链不递归析构。

P4 验收：`crates/hola_vm/tests/vm_p4.rs` 8 个用例（捕获并使用、闭包形状与
宿主回调、缺环境报错、`Environment` 元组、跨机调用、宿主回调闭包、捕获值与
外部共享、按函数 hash 比较）。语言层暂时没有 lambda 语法，这部分是 VM 就绪、
编译器待命（与 async 的处理方式相同）。

P4 新增偏离（已回写 `vm-architecture.md` §6）：

- 闭包的“环境”用一个元组承载（rune 同样用 `OwnedTuple`），捕获访问用
  `TupleIndexGetAt`，而不是给函数体单独开捕获槽。

P6-a 完成情况（测试框架与指令级测试）：

- `crates/hola_vm/tests/common/mod.rs`：唯一一份 `Asm` 装配器（标签/回填、
  槽位、运算、容器、调用、声明、运行、断言），`vm_p1..p5` 全部改用它，删除了
  5 份重复的汇编器与助手。
- 新增 `vm_instructions.rs` 26 个指令级用例（`Store` 全变体、`Constant`、
  元组/对象/索引/范围、全局槽、`StringConcat`/`Format`、复合赋值、算术错误
  矩阵、位运算/移位边界、类型测试与转换、`JumpIfNull`/`Not`/`Neg`、
  `CallOffset`、未实现指令报错、300 层递归、`Vm::clear` 复用、诊断、零预算、
  未分配帧写入报错、参数共享、空列表）。
- `Vm::GlobalGet` 对“声明了但没赋值”的槽现在读一次就缓存 `null`，宿主检查
  globals 时不再看到 `empty`（与文档 §5.2 一致）。
- 测试策略与覆盖矩阵见 `docs/hola/vm-testing.md`。

P5 完成情况：

- `VmHalt::{Exited, Limited, Yielded(Value, Output), Awaited(Awaited)}`；`HaltedInfo`
  在契约层，`VmErrorKind::Halted` 让同步驱动报告“需要 poll”。
- `Future`：两种来源 —— 驱动一台机器（`Future::from_execution`）或宿主
  `async` 块（`Future::from_host`），`take_unstarted_vm` 支持 splice。
- `Awaited::{Future, Select}` + `VmExecution`/`VmResume`/`VmOutcome`：
  `resume()` 是 `Future`，`complete()` 单次同步驱动（等待即报错），
  `async_complete()` 供异步驱动；`ExecutionState::{Initial, Suspended, Exited}`。
- `Vm::op_await`：未启动的执行直接 `splice_call`（不建嵌套机器），否则
  `VmHalt::Awaited`；`op_select` 竞速多个 future；`Yield`/`YieldUnit` 产出
  `VmHalt::Yielded`，驱动记住恢复点（`Suspended(Output)`），下次 `with_value`
  写回该槽。
- `Call::{Async, Stream, Generator}`：调用时构造未启动机器并包装成
  `Future`/`Stream`/`Generator` 值，**不执行**被调函数。
- `Stream`/`Generator`：`next()` 逐次驱动；`Generator::resume(value)` 回传值；
  `GeneratorState::{Yielded, Complete}`；两者都实现 `Dismantle`（丢弃时由 `Vm`
  的析构迭代清栈）。
- 预算与诊断接到驱动上：`budget::with` 对 `Stream::next` 生效（`Limited`），
  `VmResume::with_diagnostics` 能看到 async 体内的宿主调用。

P5 验收：`crates/hola_vm/tests/vm_p5.rs` 11 个用例（async 调用 await 的 splice 路径、
未启动/已启动 future 的两种驱动、pending future 的 `Halted{Awaited}`、
`async_complete`、generator 逐次产出与 `resume(value)`、stream、select 竞速、
预算限制、诊断、async 入口）。

P5 新增偏离（已回写 `vm-architecture.md` §6）：

- 没有 `VmCall` halt：async 调用在 `call_offset_fn` 内直接建好未启动机器并包装成
  future；`splice_call` 在 await 时把未启动机器拼成本帧（rune 用 `VmCall` 让执行器
  建 future 并切换 context/unit，HOLA 暂无跨单元 async 调用场景）。
- `Select` 顺序轮询而不是 `FuturesUnordered`（不引 `futures-util`）。
- `Future` 用 `Box` 擦除而不是裸指针 + vtable（不使用 unsafe）。

## 0. 总览

| 阶段 | 主题 | 主要产出 | 阻塞后续 |
|---|---|---|---|
| P0 | 骨架与契约 | `hola_core`、`Inst/Kind/Unit/Stack/Value` + legacy 适配 | 全部 |
| P1 | 执行模型 | `Vm` + `CallFrame` + 帧相对栈 + 函数表 + 递归 | 全部 |
| P2 | 错误与 panic | `VmErrorKind` + `Panic` + `Try` + 回卷 | P3/P5 |
| P3 | 协议与对象 | `RuntimeContext`/`FunctionHandler`/`Protocol`，删除 `Host` trait | P4/P5 |
| P4 | 闭包与函数值 | `Closure`/`Environment`/`Function`/`CallFn` | P5 |
| P5 | async 家族 | `Future/Stream/Generator/Select`/`VmExecution`/`budget` | — |
| P6 | 打磨 | 诊断、debug info、语料/基准 | — |

## P0 骨架与契约

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| P0.1 | 新建 `hola_core`：`Hash`（XxHash64 + `type_hash([..])`）、`Protocol` 常量表、`Span`、`TypeHash` | `crates/hola_core/src/{lib,hash,protocol,span}.rs` | `Hash::type_hash(["ConsoleOut"])` 稳定，跨进程一致（写死断言） |
| P0.2 | `inst`：`Address`/`Output`/`Inst`/`InstValue`/`Kind`（55 条）+ 全部 `InstOp/*{Op}` 枚举 + `Display`（反汇编）；断言 `Inst: Copy`、`size_of::<Inst>() <= 48` | `crates/hola_bytecode/src/inst.rs` | 编译期 `static_assert(Inst: Copy)`；`Inst` 的 `Display` 与原 `formatter` 输出可对照 |
| P0.3 | `unit`：`Unit`/`Logic`/`UnitFn`/`Call`/`ArrayUnit` + `translate`/`instruction_at`；`Module` 别名 | `crates/hola_bytecode/src/unit.rs`、`unit/storage.rs` | 手写 3 条指令的 `Unit`，`instruction_at` 往返正确 |
| P0.4 | `stack`：`Stack{stack,top}` + `at/slice_at/store/swap_top/pop_stack_top/drain/resize` + `StackError/SliceError/StoreError` | `crates/hola_bytecode/src/stack.rs` | 越界全部报错；`store` 覆盖旧值时旧值进 worklist |
| P0.5 | `value`：`Value{Repr}`、`Inline`（含 `Null`）、`AnyObj`+vtable、`Shared`+`Ref/Mut` 守卫、`Object`、`Vec`、`Dismantle/Worklist` | `crates/hola_bytecode/src/{value,shared,object,vec,dismantle}.rs` | 守卫并发/别名测试；`Value` clone 不深拷贝（用 `Arc::strong_count` 断言） |
| P0.6 | `error`/`handler`：`VmError`/`VmErrorKind`（先 40 条）、`FunctionHandler`、`RuntimeContext` | `crates/hola_bytecode/src/{error,handler}.rs` | handler 能被 `RuntimeContext` 按 `Hash` 查到并调用 |
| P0.7 | legacy 适配：旧 `OpCode`/`Program`/`Host` 整体搬进 `hola_bytecode::legacy`，旧 VM 循环只改引用路径；删掉 `hola_vm/src/{opcode,value,host}.rs` | `hola_bytecode/src/legacy/`、`hola_vm/src/lib.rs` | `cargo test -p hola_vm` 27 个测试全绿，现有 `Program` 示例输出不变 |

**P0 完成判据**：新契约全部就位、旧行为零回归、`apps/` 无需改动。

## P1 执行模型

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| P1.1 | `Vm` 结构 + `run(diagnostics) -> VmHalt` + `budget` stub；`vm_core.rs` 拆成 `vm.rs` + `vm/ops.rs` | `hola_vm/src/{vm.rs,vm/ops.rs}` | 空 `Unit` → `Exited(None)`；`IpOutOfBounds` 正确 |
| P1.2 | `CallFrame` + `push/pop_call_frame` + `op_return_internal` + `splice_call` 占位 | `hola_vm/src/vm.rs` | 两层调用返回后 ip/stack 正确复位 |
| P1.3 | `Store/Copy/Move/Drop/Swap/Allocate/Return/ReturnUnit/Jump/JumpIf/JumpIfNot` | `hola_vm/src/vm/ops.rs` | 每指令单测 |
| P1.4 | `Arithmetic/Bitwise/Shift/Not/Neg/Op{As,Is,IsNot,And,Or}` + `checked_*` | `hola_vm/src/vm/ops.rs` | 溢出/除零错误；`i64::MIN / -1` 走 `Overflow` |
| P1.5 | 函数表：`LoadFn`/`Call`/`CallOffset`（`Unit.functions` + `RuntimeContext` 二级查找） | `hola_vm/src/{vm.rs,call.rs}` | 递归 `fib(10)` 结果正确；缺函数报 `MissingFunction{hash}` |
| P1.6 | `hola_compiler` 改造：slot 改帧相对、字面量改 `Store`、跳转改相对、`Program.x` 变函数入口 | `hola_compiler/src/compiler.rs` | `examples/` 与 `docs/hola/examples/` 全部输出不变 |

**P1 完成判据**：能跑递归函数、局部作用域/遮蔽、嵌套调用；fib 基准可跑
（性能不作为判据）。

## P2 错误与 panic

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| P2.1 | `VmErrorKind` 收敛（`Stack/Slice/BadInstruction/BadJump/Panic/MissingFunction/…`）+ `VmError::with_vm` 附 ip/span | `hola_vm/src/vm_error.rs` | 错误 `Display` 含对象树路径与指令位置 |
| P2.2 | `Panic` 值 + `Inst::Panic` + 帧回卷（`pop_call_frame` + `dismantle_to`） | `hola_vm/src/{panic.rs,vm.rs}` | 未捕获 panic 不脏栈；`local_stack` 概念彻底消失 |
| P2.3 | `Inst::Try` + `Protocol::TRY` + `ControlFlow` | `hola_vm/src/{vm.rs,control_flow.rs}` | `try/catch` 能命中，catch 后继续执行 |
| P2.4 | HOLA 的 `Throw/TryCatch` 语义对齐（`Throw` → `Panic`，`TryCatch` → `Try`） | `hola_compiler` | 编译器侧生成 `Panic`/`Try`，错误对象可取 |

## P3 协议与对象

| # | 任务 | 文件 | 验收 |
|---|---|---|---|
| P3.1 | `Protocol` 常量（`GET/SET/INDEX_GET/INDEX_SET/ADD…GE/NEXT/ITER/TRY/DISPLAY/FMT`）+ `ProtocolCaller` | `hola_vm/src/{protocol,protocol_caller}.rs` | 协议按 `Hash::associated_function` 解析 |
| P3.2 | `call_instance_fn`/`try_call_protocol_fn` 替换 VM 内所有 `match (Value, Value)` | `hola_vm/src/vm.rs` | VM 里搜不到按类型分派的二元运算 match |
| P3.3 | `Value::String/Vec/Object/Range` 的协议实现（含 `Display`/`Format`） | `hola_vm/src/runtime/` | `"a"[0]`、`[1,2][0]`、`obj["k"]`、字符串比较全部通过协议 |
| P3.4 | `Function`/`FunctionHandler` 注册化 + 删除 `Host`/`NoopHost`/`HostError`；`hola_system` 改写 | `hola_vm/src/function.rs`、`hola_system/src/*` | `ConsoleOut`/`ConsoleInput` 走 handler 注册；`hola_system` 不再依赖 `hola_vm` |
| P3.5 | `IterNext` + `Iterator`/`Option` + `Foreach` 真迭代 | `hola_vm/src/iterator.rs` | `Foreach` 逐元素执行，空集合正确跳过 |

## P4 闭包与函数值

| # | 任务 | 验收 |
|---|---|---|
| P4.1 | `Closure`/`Environment` + `Function::from_vm_closure`（捕获集进 `Value` 的 Any） | 闭包捕获外部变量并调用 |
| P4.2 | `CallFn` + `Function::{FnHandler,FnOffset,FnClosureOffset}` 三分支 | 函数作为值传递、作为参数回调 |
| P4.3 | `Function` 对外 API（`call`/`call_with_vm`）供宿主使用 | 宿主拿到 `Function` 值能回调 |

## P5 async 家族

见 [vm-async.md](./vm-async.md)。

| # | 任务 | 验收 |
|---|---|---|
| P5.1 | `VmHalt::{Yielded,Awaited,VmCall}` + `Awaited` + `op_await` | `Await` 一个 `Future` 能暂停并在下次 `resume` 继续 |
| P5.2 | `Future` + `from_execution` + `take_unstarted_vm` + `splice_call` | `await` 未启动的 async 调用不嵌套 VM |
| P5.3 | `VmExecution`/`VmResume`/`VmOutcome` + `Vm::complete`/`async_complete` | 同步模式遇 await 报 `Halted{Awaited}`；async 模式跑完 |
| P5.4 | `Stream`/`Generator` + `Yield`/`YieldUnit` + `GeneratorState` | 逐次 yield / 流式取值 |
| P5.5 | `Select` + `Inst::Select` + `SelectFuture` | 多 future 竞速，先完成者胜 |
| P5.6 | `budget` + `VmDiagnostics` | 死循环在预算内 `Limited`；弃用函数被记录 |
| P5.7 | `Call::{Async,Stream,Generator}` 在 `call_offset_fn` 生效 | 字节码 async 函数调用返回 `Future` |

## P6 打磨

- `DebugInfo`/span 表 + 诊断栈（错误链：哪次调用、哪条指令、哪个对象属性）。
- `Dismantle/Worklist` 完整实现（深值/未 await Future 链的迭代式析构）。
- 语料：`crates/hola_vm/tests/programs/*.md`（golden 输出），对照移植 rune
  `tests/*.rs` 的等价用例。
- 基准：`benches/{fib,loop,object}.rs`，记录 P1/P3/P5 前后数据。
- 一致性：`docs/hola/expressions.md` §5 语义表逐条对应一个测试。

## 风险与待决策

| # | 风险/决策 | 影响 | 建议 |
|---|---|---|---|
| R1 | `Value` 的 `Send/Sync`：rune 是 `!Send` + `VmSendExecution` | P5 的 `Future` 能否跨线程；wasm 侧是否需要 | 先照 rune 走 `!Send`，需要时再加 `VmSendExecution` 包装 |
| R2 | `Object` key 用 `String` 还是 `Hash` | 性能 vs JSON/UI 友好 | `String` + `StaticString` 去重；热点后加 intern |
| R3 | `Unit` 是否 `serde` | 浏览器端预编译字节码 | `Inst`/`Logic` 全部 `#[derive(Serialize)]` 代价低，先加 |
| R4 | 整数 `/` 的 HOLA 语义（int/int → float）与 rune（int/int → int）冲突 | 编译器是否插 `As` | **VM 保持 rune 语义**，编译器把 `/` 降成 `Div` + `As{float}` |
| R5 | `null` 传播由编译器 lowering（`JumpIfNull`×N）还是 VM 特判 | 指令数 vs 纯度 | 编译器 lowering，VM 保持 rune 纯语义 |
| R6 | 旧 `OpCode` legacy 层保留多久 | 维护成本 | P3 结束删（P0.7 起就只给旧测试用） |
| R7 | `budget` 在 wasm 下 thread-local 是否可用 | 无原子操作环境 | 单线程 wasm 用 `Cell` 即可；原生用 `Cell` |
| R8 | 字符串 `len`/切片按字节还是字符 | HOLA 规范未定 | 统一按 `char`（`Vec<char>` 语义），`ByteLen` 另设方法 |

## 里程碑检查点

- **M0**（P0 完成）：契约冻结，之后不再改 `Inst` 形状（除新增 `Kind`）。
- **M1**（P1 完成）：`hola` 语言能跑函数/递归，编译器与 VM 全部走新路径。
- **M2**（P3 完成）：VM 内无硬编码类型分派，宿主可注册任意对象。
- **M3**（P5 完成）：async/stream/generator/select 在 VM 层可用，语言层接入
  方案（`vm-async.md` §4）定稿。
