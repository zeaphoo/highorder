# Hola 语言文档

[English](./README.en.md) | 中文

Hola（HighOrder Language）是 HighOrder 平台的声明式应用描述语言。一个 `.hola`
文件由「对象（Object）」组成，对象包含属性（property）和子对象（children）。

本目录是从 `highorder-legacy/docs/docs/hola` 迁移并整理的规范与参考文档。

## 文档地图

| 文档 | 内容 | 状态 |
|---|---|---|
| [language-spec.md](./language-spec.md) | 词法、对象、属性、列表、字面量、`{{ }}` 表达式 | 已实现语法 |
| [design.md](./design.md) | 文档层/运行时边界、表达式、流程与系统对象约定 | 设计约定 |
| [expressions.md](./expressions.md) | 表达式入口、语法、优先级、语义、兼容规则 | 已实现 |
| [grammar.ebnf](./grammar.ebnf) | 语法形式化描述 | 可执行用例在 `crates/hola_parser/tests/syntax/`；两者必须同改 |
| [types.md](./types.md) | 值类型：有哪些类型、相等/真值/显示/转换/null 传播 | 可执行用例在 `crates/highorder_core/tests/semantics/` 与 `numerics.rs`；改语义就同改 |
| [data-model.md](./data-model.md) | 数据模型：`Shape`/`Schema`、`Memory`/`Session`/`Store` 三个容器、`_id` 与版本、行的演进（读侧合成 + `unset`） | 已实现；引用完整性待定 |
| [migration.md](./migration.md) | 迁移：零迁移的边界、`Migration`、`pending` 驱动的分批/幂等/记账、空库基线、禁 `Fetch`/`Publish` | 已实现（`highorder migrate`） |
| [serve.md](./serve.md) | 服务：`/_ho/` 保留前缀、端点（`/_ho/api/call`）、SPA fallback、路由冲突规则 | 已实现 |
| [page.md](./page.md) | Page：URL → 渲染树 JSON → 客户端渲染 → 事件回传；`name`/`meta`/`values`、`effects`、全量树 + diff | 服务端已实现；客户端视觉映射部分 |
| [modules.md](./modules.md) | 模块与应用：一次编译的输入集合（文件或目录）、全局名字、为什么没有 `Import` | 已实现（`Shape`/`Schema` 合并随 P4） |
| [artifact.md](./artifact.md) | 构建产物 `.hob` v1：JSON 字段、`sources`、`base`、构建/加载规则、版本兼容 | 已实现 |
| [values.md](./values.md) | 值层：字符串/集合/数字显示/日期/正则（含正则引擎约束）、错误码 | 全部已实现；`fn.now`/`fn.today` 不注入时钟 |
| [service.md](./service.md) | 服务：`Serve`（静态/站点/WS）、`Service`（method/path/auth/result）、WebSocket 的 call 与 topic | 已实现（服务端） |
| [query.md](./query.md) | 查询：`filter` 是表达式、可下推子集、编译器/实现层的分工、排序分页、`Aggregate`、`Schema.index` | `Query`/`Aggregate` 已实现；`Schema.index` 解析但忽略 |
| [session.md](./session.md) | 会话与身份：`Session` 容器、`user` 只读上下文、登录重签会话、`Logout` | 已实现；真实认证接线部分 |
| [failure.md](./failure.md) | 失败：默认中止、`on_error`/`OnError`、`error` 根变量、`Assert`、错误码与失败报告、兜底层级 | 已实现（HTTP/WS 返回报告 JSON） |
| [flow.md](./flow.md) | 流控：`when`/`Branch`（分支）、`Each`/`Foreach`（循环）、`Function`/`Action`/`Routine`（函数与复用）、不进入语言的清单 | 已实现 |
| [data-objects.md](./data-objects.md) | 数据对象：读（`Query`/`Fetch`）、写（`Create`/`Update`/`Delete` + `patch` + `unset`）、原子（`Transaction`） | Memory/Session/Store CRUD 与 Transaction 已实现 |
| [spec-status.md](./spec-status.md) | **哪些东西已经定义**：✅/📝/❓ 三档，以及"动手前先补哪个定义" | 随文档更新 |
| [roadmap.md](./roadmap.md) | **按什么顺序实现**：P0–P8 阶段、每阶段验收标准与要新增的语料 | 随实现推进更新 |
| [hardening.md](./hardening.md) | fuzz、Miri、bench 基线、CI 分片：各自防什么、怎么跑 | 已接入 |
| [namespace.md](./namespace.md) | 类型名中的命名空间（`System.String`） | 语法已实现，编译转换待完善 |
| [io-objects.md](./io-objects.md) | `Program` 入口、`ConsoleOut`/`ConsoleInput` 控制台 I/O | v0 已实现 |
| [net-objects.md](./net-objects.md) | `Fetch`：一次等待内的并发请求、JSON 读取、TLS 信任 | 已实现（HTTP + HTTPS，系统信任库） |
| [builtin-objects.md](./builtin-objects.md) | 核心对象、数据模型、命令、事件与内置函数 | 运行时参考 |
| [query-objects.md](./query-objects.md) | `Query`、`Foreach`、`Match`、`Expr`、`Format` 等 | 运行时参考 |
| [ui-objects.md](./ui-objects.md) | 界面容器、展示、输入对象与样式 | 运行时参考 |
| [examples/](./examples/) | 可直接阅读的语法示例 | 已实现语法 |
| [编辑器支持](./editor-support.md) | 编辑器与权威解析器的边界、wasm 接口、同步机制、已知限制 | 已定稿 |

## 阅读顺序

1. 先读 `language-spec.md`，理解对象、属性和值。
2. 读 `design.md`，理解文档层与 runtime 的边界。
3. 读 `expressions.md`，理解 `{{ ... }}`、旧字符串表达式槽位和模板的区别。
4. 写命令行程序时读 `io-objects.md`，理解 `Program` 入口和
   `ConsoleOut` / `ConsoleInput`。
5. 再读 `builtin-objects.md`、`query-objects.md`、`ui-objects.md`，了解
   `Page`、`Modal`、`Query`、`Foreach`、`UpdateObject`、`Column`、`Button`
   等默认对象分别做什么。

## 编辑器

语法只有一个权威，编辑器**没有第二份实现**：

- **语义权威**：`crates/hola_parser`（→ `hola_compiler` → `hola_bytecode`）。
- **编辑器**（`packages/codemirror-hola`）：跑的就是这个解析器 —— 它被编成
  WebAssembly（`crates/hola_wasm`），高亮、折叠与诊断都来自同一棵树。
  lezer 文法与 `packages/hola-compiler` 那两份实现都已删除：`packages/` 里不再有
  第二份语法实现。
- 边界、wasm 接口与已知限制见 [editor-support.md](./editor-support.md)。

## 设计约定

语言与运行时之间的边界约定（文档层、表达式、流程、系统对象）见
[design.md](./design.md)。

## 迁移说明

迁移自 `highorder-legacy/docs/docs/hola`：

- `language-spec.md`：修正了注释、命名空间、表达式范围的描述；
- `hola-grammar.ebnf` / `.peg`：原样迁移，作为语法形式化参考；
- `NAMESPACE_FEATURE.md`：迁移为 `namespace.md`；
- `examples/*.hola`：原样迁移。

`expressions.md`、`builtin-objects.md`、`query-objects.md`、`ui-objects.md`
为新增文档。`README.en.md` 为英文版本。
