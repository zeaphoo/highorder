// The language: a lezer `Language` over the wasm parser.
//
// `LRLanguage` is CodeMirror's wrapper for "a parser plus its language data";
// it takes any `Parser`, not only a generated LR one, which is what lets the
// tree come from the Rust parser.

import { NodeProp } from '@lezer/common'
import {
    LRLanguage,
    LanguageSupport,
    continuedIndent,
    foldInside,
    foldNodeProp,
    indentNodeProp,
} from '@codemirror/language'

import { holaHighlighting } from './highlight.js'
import { loadHolaParser } from './parser.js'

/**
 * The props a trees needs attached to its node types: colour, indentation,
 * folding and bracket matching, all keyed by the names the wasm module reports.
 */
const props = [
    holaHighlighting,
    indentNodeProp.add({
        Object: continuedIndent({ except: /^\s*\}/ }),
        List: continuedIndent({ except: /^\s*\]/ }),
        ExprList: continuedIndent({ except: /^\s*\]/ }),
    }),
    foldNodeProp.add({ 'Object List ExprList': foldInside }),
    NodeProp.openedBy.add({ Object: '{', List: '[', ExprList: '[' }),
    NodeProp.closedBy.add({ Object: '}', List: ']', ExprList: ']' }),
]

/**
 * Load the language for the editor.
 *
 * Async because the parser is WebAssembly: the module has to be fetched and
 * instantiated before a `EditorState` can be built with it.
 *
 * @param {string|URL|ArrayBuffer} [wasm] where the module is
 */
export async function hola(wasm) {
    const { parser, nodeSet, module } = await loadHolaParser(wasm)

    const language = LRLanguage.define({
        name: 'hola',
        parser: parser.configure({ props }),
        languageData: {
            commentTokens: { line: '//' },
            closeBrackets: { brackets: ['[', '{', '(', '"', "'"] },
            indentOnInput: /^\s*[\}\]]$/,
            autocomplete: completions(nodeSet),
        },
    })

    return {
        support: new LanguageSupport(language),
        language,
        module,
    }
}

/**
 * The completion source.
 *
 * Only the keys that come from the language itself — `fn.*` and the few names
 * the parser knows — because everything else is a host object, and a stale list
 * of object names is worse than no list.
 */
function completions(nodeSet) {
    void nodeSet // the tree is available when a context-sensitive source is worth writing

    const functions = [
        'len',
        'str',
        'int',
        'float',
        'bool',
        'abs',
        'is_empty',
        'join',
        'clamp',
        'round_to',
        'coalesce',
    ]

    return [
        {
            label: 'locals',
            type: 'variable',
            info: 'The program’s local values.',
        },
        ...functions.map((name) => ({
            label: name,
            type: 'function',
            info: `Builtin function \`${name}\`.`,
        })),
    ]
}
