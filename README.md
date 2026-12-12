# HighOrder

## What is HighOrder

**A language and runtime that describes a whole application — data, logic and UI — in one shape an
agent can read, write and run.**

Hola (HighOrder Language) is declarative: a `.hola` file is just **objects**, and every object has
properties and children. There is no class layer, no markup/script/style split, no control-flow
boilerplate: the same tree holds the records, the `Query` / `Foreach` logic and the
`Page` / `Column` / `Button` interface. The tree stays JSON-serializable, so it can be generated,
diffed, validated, visually edited and executed by the same pipeline.

Every program is compiled to bytecode and run by a VM; side effects — console, file, network, UI —
come from system objects the host provides. The editor does not have its own grammar: it runs the
authoritative parser compiled to WebAssembly, so highlighting, folding and diagnostics can never
drift from what actually executes.

- **One description for everything** — records, queries, events, layout and style are all objects.
- **Agent-friendly by construction** — flat, regular, serializable syntax; no hidden state.
- **Declarative execution** — document order, no implicit concurrency; concurrency is a capability
  of a command, not syntax.
- **One grammar** — `hola_parser` → `hola_compiler` → `hola_bytecode` → `hola_vm`, in Rust.
- **Editor included** — CodeMirror package driven by the same parser via `hola_wasm`.
- **One web client** — a single app, reachable only through the `<highorder-app>`
  element; React is its implementation detail. See [docs/webclient.md](docs/webclient.md).

```hola
Page {
    route: "/inbox"

    Column {
        Title { title: "Open work" }
        PlainText { text: "{{ count(open) }} items" }

        DataTable {
            data: Query { from: "object.todo"  order_by: "-created"  limit: 30 }
            TableColumn { field: "title"  label: "Title" }
            TableColumn { field: "owner"  label: "Owner" }
        }
    }
}
```

## 简介

**用一套语言描述整个应用——数据、逻辑、界面——并且形状规整到智能体能直接读写和运行。**

Hola（HighOrder Language）是声明式语言：一个 `.hola` 文件只由**对象**组成，对象有属性和子对象。
没有类层、没有结构/脚本/样式三分，也没有控制流模板代码：同一棵树里既有数据记录，也有
`Query` / `Foreach` 的逻辑，还有 `Page` / `Column` / `Button` 的界面。树保持 JSON 可序列化，
因此可以被生成、diff、校验、可视化编辑，并由同一条流水线执行。

程序统一编译为字节码交给 VM 执行；副作用（控制台、文件、网络、界面）都由宿主提供的系统对象
负责。编辑器没有第二份语法：它跑的就是权威解析器编译出的 WebAssembly，高亮、折叠、诊断不会
和真正执行的东西分叉。

- **一套描述装下全部**：记录、查询、事件、布局、样式都是对象。
- **天生适合智能体**：扁平、规整、可序列化，没有隐藏状态。
- **声明式执行**：按文档顺序，无隐式并发；并发是命令的能力，不是语法。
- **只有一份语法**：`hola_parser` → `hola_compiler` → `hola_bytecode` → `hola_vm`（Rust）。
- **自带编辑器**：CodeMirror 包通过 `hola_wasm` 复用同一个解析器。
- **一个 web 客户端**：浏览器端只有一个 app，对外只有 `<highorder-app>` 元素，
  React 只是内部实现。结构决定见 [docs/webclient.md](docs/webclient.md)。

## Status

Early (0.1.x). The core language, query objects, console I/O and HTTP `Fetch` are implemented; the
UI object set and the platform around it are still filling in.

## Docs

- [docs/hola/README.en.md](docs/hola/README.en.md) — English entry point
- [docs/hola/language-spec.md](docs/hola/language-spec.md) — syntax: objects, properties, literals,
  `{{ }}` expressions
- [docs/hola/design.md](docs/hola/design.md) — document layer vs. runtime, flow, system objects
- [docs/hola/vm-architecture.md](docs/hola/vm-architecture.md) — bytecode and VM
- [docs/hola/editor-support.md](docs/hola/editor-support.md) — one parser, also in the editor
- [docs/webclient.md](docs/webclient.md) — the web client: one app, one element, one
  Tailwind root, served by the runtime (`cargo run -p highorder -- --assets apps/webapp/dist`)
- [docs/desktop.md](docs/desktop.md) — the desktop shell (Tauri): same arguments as the CLI,
  the terminal's output becomes a window

## License

MIT OR Apache-2.0
