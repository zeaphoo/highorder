// `hola()` is the one function the editor entry actually calls, and it is the
// only place where the three layers meet: the wasm module, the lezer parser
// built over it, and the NodeProps that colour, fold and indent the result.
// Nothing covered it, which is how `parser.configure` came to be called on a
// parser class that had no such method.

import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

import { NodeProp } from '@lezer/common'
import { beforeAll, describe, expect, it } from 'vitest'

import { hola } from '../src/hola.js'

const wasmPath = process.env.HOLA_WASM
    ? process.env.HOLA_WASM
    : fileURLToPath(new URL('../../../target/wasm32-unknown-unknown/release/hola_wasm.wasm', import.meta.url))

const SOURCE = 'Page {\n    Title { title: "hi" }\n}\n'

describe('hola() — the language support the editor loads', () => {
    let support

    beforeAll(async () => {
        ;({ support } = await hola(new Uint8Array(readFileSync(wasmPath))))
    })

    it('produces a language whose parser reads the wasm tree', () => {
        const tree = support.language.parser.startParse(SOURCE).advance()

        const names = []
        tree.iterate({ enter: (node) => names.push(node.name) })

        expect(tree.length).toBe(SOURCE.length)
        expect(names).toContain('Object')
        expect(names).toContain('Punctuation')
    })

    it('attaches the props passed to hola(), not a bare node set', () => {
        const types = support.language.parser.nodeSet.types

        // Bracket matching is a NodeProp from the same list `hola()` passes
        // to `configure`: if the props were dropped, the node type is still
        // there but nothing knows what closes it.
        const object = types.find((type) => type.name === 'Object')
        expect(object.prop(NodeProp.openedBy)).toBe('{')
        expect(object.prop(NodeProp.closedBy)).toBe('}')
    })
})
