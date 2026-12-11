# 编辑器支持（编辑器 spec）

本文定的是**编辑器与服务端/权威解析器之间的边界**：编辑器支持到哪一层、它凭什么
判断对错、两边靠什么保持同步。

## 1. 一条原则

**语法只有一个实现**：`crates/hola_parser`（→ `hola_compiler` → `hola_bytecode`）。
程序怎么跑，由它决定。

历史上编辑器有第二份实现：`packages/codemirror-hola/src/hola.grammar`（lezer 文法）
加上 `packages/hola-compiler`（819 行 JS 的 tokenizer/parser）。两份都漂了 ——
lezer 文法停在对象层，`{{ ... }}` 里的表达式一个都标不出来；JS 那份实现的是
Rust 侧已经删掉的 JSON lowering。**两者都已删除**（前者在接入 wasm 时移除，后者
在 2026-12 删除，`packages/` 里不再有第二份语法实现）。

教训写在这一条里：**能被构建检验的实现才会被维护，第二份语法一定漂。**

现在编辑器不再有自己的语法：

```text
crates/hola_parser ──▶ crates/hola_wasm (wasm32) ──▶ packages/codemirror-hola
   （权威）                （扁平节点表 + 诊断）            （lezer 树 + lint）
```

## 2. 编辑器支持到哪一层

| 能力 | 谁提供 | 说明 |
|---|---|---|
| 语法高亮 | wasm 的节点表 + 本包的 `styleTags` | 结构、字面量、注释、运算符、标点都由同一棵树给出 |
| 语法诊断 | wasm（`SyntaxError` 的 span） | 与 `highorder` 报的是同一个错 |
| 语义诊断 | wasm（`hola_compiler::semantic::check`） | 未知调用、未知命令对象、未知顶层对象、闭合对象的未知属性；消息与编译器同一份 |
| 折叠 / 缩进 / 括号配对 | `@codemirror/language` 的 props | 由节点名驱动（`Object`、`List`、`ExprList`） |
| 补全 | 本包手写的很小一份 | 只有 `locals` 和 `builtins` 的函数名 |
| 悬停 / 跳转 | **不做** | 需要语义信息（哪个对象、哪个字段），当前语言层还没有 |
| 运行 / 预览 | **不做** | 程序只在 CLI 与服务端跑；编辑器不执行用户代码 |
| 开放 UI 对象 | **不检查** | UI 对象类型开放，客户端/插件可以新增；不猜属性表，避免假错误 |

编辑器**不产出任何被信任的东西**：即使它的诊断与运行时不符，影响也只是少一条
红线或多一条红线，不会改变程序的行为。

## 3. 接口：wasm 导出什么

`crates/hola_wasm` 是 `hola_parser` 的薄壳，没有 `wasm-bindgen`，只有
`extern "C"`：

```text
hola_alloc(len) -> ptr              为源码分配内存
hola_parse(ptr, len) -> ptr         返回 blob；首个 u32 是它自己的长度
hola_free(ptr, len)                 释放上面两者
hola_names_ptr() / hola_names_len() 节点种类名，'\n' 分隔，按 id 排
```

blob 布局（小端 u32）：

```text
[u32 total][u32 节点数][u32 诊断数][u32 消息字节数]
[节点数 * 4]   type, start, end, extent     —— 子节点在前，父节点在后
[诊断数 * 3]   start, end, 消息在池中的偏移
[消息字节]     UTF-8，紧挨着排列
```

`type` 是节点种类的 id：JS 侧用 `hola_names_*` 报出的名字建 lezer
`NodeType`，所以 id 与名字不可能对不上 —— 这是把「两份列表」变成「一份」的
关键。

### 3.1 偏移单位：字节，不是 UTF-16

Rust 的 span 是 **UTF-8 字节偏移**；CodeMirror 的位置是 **UTF-16 码元**（JS
字符串下标）。所以 JS 侧每次解析都要转换一次（`byteToUtf16`）。这个差异在
ASCII 上完全看不出来，在任何非 ASCII 文本上都是错的 —— 因此它有一条测试
（`packages/codemirror-hola/test/parser.test.js`），不是一句注释。

### 3.2 语义诊断走同一个检查

语法树建好后，wasm 调 `hola_compiler::semantic::check`。它遍历：

- `{{ ... }}` 调用：复用编译器的 `resolve_name`；
- 命令位置的命名对象：检查标准宿主是否认识这个名字；
- 顶层对象：只检查不含点的简单名，避免把 `System.String` 这类类型名当声明；
- 闭合对象：按 `hola_compiler::schema` 的属性清单报未知属性。

因此：

- 编辑器标出的错误与 `highorder` 编译错误是同一份消息、同一个 span；
- `Function.name` 自动加入允许集，`map`/`filter` 等编译器 lowering 的名字放行；
- `Branch`/`Each`/`OnError`/`Transaction` 的子对象按命令检查；
- `Page`/UI 子树按开放对象处理，不检查未知对象名或属性。

编译器在 lowering 前也跑同一个 `semantic::check`，所以 native 与 wasm 不是两套
规则。诊断仍然编码在同一个 blob 的 diagnostic 表里，JS 侧不需要区分语法与语义。

## 4. 怎么保持同步

三道闸，任何一道坏了都会让构建失败：

1. **语料**（`crates/hola_parser/tests/syntax/{accept,reject}`）：语言接受的
   每一种写法、每一种被拒绝的写法及其错误消息。新增语法必须同时加文件。
2. **Rust 侧**：`crates/hola_wasm` 的测试会遍历同一份语料，断言每种写法都能
   建出合法的树（节点在父节点内、兄弟节点有序、顶层覆盖全文）。
3. **JS 侧**：`packages/codemirror-hola/test/` 用真实 wasm 跑端点测试 ——
   节点覆盖原文、诊断位置正确、非 ASCII 文本的偏移正确、语法错误时仍有树。

`grammar.ebnf` 是给人读的同一份规范，`language-spec.md` 指向它。

## 5. 构建

```bash
scripts/build-wasm.sh --copy     # 编 wasm 并拷进 packages/codemirror-hola/src
cd packages/codemirror-hola && pnpm build
```

`pnpm dev` / `pnpm build` 会先跑 `wasm` 这一步。`wasm` 目标与
`wasm32-unknown-unknown` 是唯一的要求（无需 `wasm-bindgen`、无需 `wasm-pack`），
CI 里也有一条 `scripts/build-wasm.sh`。

`.wasm` 是产物，不入库（见 `.gitignore`）。

## 6. 已知限制

- **解析是整文件、同步的**：每次输入重解析全部文本（`createParse` 忽略
  `TreeFragment`）。几百行是亚毫秒级，上万行需要增量。

  **待办（增量解析）**：`HolaParser.createParse` 目前把 `fragments` 丢掉，整篇
  重解析。要做的两件事：
  1. Rust 侧接受「只解析一段」的入口（现在是整串 parse）；
  2. JS 侧把未变动的 `TreeFragment` 直接复用，只把改动区间交给 wasm。
  触发条件：单文件超过约一万行，或输入时 perceivable 卡顿。设计参考
  CodeMirror 的 `parseMixed`/`TreeFragment.applyChanges`。

  注意 wasm 侧现在还是「一次性返回整棵树」，增量需要它按区间返回，ABI 也要扩。
- **补全很小**：只列 `locals` 与 builtins。宿主对象（`ConsoleOut`、`Fetch`…）
  的名字还没有一份可查询的注册表，编一份假的比不补全更糟。
- **语义诊断按闭合表工作**：调用名、命令对象名、顶层对象名，以及
  `hola_compiler::schema` 里列出的对象属性会报错。UI 对象类型是开放的，
  `Page` 子树里的自定义对象/属性不会报错——这是为了避免假错误，不是遗漏。
  函数元数、高阶函数第二参数的名字仍是 P8 的加固项。
- ~~`packages/hola-compiler`~~：已删除（无调用者）。
