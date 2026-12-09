// The CodeMirror parser: wasm output → lezer tree.
//
// CodeMirror wants a `Parser` (this module), which builds a `Tree` over a
// `NodeSet`. Both are plain objects; the interesting part is that the node
// types are built from the names the wasm module reports, so the ids and the
// names cannot drift apart the way a generated grammar and its `.grammar` file
// can.

import { NodeSet, NodeType, Parser, Tree } from '@lezer/common'

import { byteToUtf16, loadHolaWasm } from './wasm.js'

/**
 * Build the node types from the names the module reports.
 *
 * No props here: highlighting, indentation and folding are attached by
 * `hola.js` through `parser.configure`, which is where the language is defined.
 * A node kind added on the Rust side therefore arrives with no props rather
 * than with wrong ones — a missing colour, not a broken tree.
 */
export function buildNodeSet(names) {
    return new NodeSet(names.map((name, id) => NodeType.define({ id, name })))
}

/**
 * A CodeMirror parser backed by the wasm module.
 *
 * `createParse` is required to be synchronous, which is why the module is
 * loaded once (see `loadHola`) and handed in.
 */
class HolaParser extends Parser {
    constructor(wasm, nodeSet) {
        super()
        this.wasm = wasm
        this.nodeSet = nodeSet
        this.topID = nodeSet.types[0].id
    }

    /**
     * A copy of this parser whose node types carry `props` — highlighting,
     * folding and indentation are NodeProps, and `Tree.build` reads them off
     * the node set. Mirrors what `LRParser.configure` does upstream; without
     * it `hola()` has no way to attach the props it passes in.
     */
    configure({ props = [] } = {}) {
        const copy = Object.assign(Object.create(HolaParser.prototype), this)
        copy.nodeSet = this.nodeSet.extend(...props)
        return copy
    }

    createParse(input, fragments, ranges) {
        const source = input.read(0, input.length)
        const { nodes } = this.wasm.parse(source)

        // `Tree.build` wants `[type, from, to, extent]` per node, children
        // before their parent — which is the order the wasm module emits.
        const buffer = new Array(nodes.length * 4)

        for (let index = 0; index < nodes.length; index++) {
            const node = nodes[index]
            const at = index * 4

            buffer[at] = node.kind
            buffer[at + 1] = node.from
            buffer[at + 2] = node.to
            buffer[at + 3] = node.extent
        }

        let done = false

        return {
            parsedPos: input.length,
            stopAt() {},
            advance: () => {
                if (done) return null
                done = true

                return Tree.build({
                    buffer,
                    nodeSet: this.nodeSet,
                    topID: this.topID,
                    start: 0,
                    length: input.length,
                })
            },
        }
    }
}

/**
 * Load the module and build the parser for it.
 *
 * @param {string|URL|ArrayBuffer} [wasm] where the module is; by default the
 *   copy this package ships next to its sources.
 */
export async function loadHolaParser(wasm) {
    const module = await loadHolaWasm(wasm ?? new URL('./hola_wasm.wasm', import.meta.url))
    const nodeSet = buildNodeSet(module.names)

    return {
        module,
        nodeSet,
        parser: new HolaParser(module, nodeSet),
    }
}

export { byteToUtf16 }
