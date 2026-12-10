# 规范状态：哪些东西已经定义

这份清单回答一个问题：**文档里提到的东西，是"定好了"还是"只是出现过"？**

它存在的原因是有一段时间文档里混着三种东西：已经实现并测试的（`Program`、
`ConsoleOut`、`Fetch`）、写得像规范但没实现的（`UpdateObject`、`Page`、`Foreach`），
以及只有一行表格名字的（`Variable`、`Thing`）。读者无法区分。本清单把三者分开，
并按"要动手实现之前，定义是否已经够用"排序。

图例：**✅ 定义 + 实现** ｜ **📝 定义完成，未实现** ｜ **❓ 定义不足**（有名字/有参数，
缺语义或前提）

## 1. 语言与运行时

| 主题 | 出处 | 状态 |
|---|---|---|
| 词法与文档结构（对象、属性、列表、注释） | [grammar.ebnf](./grammar.ebnf)、[language-spec.md](./language-spec.md) | ✅ 语料可执行（`hola_parser/tests/syntax/`） |
| 表达式（运算、优先级、`??`/`?:`/`?.`、切片、调用、`is`/`as`） | [expressions.md](./expressions.md) | ✅ 语料 + 语义用例 |
| 值类型（7 种、相等、真值、显示、转换、`null` 传播） | [types.md](./types.md) | ✅ 语义用例（`highorder_core/tests/semantics/`） |
| `bigint` / `decimal` | [types.md](./types.md) §9.1–9.4 | 📝 **定义完成，未实现**：名字、隐式转换规则、小数面量、任意精度、除法精度（34 位、half-even）都定了 |
| 声明而非语句、`into:` 绑定 | [design.md](./design.md) §2、§2.1 | ✅ 语义用例 |
| 作用域与上下文变量 | [expressions.md](./expressions.md) §6 | ✅ 只定义 `locals`；其余明确"本版不提供" |
| 纯函数（`len`/`str`/…/`coalesce`） | [builtin-objects.md](./builtin-objects.md) §7 | ✅（11 个）+ 📝 需要能力的那批 |
| 值层：字符串 / 集合 / 数字显示 / 日期 / 正则 | [values.md](./values.md) | 📝 函数语义、边界、正则引擎约束已定义；未实现（`date`/`datetime` 见 [types.md](./types.md) §9.5） |
| 命令 = `Call`、一次 `Await` | [design.md](./design.md) §4、[vm-async.md](./vm-async.md) | ✅ |

## 2. 内置对象

| 主题 | 出处 | 状态 |
|---|---|---|
| `Program` / `ConsoleOut` / `ConsoleInput` | [io-objects.md](./io-objects.md) | ✅ |
| `Fetch`（含 TLS、`as: "json"`） | [net-objects.md](./net-objects.md) | ✅ |
| 事件 / 钩子 | [builtin-objects.md](./builtin-objects.md) §6 | 📝 形状已定义，未实现（无渲染器） |
| `Action` / `InvokeAction` | §3.5、§5.2 | 📝 调用语义已定义，未实现 |
| `Function`（纯函数） | §3.6 | 📝 参数即 `locals`、元数编译期检查，见 [flow.md](./flow.md) §4.1 |
| `Query` / `LocalValue` | [query-objects.md](./query-objects.md) §1 | 📝 参数与位置已定义，未实现 |
| `CreateObject` / `UpdateObject` / `DeleteObject` | [data-objects.md](./data-objects.md) §3 | 📝 写语义（`patch`）、寻址、失败、返回已定义 |
| `Transaction` | [data-objects.md](./data-objects.md) §4 | 📝 原子/隔离/取消/幂等已定义；**步骤间传值未定** |
| 数据模型（`Schema`/`Property`/`data_type`/`_id`/版本/权限） | [data-model.md](./data-model.md) | 📝 已定义表面，**模式演进、引用完整性未定** |
| `Format` / `Expr` | [query-objects.md](./query-objects.md) §1.5 | 📝 模板语法已定义；`DatetimeFormat` ❓（没有日期类型） |
| 失败（`on_error` / `OnError` / `error` / `Assert` / 失败报告） | [failure.md](./failure.md) | 📝 分类、同形形式、冒泡、错误码、兜底层级、`Assert` 与报告形状已定义；未实现 |
| 模块与应用（编译输入、全局名字、无 `Import`） | [modules.md](./modules.md) | 📝 编译单位、名字唯一性、目录不参与命名已定义；未实现 |
| 流控（`when` / `Branch` / `Each` / `Function` / `InvokeFunction` / `Routine` / `InvokeRoutine`） | [flow.md](./flow.md) | 📝 参数、语义、失败、可见性已定义；未实现 |
| `Page` / `Modal` / `Component` / `ComponentUse` | [builtin-objects.md](./builtin-objects.md) §3 | ❓ 有属性表，**没有"Page 应用如何被服务端执行"的语义** |
| UI 对象（44 个） | [ui-objects.md](./ui-objects.md) | ❓ 属性表 + 渲染约定；没有渲染器 |
| `Foreach` / `Match` | [query-objects.md](./query-objects.md) §1 | 📝 `it` 绑定、空集合（`alt`）、值/命令位置的区别定义在 [flow.md](./flow.md) §2.4、§3.2 |
| `DataFilter` / `DataExtract` / `DataFormat` | [query-objects.md](./query-objects.md) §1.6 | ❓ 有例子和属性，语义细节未逐条定义 |
| `Validate` | [builtin-objects.md](./builtin-objects.md) §5.3 | 📝 规则词表、错误码、顺序、跨端分工已定义；`ValidateLocals` 是兼容写法 |
| `ConditionCheck` | §5.3 | 📝 定义为 `when` 的兼容写法（[flow.md](./flow.md) §2.2），未实现 |
| 导航/界面命令（`RouteTo`/`ShowModal`/…） | §5.4 | ❓ 参数表；"谁执行、在哪执行"未定义 |
| `SetSession` / `ClearSession` | §5.4 | ❓ 只有参数名；会话是什么、存在哪、谁看得见都没定义 |
| `Enum`（字段值域） | [data-model.md](./data-model.md) §2.3 | 📝 存储形态、校验、`default`、比较、演进已定义 |
| `Config` / `RouteConfig` | §4 | ❓ 参数表，无数据模型语义 |
| `Resource` / `Attribute` | §4 | ❓ 各自卡在不存在的前提上（`Resource` 要日期类型，`Attribute` 要 `user`），[data-model.md](./data-model.md) §13 |

## 3. 运行时能力

| 主题 | 出处 | 状态 |
|---|---|---|
| VM 可进 tokio 任务、取消、预算 | [vm-migration.md](./vm-migration.md) P8 | ✅ |
| 异步：命令返回一个 `Future`，一次 `await` | [vm-async.md](./vm-async.md) | ✅ |
| 指令集（59 条） | [vm-architecture.md](./vm-architecture.md) | ✅ 实现；**37 条没有生产者**，分类见 [vm-testing.md](./vm-testing.md) §3.1 |
| 服务端：`POST /run` | [vm-migration.md](./vm-migration.md) P8.12 | ✅ 最小形态（无输入、返回字符串）；**将改名到 `/_ho/api/call`**（[serve.md](./serve.md) §3） |
| 服务：`/_ho/` 保留前缀、端点、SPA fallback | [serve.md](./serve.md) | 📝 前缀、硬性规则、端点已定义；服务端仍用旧路径 |
| 全局（跨请求状态） | —— | ❓ 指令存在（`GlobalGet`/`GlobalSet`），**语言入口与语义都未定义** |
| 会话 | —— | ❓（`SetSession` 只是一个参数表） |
| 权限 | [data-model.md](./data-model.md) §11 | 📝 明确"不在语言层表达，由宿主判断" |

## 4. 编辑器

| 主题 | 出处 | 状态 |
|---|---|---|
| 编辑器跑同一个解析器（wasm） | [editor-support.md](./editor-support.md) | ✅ |
| 高亮 / 折叠 / 诊断 | 同上 | ✅（诊断 = 语法错误） |
| 增量解析 | editor-support.md §6 | ❓ 记了做法，未实现 |
| 语义诊断（未知属性等） | 同上 | ❓ 需要对象注册表 |

## 5. 要动手时，先补哪个定义

按"卡住实现的程度"排序：

1. **流控能不能落地**（📝）：`when` / `Branch` / `Each` 只是 `JumpIf*` 与 `IterNext`，
   是唯一"定义完整、成本最低、卡住所有真实逻辑"的一层 —— 任何 `Action`/`Page` 都先要它
   （[flow.md](./flow.md)）。
2. **`Page` 如何被执行**（❓）：没有它，"HOLA 应用"只能是一个 `Program`；`Page`/UI
   对象/事件全是悬空的。
3. **会话与全局状态**（❓）：`SetSession` 只有参数名；而 `locals` 每请求重来，
   任何"记住"都需要它。
4. **`Transaction` 步骤间传值**（📝 缺一条）：没有它，事务无法表达"建了单再改库存"。
5. **`Schema` 的模式演进 / 引用完整性**（📝 缺两条）：影响 store 的实现形状。
6. **值层函数**（📝）：字符串与集合的纯函数不需要新类型、新指令，是唯一"当天能
   落地、且立刻让表达式写得出来"的一批（[values.md](./values.md) §10）。

## 6. 维护规则

- 新增一个对象时，先在本清单里定它的状态，再去写对象文档 —— 顺序反了就会出现
  "100 个对象、4 个实现"这种局面；
- 一个 `❓` 变成 `📝` 的条件是：**参数、语义、失败方式、可见性**四件都写了；
- 一个 `📝` 变成 `✅` 的条件是：有可执行用例（`hola_parser/tests/syntax/`、
  `highorder_core/tests/semantics/`，或对象自己的集成测试）。
