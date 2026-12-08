This package implements Hola language support for the
[CodeMirror](https://codemirror.net/) code editor.

The grammar is not here. There is one Hola parser in this repository
(`crates/hola_parser`) and this package runs it: `crates/hola_wasm` compiles the
parser to WebAssembly and hands back a flat node table, which is the shape
lezer's `Tree.build` reads. Highlighting, folding and indentation come from that
tree, and diagnostics come from the same parse — so the editor underlines what
`highorder run` would reject.

```
crates/hola_parser ──▶ crates/hola_wasm (wasm32) ──▶ this package
     (authority)            (nodes + diagnostics)        (lezer tree + lint)
```

The design, the ABI and what is deliberately not supported are in
[`docs/hola/editor-support.md`](../../docs/hola/editor-support.md).

## Building

The module is an artifact, not a source file:

```bash
scripts/build-wasm.sh --copy     # from the repository root
```

`pnpm dev` and `pnpm build` run it for you (`predev`/`prebuild`). It needs only
the `wasm32-unknown-unknown` target — no `wasm-bindgen`, no `wasm-pack`.

## API Reference

```js
import { hola_editor } from '@highorder/codemirror-hola'

await hola_editor({
    code: 'Program { ConsoleOut { text: "hi" } }',
    parent_id: 'app',
    // Where the module is, if your bundler does not handle `.wasm` imports.
    // The default is `./hola_wasm.wasm` next to this package's sources.
    wasm: new URL('@highorder/codemirror-hola/hola_wasm.wasm', import.meta.url),
    changed_cb: (code) => {},
})
```

`hola_editor` is `async`: the parser is WebAssembly, so the module has to be
instantiated before an `EditorState` can hold its tree. It returns the
`EditorView`.

For a language support without the editor shell:

```js
import { hola } from '@highorder/codemirror-hola/src/hola.js'

const { support } = await hola(wasmUrl)   // a LanguageSupport
```
