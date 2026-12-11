// The wasm boundary: the parser's own tests are in Rust, so what is tested
// here is exactly the part Rust cannot check — that a byte offset becomes the
// UTF-16 index CodeMirror counts in.

import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

import { beforeEach, describe, expect, it } from 'vitest'

import { loadHolaParser } from '../src/parser.js'
import { byteToUtf16, loadHolaWasm } from '../src/wasm.js'

// The artifact, not a committed copy: `scripts/build-wasm.sh` produces it and
// CI runs that before this test, so what is tested is what the editor loads.
const wasmPath = process.env.HOLA_WASM
    ? process.env.HOLA_WASM
    : fileURLToPath(new URL('../../../target/wasm32-unknown-unknown/release/hola_wasm.wasm', import.meta.url))

let bytes
let wasm
let language

beforeEach(async () => {
    bytes = readFileSync(wasmPath)
    wasm = await loadHolaWasm(new Uint8Array(bytes))
    language = await loadHolaParser(new Uint8Array(bytes))
})

describe('the wasm module', () => {
    it('reports its node kinds in id order', () => {
        expect(wasm.names[0]).toBe('Document')
        expect(wasm.names).toContain('PropertyKey')
        expect(wasm.names).toContain('Slice')
    })

    it('parses a program into nodes which cover the source', () => {
        const source = 'Program {\n    a: 1\n}\n'
        const { nodes, diagnostics } = wasm.parse(source)

        expect(diagnostics).toEqual([])
        expect(nodes.length).toBeGreaterThan(3)

        const top = nodes[nodes.length - 1]
        expect(wasm.names[top.kind]).toBe('Document')
        expect(top.from).toBe(0)
        expect(top.to).toBe(source.length)

        // Every node's offsets index the source string, not its bytes.
        for (const node of nodes) {
            expect(node.from).toBeGreaterThanOrEqual(0)
            expect(node.to).toBeLessThanOrEqual(source.length)
            expect(node.from).toBeLessThanOrEqual(node.to)
        }
    })

    it('reports a semantic diagnostic for an unknown call', () => {
        const source = 'Program { a: {{ fn.nope(1) }} }\n'
        const { diagnostics } = wasm.parse(source)

        expect(diagnostics).toHaveLength(1)
        expect(diagnostics[0].message).toContain('no function named `fn.nope`')
        expect(source.slice(diagnostics[0].from, diagnostics[0].to)).toBe('fn.nope(1)')
    })

    it('reports an unknown property on a closed object', () => {
        const source = 'Program { ConsoleOut { nope: 1 text: "x" } }\n'
        const { diagnostics } = wasm.parse(source)

        expect(diagnostics).toHaveLength(1)
        expect(diagnostics[0].message).toContain('`ConsoleOut` has no property `nope`')
        expect(source.slice(diagnostics[0].from, diagnostics[0].to)).toBe('nope')
    })

    it('reports a diagnostic for text the runtime would reject', () => {
        const { diagnostics } = wasm.parse('Program {\n    a: 1e3\n}\n')

        expect(diagnostics).toHaveLength(1)
        expect(diagnostics[0].message).toContain('`1e3`')
        expect(diagnostics[0].from).toBe(17)
        expect(diagnostics[0].to).toBe(20)
    })
})

describe('offsets', () => {
    it('converts a byte offset to a UTF-16 index', () => {
        const source = 'héllo, 世界'

        // `héllo` is 6 bytes and 5 code units, `, ` is two of each, and each CJK
        // character is 3 bytes and 1 unit: 14 bytes, 9 units.
        const decode = byteToUtf16(source)

        expect(new TextEncoder().encode(source)).toHaveLength(14)
        expect(source).toHaveLength(9)

        expect(decode(0)).toBe(0)
        expect(decode(1)).toBe(1) // after `h`
        expect(decode(3)).toBe(2) // after `é`, which is two bytes
        expect(decode(6)).toBe(5) // after `héllo`
        expect(decode(8)).toBe(7) // the first CJK character
        expect(decode(14)).toBe(9) // the end
    })

    it('keeps a node on the text it describes when the source is not ASCII', () => {
        // The bug this pins: a node reported in bytes applied to a JS string
        // drifts by two positions per non-ASCII character, silently.
        const source = 'Program {\n    // 你好\n    t: "héllo"\n}\n'
        const { nodes } = wasm.parse(source)

        const string = nodes.find((node) => wasm.names[node.kind] === 'String')
        expect(source.slice(string.from, string.to)).toBe('"héllo"')

        const comment = nodes.find((node) => wasm.names[node.kind] === 'Comment')
        expect(source.slice(comment.from, comment.to)).toBe('// 你好')
    })
})

describe('the CodeMirror parser', () => {
    it('builds a tree whose top node spans the document', () => {
        const source = 'Program {\n    a: {{ 1 + 2 }}\n}\n'
        const parse = language.parser.startParse(source)
        const tree = parse.advance()

        expect(tree.length).toBe(source.length)
        expect(tree.type.name).toBe('Document')

        const names = []
        tree.iterate({
            enter: (node) => names.push(node.name),
        })

        expect(names).toContain('Object')
        expect(names).toContain('Property')
        expect(names).toContain('Expression')
        expect(names).toContain('Binary')
        // Punctuation the AST throws away is still in the tree: it is what the
        // highlighter colours.
        expect(names).toContain('Punctuation')
    })

    it('keeps a tree when the file does not parse', () => {
        const source = 'Program {\n    a: 1e3\n}\n'
        const tree = language.parser.startParse(source).advance()

        expect(tree.length).toBe(source.length)

        const names = []
        tree.iterate({
            enter: (node) => names.push(node.name),
        })

        // No structure — but the tokens are still there, so the file keeps its
        // colours while it is being written.
        expect(names).toContain('Unknown')
        expect(names).not.toContain('Object')
    })

    it('advances once and then reports it is done', () => {
        const parse = language.parser.startParse('Program { a: 1 }')

        expect(parse.advance()).not.toBeNull()
        expect(parse.advance()).toBeNull()
    })
})
