import { copyFileSync, existsSync } from 'node:fs'
import path from 'path'

import { defineConfig } from 'vite'

/**
 * The default `wasm` is `new URL('./hola_wasm.wasm', import.meta.url)` (see
 * src/parser.js), which after bundling points next to the entry file — so the
 * artifact has to land in dist/ as well as in src/. `prebuild` is what produces
 * it, so a missing file here means the build ran without it.
 */
function copyWasm() {
    return {
        name: 'hola-copy-wasm',
        writeBundle() {
            const from = path.resolve(__dirname, 'src/hola_wasm.wasm')
            if (!existsSync(from)) {
                this.error('src/hola_wasm.wasm is missing: run `pnpm run wasm` first')
                return
            }
            copyFileSync(from, path.resolve(__dirname, 'dist/hola_wasm.wasm'))
        },
    }
}

export default defineConfig({
    plugins: [copyWasm()],
    build: {
        outDir: 'dist',
        emptyOutDir: true,
        minify: true,
        // Two artifacts for two consumers: the ESM entry `package.json` points
        // at, and a `<script>` build for the demo and for plain HTML pages.
        // There is deliberately no CJS build — CodeMirror 6 and lezer are ESM.
        lib: {
            name: "hola_editor",
            fileName: (format) => format === 'iife' ? 'codemirror_hola_editor.iife.js' : 'index.js',
            entry: path.resolve(__dirname, 'src/index.js'),
            formats: ['es', 'iife'],
        }
    }
})
