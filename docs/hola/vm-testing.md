# Hola VM 测试材料

> 对照 rune 的测试分层（`crates/rune/src/tests/*.rs` 95 文件 / 482 个 `#[test]`、
> `crates/rune/tests/*.rn` 48 文件 / 182 个 `#[test]`、`hegel_tests`、`benches`、
> `tests/ui` trybuild、Miri、doc tests），本文记录 **HOLA 现在有什么、怎么加、
> 还缺什么**。

## 1. 分层

| 层 | rune | HOLA 现状 | 跑法 |
|---|---|---|---|
| 契约/数据单测 | `runtime/tests.rs` | `hola_bytecode` 77 个（`Inst`/`Unit`/`Stack`/`Value`/`Shared`/`AnyObj`/`Dismantle`/`ConstValue`/`protocol_impl`） | `cargo test` |
| 指令级（独立于编译器） | `src/tests/*.rs` 的 `rune!` 片段 | **`crates/hola_vm/tests/`**：`common/` + `vm_instructions.rs`(30) + `vm_p1..p5.rs`(58) + `vm_values.rs`(12) | `cargo test -p hola_vm` |
| 编译器单测 | `src/tests/compiler_*.rs` | `hola_compiler/tests/compile.rs` 10 个 | `cargo test` |
| 端到端（编译→VM→宿主） | `rune test` + `.rn` 语料 | `highorder_core` 的 `run` 测试 12 个（`MemoryConsole`） | `cargo test` |
| 语言语料（golden） | `crates/rune/tests/*.rn` | **待建**（语言还在设计，见 §5） | — |
| 编译失败 | `tests/ui` + trybuild | 待做（AST 无 span，见 §8） | — |
| Miri | CI job | ✅ `scripts/miri.sh` + CI job，213 个用例零 UB（§5） | `scripts/miri.sh` |
| 属性测试 | `hegel_tests/`（8 文件） | ✅ `vm_properties.rs`（8 个属性，确定性 PRNG，§6） | `cargo test` |
| 基准 | `benches/`（criterion） | ✅ `crates/hola_vm/benches/vm.rs`（7 个用例，§7） | `cargo bench -p hola_vm --bench vm` |

## 2. `crates/hola_vm/tests/common` —— 统一装配器

以前 `vm_p1..p5` 每个文件都带一份 `Asm`（汇编器）+ 断言，改一个指令要改 5 处。
现在只有一份：

```rust
mod common;
use common::*;

#[test]
fn adds_two_numbers() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(3);
    asm.store_int(2, 0);
    asm.store_int(3, 1);
    asm.arith(InstArithmeticOp::Add, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::integer(5));
}
```

提供的东西：

| 类别 | API |
|---|---|
| 装配 | `Asm::{new, from_unit, ip, emit, replace, finish}`，`unit` 字段公开（入口/位置/常量表直接可达） |
| 标签/跳转 | `label()`、`place()`、`jump()`、`jump_if()`、`jump_if_not()`、`jump_if_null()`（自动回填） |
| 槽位/值 | `allocate`、`store*`（int/float/bool/null/string）、`string()`、`keys()` |
| 运算 | `arith`、`bitwise`、`shift`、`assign_arith/bitwise/shift`、`op`、`neg`、`not` |
| 容器/索引 | `vec`、`tuple`、`object`、`object_get/set`、`index_get/set`、`tuple_get/set`、`range` |
| 字符串 | `string_concat`、`format` |
| 调用 | `call`、`call_offset`、`call_fn`、`load_fn`、`call_associated`、`ret`、`ret_unit` |
| 声明 | `function`、`closure_function`、`entry`/`entry_named`、`global` |
| 运行 | `run`、`run_named`、`run_in`、`run_budgeted`、`run_as_future`、`block_on` |
| 断言 | `error_of`、`kind_of`、`assert_location`、`assert_trace`、`assert_message`、`assert_ip` |
| 复用 | `common::*` 重新导出 `Address/Kind/InstValue/…`、`Value/Object/Vec/Tuple/Opt/Iter/…`、`Vm/VmExecution/VmOutcome/…`、`Hash/Protocol` |

约定：`Asm` 返回 `Unit`，测试用 `run(unit, args)` 跑 `main`；需要自定义
context/预算/异步时用 `run_in`/`run_budgeted`/`run_as_future`。

## 3. 指令覆盖矩阵（`vm_instructions.rs`）

| 指令组 | 用例 |
|---|---|
| `Store`（全部 `InstValue` 变体） | `store_every_inline_value` |
| `Constant`（复合常量 + 索引取用） | `constants_carry_composite_values` |
| `Tuple1..4`、`Tuple`、`TupleIndexGetAt/Set` | `tuple_shapes`、`tuple_elements_can_be_assigned` |
| `Object`、`ObjectIndexGetAt/Set`、缺失字段 | `object_fields_are_read_written_and_default_to_null` |
| `IndexGet/Set`（字符串/列表/元组、负索引、越界→null、字符串写入报错） | `indexing_strings_lists_and_tuples`、`assigning_into_a_string_is_reported` |
| `Range` 六种形状 | `every_range_shape` |
| `GlobalGet/Set`（初始化值、未设→null、越界槽报错） | `global_slots_initialize_write_and_report_bad_slots` |
| `StringConcat`、`Format`（含精度、缺参数报错） | `strings_concatenate_and_format`、`a_format_without_a_value_is_an_error` |
| `AssignArithmetic/Bitwise/Shift` | `compound_assignment_operators_write_back` |
| 算术错误矩阵（溢出/下溢/除零/`MIN/-1`/float 除零） | `arithmetic_errors_are_structured`、`dividing_a_float_by_zero_is_an_error` |
| 位运算/移位边界（`~bool` 报错、64/-1 越界、63 合法） | `bitwise_and_shift_edge_cases` |
| `Op{Eq,Is,IsNot,As,And}` | `comparisons_casts_and_type_tests` |
| `Arithmetic{Pow}`、`Op{In}` | `power_and_membership_operators` |
| 属性：幂与 checked/`powf` 对照 | `vm_properties.rs::powers_match_the_rust_operations` |
| 属性：嵌套边界（64 可比 / 65 报错） | `vm_properties.rs::nesting_is_bounded_exactly_at_the_documented_depth` |
| 值相等（容器内容、对象键序、IEEE 754） | `vm_values.rs::containers_compare_by_content` / `objects_compare_by_key_and_value_whatever_the_order` / `floats_follow_ieee_754` |
| 值遍历深度上限（`MaxValueDepth`） | `vm_values.rs::a_deeply_nested_value_reports_the_depth_bound` / `the_machine_reports_the_depth_bound_when_comparing` |
| 格式化深度上限（读到 `…`） | `vm_values.rs::formatting_a_deeply_nested_value_stops_at_the_bound` |
| 跨 unit 的函数值（`ForeignFunction`） | `vm_p4.rs::a_function_from_another_unit_is_reported` |
| `in` 走机器相等（宿主可覆盖 `PARTIAL_EQ`） | `vm_values.rs::membership_uses_the_machine_equality` |
| `JumpIfNull`、`Not`、`Neg`、真值 | `null_checks_negation_and_truthiness` |
| `CallOffset`（已知偏移、回填） | `calling_a_known_offset_skips_the_lookup` |
| 未实现指令的报错文案 | `unimplemented_instructions_name_the_feature` |
| 深递归帧隔离（300 层） | `deep_recursion_keeps_frames_separate` |
| `Vm::clear` 复用 | `clear_makes_the_machine_reusable` |
| 诊断（普通调用） | `diagnostics_see_plain_calls` |
| 预算为 0 | `a_zero_budget_halts_before_running_anything` |
| 未分配帧的写入必须报错 | `storing_into_an_empty_frame_does_not_grow_it` |
| 参数共享语义 | `list_values_are_shared_with_the_caller` |
| 空列表构造 | `a_list_can_be_built_from_an_empty_range_of_slots` |

`vm_p1..p5` 覆盖控制流、调用帧、错误/回溯、协议、闭包、async，见各文件头注释。

### 3.1 没有生产者的指令

矩阵里有一批指令**只有测试在覆盖，编译器永远不会发出**，别把它们当成"语言层
欠的债"：

| 指令 | 为什么不会有生产者 |
|---|---|
| `AssignArithmetic`、`AssignBitwise`、`AssignShift` | 语言没有赋值语句（`design.md` §2） |
| `Move`、`Swap`、`Drop`、`ObjectIndexSet`、`TupleIndexSet` | 同上；编译器用 `Copy` + `Output::keep`，`into:` 走 `IndexSet` |
| `Format` | 模板对象仍未实现；`{{ }}` 字符串插值走 `StringConcat`/`str()` |
| `Tuple1..4`、`Tuple`、`TupleIndexGetAt`、`Range` | 语言里没有元组/区间字面量（`types.md` §8） |
| `Bitwise`、`Shift` | 语言里没有位运算符 |

`Constant`、`StringConcat`、`GlobalGet`/`GlobalSet` 已有生产者：前者来自对象字面量与
数据默认值，后者来自字符串拼接与 `Memory`/`Session`/`Store` 槽位，不再是“无生产者”。

它们存在是因为契约照着 rune 的 ISA 建、且 VM 需要自洽地实现每条指令；一旦删掉，
被 host/单元测试直接驱动的能力就会消失。**判断标准是"有没有生产者"，不是"文档里
提没提"。**

## 4. 加一个测试的步骤

1. `Asm::new()` → `function("main", 0, Call::Immediate)` → 用 `asm.*` 拼指令；
   前向跳转用 `label()`/`place()`。
2. `asm.entry_named("main", main)`（或别的入口名）→ `asm.finish()`。
3. `run(unit, args)` / `run_in(context, …)` / `run_as_future(…)`；
   错误用 `kind_of` + `matches!`，位置用 `assert_location`，回溯用 `assert_trace`。

## 5. Miri

`scripts/miri.sh` 跑三块最容易出 UB 的代码，`MIRIFLAGS=-Zmiri-strict-provenance`：

| 目标 | 用例数 | 说明 |
|---|---|---|
| `hola_core` | 10 | 纯 Hash/Protocol，无 unsafe |
| `hola_bytecode` | 110 | `Shared`/`AnyObj`/`AssertSync`/`Dismantle`/`depth`（跳过大用例、读文档用例与 Miri 浮点差异用例） |
| `hola_compiler` | 13 | lowering 与语义检查 |
| `hola_system` | 9 | Console handler（`MemoryConsole`） |
| `hola_wasm` | 16 | alloc/parse/free ABI（跳过 2 个读语料文件的测试） |
| `hola_vm` lib | 25 | `Waker::from_raw`、`Pin::get_unchecked_mut`、`VmResume` |
| `hola_vm` `vm_p1..p5` | 23 + 6 + 12 + 8 + 10 | 帧/栈/闭包/async 机器 |
| `hola_vm` `vm_values` | 11 | 相等/格式化/成员判定的值与深度边界 |
| `hola_vm` `vm_instructions` | 29 | 全部 67 条指令（跳过 1 个大用例） |
| `hola_vm` `vm_properties` | 8 | 属性测试也过一遍 Miri（约 3 分钟） |
| **合计** | **290** | 全绿，零 UB |

跳过两个“故意很大”的用例（5 万层 `dismantle`、300 层递归）：它们是栈深度测试，
不是 UB 测试，Miri 下要跑几小时。CI 的 `miri` job 直接调用该脚本。整轮约 3 分钟
（`vm_properties` 占 2 分钟，因为 600 例算术属性逐条解释执行）。

## 6. 属性测试（`vm_properties.rs`）

不引 deps：一个确定性 xorshift64* 生成用例，失败时打印 seed 可复现。属性：

| 属性 | 对照 |
|---|---|
| `integer_arithmetic_matches_checked_i64` | `checked_{add,sub,mul,div,rem}` + 溢出/下溢/除零语义（600 例） |
| `list_indexing_matches_rust_slicing` | 负索引/越界→null（300 例） |
| `truthiness_matches_the_specification` | `expressions.md` §5.1 表 |
| `equality_is_reflexive_and_symmetric` | `Value::equal` |
| `string_concatenation_is_the_sum_of_its_parts` | 长度/内容（200 例） |
| `object_fields_round_trip` | 写入→读回（100 例） |
| `powers_match_the_rust_operations` | `checked_pow`（非负整数指数）/ `powf`（负指数、浮点）（300 例） |
| `nesting_is_bounded_exactly_at_the_documented_depth` | 0..=64 层容器可比，65 层报 `MaxValueDepth` |

## 7. 基准（`benches/vm.rs`）

`cargo bench -p hola_vm --bench vm`（criterion）。当前基线（本机，debug 之外）：

| 用例 | 时间（中位数） |
|---|---|
| `arith/sum-10k` | 1.389 ms |
| `object/read-write-10k` | 2.466 ms |
| `index/list-10k` | 2.050 ms |
| `call/frame-10k` | 2.557 ms |
| `iter/list-100` | 25.6 µs |
| `string/concat-10k` | 4.732 ms |
| `vm/new+run-empty` | 515 ns |

时间随机器浮动，只用于同机前后对比；改 VM 热路径时用 `cargo bench ... --save-baseline`
`/ --baseline` 看回归。

## 8. 待建（与语言设计同步）

- **语言/语义语料**：已建在 `crates/highorder_core/tests/semantics/`（每个文件
  开头写期望输出），在语言长出更多构造时逐条增加；`types.md` 与它互为文档与
  测试。
- **编译失败**：`CompileError` 已带 span，可以接 trybuild 或
  `expect_compile_error` 断言错误文案与行列；当前是手写断言。
- **语法语料**：`crates/hola_parser/tests/syntax/{accept,reject}` 已覆盖文法，
  新增语法必须同时加文件（`grammar.ebnf` 有同样的约定）。
- **跨语言对比**：rune 的 `benches/comparison.rs` 对 rhai；HOLA 需要先有可比的
  语言面（函数/循环）再谈对比。
