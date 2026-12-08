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
| [expressions.md](./expressions.md) | 表达式入口、语法、优先级、语义、兼容规则 | 规范草案 |
| [grammar.ebnf](./grammar.ebnf) | 语法形式化描述 | 可执行用例在 `crates/hola_parser/tests/syntax/`；两者必须同改 |
| [namespace.md](./namespace.md) | 类型名中的命名空间（`System.String`） | 语法已实现，编译转换待完善 |
| [io-objects.md](./io-objects.md) | `Program` 入口、`ConsoleOut`/`ConsoleInput` 控制台 I/O | v0 已实现 |
| [net-objects.md](./net-objects.md) | `Fetch`：一次等待内的并发请求、JSON 读取、TLS 信任 | 已实现（HTTP + HTTPS，系统信任库） |
| [builtin-objects.md](./builtin-objects.md) | 核心对象、数据模型、命令、事件与内置函数 | 运行时参考 |
| [query-objects.md](./query-objects.md) | `Query`、`Foreach`、`Match`、`Expr`、`Format` 等 | 运行时参考 |
| [ui-objects.md](./ui-objects.md) | 界面容器、展示、输入对象与样式 | 运行时参考 |
| [examples/](./examples/) | 可直接阅读的语法示例 | 已实现语法 |
| **编辑器支持** | `packages/codemirror-hola`（高亮文法）与 `packages/hola-compiler`（JS 侧实现）的定位、与权威解析器的关系 | **待写独立 spec**（`editor-support.md`），见下方「编辑器」 |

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

语法只有一个权威，编辑器的目标是**不再有第二份实现**：

- **语义权威**：`crates/hola_parser`（→ `hola_compiler` → `hola_bytecode`）。
  程序怎么跑，由它决定。
- **编辑器**（`packages/codemirror-hola`）：目标是把同一个解析器编成 WASM 在
  浏览器里跑（`crates/hola_wasm`），高亮与诊断都来自它，用
  `crates/hola_parser/tests/syntax/` 那套语料验证两边一致。
  编辑器**不产出**任何被信任的东西 —— 程序仍然只在服务端/CLI 里跑。
- 现状与计划见 `vm-migration.md` 与**待写的** `editor-support.md`：lezer 文法
  目前只覆盖对象层，`{{ ... }}` 还不能高亮；`packages/hola-compiler` 已无调用者。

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
