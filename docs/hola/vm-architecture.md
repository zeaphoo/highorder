# Hola VM 架构（rune runtime 移植版）

> 目标：`hola_vm` 是 rune runtime 的 **std 版移植**，命名、分层、栈语义、halt
> 状态机、错误模型逐条对齐 `workspace/actforce/rune`。差异只允许出现在本文件
> §6「有意偏离」列出的范围内。
>
> 配套文档：[vm-migration.md](./vm-migration.md)（分阶段任务）、
> [vm-async.md](./vm-async.md)（async/stream/generator/select 的接入方式）。

## 1. crate 分层与依赖方向

```
hola_core          Hash / Protocol / Span / TypeHash        （无依赖）
   ↑
hola_bytecode      数据契约：inst / unit / value / stack / error / handler
   ↑                    ↑                    ↑
hola_compiler      hola_system          hola_vm
   ↑                    ↑                    ↑
                apps/… / crates/highorder（组装）
```

**契约规则（必须遵守）**

| crate | 放什么 | 不许放什么 |
|---|---|---|
| `hola_core` | `Hash`（含 `type_hash([..])`）、`Protocol` 常量表、`Span`/`TypeHash` | 任何执行/分配逻辑 |
| `hola_bytecode` | `Inst`/`Kind`/`InstValue`/`Address`/`Output`、`Unit`+`Logic`、`Value`+`Repr`+`Inline`+`AnyObj`+`Object`+`Vec`+`Shared`、`Stack`、`VmError`、`FunctionHandler`/`RuntimeContext`、`Call` | 任何 `ip`/帧/执行循环 |
| `hola_vm` | `Vm`/`CallFrame`/`VmHalt`/`VmCall`/`VmExecution`/`VmResume`、`Future`/`Stream`/`Generator`/`Select`/`Awaited`、`Function`、`ProtocolCaller`、`vm/ops`、`budget`、`VmDiagnostics` | 数据契约的重复定义 |
| `hola_system` | 宿主对象的 `FunctionHandler`/协议实现，注册进 `RuntimeContext` | 对 `hola_vm` 的依赖 |

> 这样 `hola_system` 只依赖 `hola_bytecode`，延续现有
> `docs/hola/io-objects.md` 里“编译器与系统层不依赖 VM”的约束，
> 同时让 handler 拿到 `Stack`/`Output`/`VmError`（rune 里这些都在 runtime 同一
> crate，我们靠契约 crate 达到同样效果）。

## 1.1 文件布局

`opcode.rs` 不再存在：指令集统一在 `inst.rs`，与 rune `runtime/inst.rs` 同构。

```
crates/hola_core/src/           lib.rs  hash.rs  protocol.rs  span.rs

crates/hola_bytecode/src/       lib.rs
  inst.rs                       Inst/Kind/InstValue/Address/Output/Range*/Inst*Op + Display（反汇编）
  unit.rs                       Unit/Logic/UnitFn/Call/DebugInfo/translate/instruction_at
  unit/storage.rs               UnitEncoder + ArrayUnit(Vec<Inst>)
  value.rs                      Value{Repr}/Inline
  any_obj.rs                    AnyObj + AnyObjVtable（手写，无宏）
  shared.rs  ref.rs  borrow_ref.rs  borrow_mut.rs    Shared<T> + 借阅守卫
  object.rs  vec.rs             容器类型
  dismantle.rs                  Dismantle/Handover/Worklist
  stack.rs                      Stack{stack,top} + StackError/SliceError/StoreError
  error.rs                      VmError/VmErrorKind
  handler.rs                    FunctionHandler + RuntimeContext
  legacy/                       opcode.rs/module.rs/host.rs（旧契约，P3 结束删除）

crates/hola_vm/src/             lib.rs
  vm.rs  vm/ops.rs              执行循环 / 每个 Kind 的 op_* / 派发表（ArithmeticOps 等）
  vm_call.rs  vm_halt.rs  vm_execution.rs  awaited.rs
  call.rs  function.rs  protocol.rs  protocol_caller.rs
  control_flow.rs  panic.rs  iterator.rs
  future.rs  stream.rs  generator.rs  select.rs
  budget.rs  vm_diagnostics.rs  format.rs（HOLA format spec）
```

删除的文件：`hola_vm/src/{opcode,value,host}.rs`（现为 2 行 re-export）、
`hola_vm/src/vm_core.rs`（拆进 `vm.rs`/`vm/ops.rs`）、`hola_vm/src/stack.rs`（移入
契约 crate）、`hola_vm/src/formatter.rs`（反汇编进 `inst.rs`，format spec 进
`format.rs`）。

## 2. 数据契约（`hola_bytecode`）

### 2.1 `Address` / `Output` / `Inst`（均在 `inst.rs`）

```rust
pub struct Address { offset: usize }   // 帧相对；删除 Address::Const
impl Address { pub const ZERO: Self; pub const INVALID: Self; fn output(self) -> Output }

pub struct Output { offset: usize }    // usize::MAX == discard
impl Output { fn keep(addr: Address) -> Self; fn discard() -> Self; fn as_addr(self) -> Option<Address> }

pub struct Inst { kind: Kind }         // 必须 Copy
pub enum InstValue { Unit, Bool(bool), Char(char), Signed(i64), Unsigned(u64), Float(f64), Type(Type), Hash(Hash) }
```

**硬性要求**

- `Inst: Copy`：`ArrayUnit` 直接 `*inst` 取出（rune `unit/storage.rs:139`）。
  因此 `Kind` 的字段只能是 `usize`/`Address`/`Output`/`Hash`/`InstValue`/枚举，
  **不许出现 `String`/`Vec`**。
- 跳转一律**相对偏移**，经 `Unit::translate(jump)` 换算成 ip
  （为函数切段与模块链接留路）。
- 字面量走 `Store{InstValue}`；复杂常量（对象/嵌套数组）走 `Constant{hash}`。

### 2.2 `Value`

```rust
pub struct Value { repr: Repr }
pub enum Repr {
    Inline(Inline),
    Any(AnyObj),        // Rc/Arc 共享 + vtable，承载 String / Vec / Object / Function / Future / …
}
pub enum Inline {
    Empty, Unit, Null,  // Null 为 HOLA 新增，见 §6
    Bool(bool), Char(char), Signed(i64), Unsigned(u64), Float(f64), Type(Type), Hash(Hash),
}
```

- 不实现 rune 的 `Repr::Dynamic`/`AnySequence`（那是 struct/tuple-struct 用的，
  HOLA 没有）。
- `String`/`Vec`/`Object` 统一用 `Shared<T>` + `Ref`/`Mut`/`Shared` 守卫
  （照抄 `shared.rs`/`ref.rs`/`borrow_ref.rs`/`borrow_mut.rs`），越权访问报
  `AccessError`。**这是替换现有“整对象 clone → 改 → 写回”的前提**
  （见 `vm_core.rs:1030`/`:1330`）。
- `AnyObj` 手写 vtable（不用宏）：
  `type_hash` / `borrow_ref` / `borrow_mut` / `dismantle` / `drop` / `is_owned`。
- `Dismantle`/`Handover`/`Worklist` 先定义接口；P5（async）前必须真正实现，
  否则未 await 的 `Future`/`Generator` 链在 drop 时逐层递归爆栈。

### 2.3 `Unit`（原 `Module`）

```rust
pub struct Unit { logic: Logic, debug: Option<Box<DebugInfo>> }

pub struct Logic {
    storage: ArrayUnit,                          // Vec<Inst>
    functions: HashMap<Hash, UnitFn>,            // 函数表
    entries: HashMap<Hash, Hash>,                // HOLA：Program.name → 函数 hash
    static_strings: Vec<Arc<StaticString>>,      // 字符串字面量去重
    static_object_keys: Vec<Box<[String]>>,      // 对象字面量/模式匹配 key 集
    drop_sets: Vec<Arc<[Address]>>,              // 作用域退出回收
    constants: HashMap<Hash, Value>,             // 复杂常量
    globals: Vec<Option<Value>>,                 // 静态槽位
    globals_rev: HashMap<Hash, usize>,
}

pub enum UnitFn { Offset { offset: usize, call: Call, args: usize, captures: Option<usize> } }
pub enum Call { Immediate, Async, Stream, Generator }
```

- `Vm` 持 `Arc<Unit>`，**不再复制 constants**（现状 `vm_core.rs:69`）。
- `entries` 与 `spans`（`DebugInfo`）是 HOLA 唯一新增的表：多 `Program` 入口，
  以及错误能定位回对象树路径（`Program.xxx.yyy`）。
- `pub type Module = Unit;` 保留别名，编译期/示例不中断。

### 2.4 `Stack`

```rust
pub struct Stack { stack: Vec<Value>, top: usize }  // top = 当前帧基址
```

必须提供（与 rune `memory.rs` 同名同义）：`at`/`at_mut`/`slice_at`/
`slice_at_mut`/`store`/`swap_top`/`pop_stack_top`/`drain`/`resize`/`addr`。
错误：`StackError`/`SliceError`/`StoreError`。

**契约**：`store` 覆盖旧值时把旧值交给 `Worklist`（而不是就地 `=`），
越界一律报错（**不再自动 push `Null` 扩容**，见 `vm_core.rs:98`）。

### 2.5 错误与宿主

```rust
pub struct VmError { kind: Box<VmErrorKind> }   // 内部携带 ip/span
pub struct FunctionHandler { arity: usize, call: fn(&mut Stack, Address, usize, Output) -> Result<(), VmError> }
pub struct RuntimeContext { functions: HashMap<Hash, FunctionHandler>, constants: …, deprecations: … }
```

- `hola_bytecode::Host` / `NoopHost` / `HostError` **删除**；`hola_system`
  改为注册 handler（见 `vm-migration.md` P3）。
- 参数以「栈地址 + count + out」传递，不再 `&[Value]` 拷贝数组。

## 3. 执行器（`hola_vm`）

```rust
pub struct Vm {
    context: Arc<RuntimeContext>, unit: Arc<Unit>, ip: usize, last_ip_len: u8,
    stack: Stack, call_frames: Vec<CallFrame>, globals: Globals, worklist: Worklist,
}
pub struct CallFrame { ip: usize, top: usize, isolated: Isolated, out: Option<Output> }
```

方法面（对齐 rune，不增不减）：`new`/`with_stack`/`with_globals`/
`without_runtime`/`is_same*`/`execute(name, args)`/`call`/`complete`/
`async_complete`/`into_execution`/`run(&mut dyn VmDiagnostics) -> VmHalt`/
`push_call_frame`/`pop_call_frame`/`pop_call_frame_from_call`/`splice_call`/
`store`/`dismantle_to`/`dismantle_clear`/`with`/`with_mut`/
`lookup_function_by_hash`/`call_instance_fn`/`try_call_protocol_fn`。

```rust
pub(crate) enum VmHalt {
    Exited(Option<Address>), Limited, Yielded(Option<Address>, Output),
    Awaited(Awaited), VmCall(VmCall),
}
```

**执行循环契约**

1. 每指令先 `budget::take()`，耗尽返回 `VmHalt::Limited`。
2. `unit.instruction_at(ip)` 取 `(Inst, len)`，`last_ip_len = len`，`ip += len`。
3. 指令以 `&Inst` 执行（**不许 `clone()`**，现状 `vm_core.rs:1359`）。
4. 帧返回走 `op_return_internal`：结果写回 `CallFrame.out`，`ip` 恢复为
   `CallFrame.ip`，只有**没有帧**时才是 `Exited`。
5. 掉出指令区 → `VmErrorKind::IpOutOfBounds`（现状静默 `break`）。

## 4. 指令集（`Kind`）

保留 rune 的形状，删除 HOLA 语言层不存在的部分。共 55 条：

```
Allocate Store Constant Copy Move Drop Swap
Return ReturnUnit
Jump JumpIf JumpIfNot JumpIfNull*
Call CallOffset CallFn LoadFn CallAssociated LoadInstanceFn
Closure Environment
Vec Tuple1 Tuple2 Tuple3 Tuple4 Tuple
Object ObjectIndexGetAt ObjectIndexSet IndexGet IndexSet TupleIndexGetAt TupleIndexSet
RangeFrom RangeFull RangeInclusive RangeToInclusive RangeTo Range
GlobalGet GlobalSet
String StringConcat Format
Arithmetic Bitwise Shift AssignArithmetic AssignBitwise AssignShift
Op Not Neg
Try Panic MatchType MatchSequence MatchObject
IterNext
Await Select Yield YieldUnit
```

`*` = HOLA 新增（null 传播 / `??` / `?.`），见 §6。

### 4.1 旧 `OpCode` → 新 `Kind` 映射（95 → 55）

| 旧 | 新 | 备注 |
|---|---|---|
| `Add Sub Mul Div Mod` | `Arithmetic{op}` | `checked_*`，溢出 → `Overflow/Underflow` |
| `Eq Ne Lt Le Gt Ge` | `Op{op: Eq/Neq/Lt/Le/Gt/Ge}` | 走协议，支持字符串/列表/对象 |
| —（HOLA 新增） | `Op{op: In}` | `in`：列表/元组成员、对象 key、子串 |
| —（HOLA 新增） | `Arithmetic{op: Pow}` | `**`：整数幂；负指数/float 走 `powf` |
| `And Or` | `Op{And/Or}` | 只在**已求值**的 bool 上用；短路由编译器发 `JumpIfNot` |
| `Not` | `Not` | |
| `BitwiseAnd Or Xor` | `Bitwise{op}` | |
| `BitwiseNot` | `Bitwise{op: BitNot}` | HOLA 新增（`~` 整数），记入偏离表 |
| `ShiftLeft ShiftRight` | `Shift{Shl/Shr}` | |
| `ObjectCreate` | `Object{slot: 空 key 集}` | |
| `ObjectSet` / `ObjectGet` | `ObjectIndexSet{slot}` / `ObjectIndexGetAt{slot}` | 静态 key；动态 key 走 `IndexSet/IndexGet` |
| `FloatPow` `FloatSqrt` | 删除 | 变成宿主函数（`math.pow` 等） |
| `Clone` | 删除 | `Value` clone = `Arc` 增计数 |
| `Typeof` | 删除 | 宿主函数 `type_of`，与 rune `std::any::type_of` 一致 |
| `LoadConst` | `Store{InstValue}` / `Constant{hash}` | |
| `Move` `Copy` `Drop` `Swap` | 同名 | |
| `Jump` | `Jump{offset}` | 相对偏移 |
| `JumpIfTrue` / `JumpIfFalse` | `JumpIf` / `JumpIfNot` | |
| `LoadFn` | `LoadFn{hash}` | 需函数表 + `RuntimeContext` |
| `Call` | `Call{hash,addr,args,out}` | |
| `CallFn` | `CallFn{addr,args,out}` | 调函数值 |
| `CallHost` | `Call{hash,…}` | 宿主函数与字节码函数共用一条指令 |
| `CallOffset` | `CallOffset{offset,call,addr,args,out}` | |
| `CallAssociated` / `LoadInstanceFn` | 同名 | 协议方法派发 |
| `Return` | `Return{addr}` / `ReturnUnit` | |
| `MakeArray` | `Vec{addr,count}` | |
| `IndexGet` / `IndexSet` | 同名 | 协议 `INDEX_GET`/`INDEX_SET` |
| `Tuple` `Tuple1` `Tuple2` `Tuple3` | `Tuple` `Tuple1..4` | |
| `TupleIndexGetAt` / `TupleIndexSet` | 同名 | |
| `Range` | `Range*` 六条 | |
| `StrConcat` | `StringConcat` | |
| `StrLen StrIndexGet StrSlice StrFind StrReplace` | **删除** | 字符串实例方法（协议），rune 无这些指令 |
| `TypeCheck` / `MatchTest` | `MatchType` | |
| `DestructTuple` | 删除 | 编译期展开成 `Environment`+`TupleIndexGetAt` |
| `Match` | 删除 | 编译期展开成 `MatchType/MatchSequence/MatchObject` + `Jump` |
| `PushFrame PopFrame SetLocal GetLocal` | **删除** | 由 `CallFrame` + 帧相对 `Copy/Move` 取代 |
| `SetGlobal` / `GetGlobal` | `GlobalSet{slot}` / `GlobalGet{slot}` | 槽位而非 `HashMap<String,_>` |
| `FuncCall` / `FuncReturn` | `CallOffset` / `Return` | |
| `Throw` | `Panic{reason}` | panic 值 + handler 回卷 |
| `TryCatch` | `Try{addr,out}` | |
| `GuardException CatchException ClearException` | **删除** | 由 `Panic` 值 + `Try` 覆盖 |
| `Neg` | `Neg` | |
| `As` / `Is` / `IsNot` | `Op{As/Is/IsNot}` | |
| `Try` | `Try` | 协议 `TRY`（`ControlFlow`） |
| `Struct` | **删除** | HOLA 无结构体，实例用 `Object` |
| `IterNext` | `IterNext{addr,jump,out}` | 需 `Option` 值 + `Protocol::NEXT` |
| `Closure` / `Environment` | 同名 | 捕获集真的存进 `Value::Function` |
| `Format` | `Format{format,args,out}` | `format` = `static_strings` 槽位 |
| `Await` `Yield` `YieldUnit` `Select` | 同名 | 见 `vm-async.md` |
| `Allocate` | `Allocate{count}` | |
| `Pop` | 删除 | 用 `dismantle_to` / 批量 `Drop` |
| `Nop` | 删除 | |
| `Halt` | 删除 | 帧跑完即 `Exited` |

## 5. 语义契约（实现时必须逐条对上）

| 项 | 契约 |
|---|---|
| 栈寻址 | `Address` 相对当前帧 `top`；跨帧不可见；越界报错 |
| 值传递 | `Copy`/`Move` 只搬 `Value`（16 字节 + Arc 计数），不深拷贝 |
| 数值 | 整数 `checked_*`；`Div`/`Rem` 区分 `DivideByZero` 与 `Overflow`（`i64::MIN / -1`） |
| 布尔跳转 | `JumpIf` 只认 `Inline::Bool(true)`（rune 语义）；非 bool 走 `Protocol::TRUTHY` 兜底（HOLA 偏离） |
| 索引 | 快速路径（tuple/object/vec/string）+ `Protocol::INDEX_GET` 兜底，不支持才报 `UnsupportedIndexGet` |
| 错误 | 每帧回卷（`pop_call_frame` + `dismantle_to`）；`VmError` 带 ip/span；不静默吞 |
| panic | `Panic` 是**值**；`Try` 在最近的 handler 着陆；未捕获则由 `VmErrorKind::Panic` 冒泡 |
| globals | `Globals` = `Arc<Shared<[Value]>>`，可在 VM 运行期间由宿主读写（rune 同款） |
| 预算 | 每条指令 `budget::take()`；`Limited` 是正常 halt 而不是错误 |
| 诊断 | `VmDiagnostics::function_used(context, hash, at)`，仅在标记弃用时回调 |
| 隔离 | `Isolated` 决定内部调用还是宿主重入，宿主回调 VM 用 `Vm::with`/`with_mut` |
| 值相等 | 容器按内容递归比较；数值跨表示（`1 == 1.0`）由机器在协商标量前处理；浮点遵循 IEEE 754（`NaN != NaN`、`-0.0 == 0.0`） |
| 值遍历上限 | 比较/格式化下行最多 `depth::MAX_VALUE_DEPTH`（64）层容器：恰好 64 层可比，第 65 层报 `MaxValueDepth`；格式化不可失败，读作 `…` |
| 执行嵌套上限 | 宿主回调建嵌套机器最多 `depth::MAX_EXECUTION_DEPTH`（32）层，超出报 `MaxExecutionDepth` |

### 5.1 值语义与资源上限

`Value` 的递归只有三处：相等（`try_equal`）、格式化（`Display`）、`dismantle`
（后者用 worklist，不递归）。前两处都过 `depth::enter_value()`，因为值图是运行期
构造的，深度与源码无关：

```text
[[[[…]]]]           ← 三行 HOLA 就能造出一万层
```

栈溢出在 Rust 里是 abort，不是 `VmError`，所以上限必须先于递归检查。计数放在
**线程本地**而不是遍历器或机器里：比较可能穿到宿主实现的协议函数（新的 native
帧），宿主 native 函数回调脚本会另起一台机器（新的执行层），局部变量在那条边界上
会归零。

同一套计数还负责**嵌套执行**（`MAX_EXECUTION_DEPTH`）：这是 rune 的
`env.rs` 与 `VM` 之外最容易漏的一处 —— `Function::call` 与「跨单元慢路径」都会
新开一台机器，每层吃掉 native 栈帧。

## 6. 有意偏离 rune（唯一允许的差异清单）

| # | 项 | rune | hola | 理由 |
|---|---|---|---|---|
| 1 | 分配 | `rune-alloc`，fallible `try_*`，`no_std` | `std` + `Vec/Box/Arc`，保留 `Result<_, VmError>` 外形 | 宿主是 apps/wasm，不值得为 no_std 付代价 |
| 2 | 宏 | `#[rune::function]`、`#[derive(Any)]` | 手写 `FunctionHandler::new` + `AnyObjVtable` | 明确不要宏 |
| 3 | 结构体/枚举 | `Repr::Dynamic`、`AnySequence`、`Struct/EmptyStruct/TupleStruct`、`ConstConstruct` | 不做 | 语言层无 struct/enum |
| 4 | 指令存储 | `ArrayUnit` 或 byte-code | 仅 `ArrayUnit` | 可读性/调试优先 |
| 5 | import | `Item`/`ItemBuf` | `Hash::type_hash(["ConsoleOut"])` | 无模块系统 |
| 6 | `null` | 无（`Inline::Empty` 语义为“不可实例化”） | 新增 `Inline::Null` + `JumpIfNull` + `Protocol::TRUTHY` | HOLA 规范要求 null 与真值 |
| 7 | 整数取反 | 无 | `Bitwise{op: BitNot}` | HOLA `~` |
| 8 | 字符串方法 | 实例函数（`str.len()` 等） | 同（删除 `Str*` 指令） | 与 rune 一致 |
| 9 | 编译期 | HIR/meta/`compile`/`query` | `hola_compiler` 直出 `Unit` | 现有分层已对 |
| 10 | `Send/Sync` | `!Send` VM + `VmSendExecution` | 待定（见 `vm-migration.md` §风险 R3） | 取决于 wasm/多线程宿主 |
| 11 | 状态化宿主 | 宏生成的无状态 handler | `FunctionHandler::with_state`（`Rc` 闭包） | 无宏且需要注入 console 等状态 |
| 12 | 诊断位置 | 每条指令的 span（AST 携带位置） | 对象树路径 `Program.x.y` + 可选 span | HOLA AST 不携带位置 |
| 13 | `Try` 的覆盖范围 | `Result`/`Option` + `Protocol::TRY` | panic 值重抛 + `TRY` 协议回落（`Result`/`Option` 仍未落地） | 语言暂无 `Result`/`Option` |
| 14 | 协议实现的来源 | 原生函数 + 字节码 `impl` 块 | 原生函数 + `protocol_impl` 内置实现 | 语言暂无用户自定义类型 |
| 15 | 迭代的触发点 | 编译器从 `for` 循环 lowering | 编译器从对象（`Foreach` 等）lowering；`IterNext` 读 `Opt` | HOLA 的集合遍历是命令对象 |
| 16 | 协议查找顺序 | 上下文 → 单元 → 内置 | 上下文 → 单元 → 内置（同 rune） | — |
| 17 | 闭包的捕获传递 | `OwnedTuple` 作为隐藏的额外实参 | 同（`Vec<Value>` 收成元组，压在声明参数之后） | 与 rune 一致，只是不用 `try_*` |
| 18 | 闭包的跨机调用 | 返回 `VmCall` halt 交给执行器 splice | 直接建嵌套机器同步跑完 | 先正确后异步 |
| 19 | async 调用的落地方式 | `VmCall` halt → 执行器建 future / 切 context | `call_offset_fn` 直接建未启动机器并包成 `Future`；`await` 时 `splice_call` | 无跨单元 async 调用场景，去掉一次 halt 往返 |
| 20 | `select` 的实现 | `FuturesUnordered` | 顺序轮询 `Vec<Option<Future>>` | 不引 `futures-util` |
| 21 | `Future` 的表示 | 裸指针 + vtable | `Box<dyn Future>` / `Box<VmFuture>` | 不用 unsafe |
| 22 | `**` 的落地 | 编译成原生函数调用 | `InstArithmeticOp::Pow`（整数幂 / 负指数转 float） | 表达式规范要求 `**`，不值得为它引一个宿主函数 |
| 23 | `in` 的落地 | 无（用迭代器/`contains`） | `InstOp::In`（列表/元组/对象 key/子串，`null` → false） | 表达式规范要求 `in` |
| 24 | 深度上限的位置 | `env.rs`：上限与「当前环境」一起放在线程本地，比较/格式化/嵌套执行都从那里取 | `depth.rs`：只放两个线程本地计数器，不放 context/unit（我们没有 ambient context，见第 5 条以外的设计） | 我们自己不注册环境，只需要计数；省掉 5 处 `unsafe` |
| 25 | 超限时的格式化 | 报错向上冒泡 | `Display` 读到 `…`，`try_equal` 报错 | 格式化不能返回 `VmError`；但比较可以，所以只有比较报错 |

## 7. 明确不做

async 语法、宏系统、结构体/枚举、模式匹配的字节码级支持（编译期展开）、
`no_std`、HIR/meta、语言服务器、REPL、字节码二进制编码（先只做
`ArrayUnit`，序列化另议）。
