// Diagnostics: the same parse the highlighter uses, reported as squiggles.
//
// This is the one thing a lezer grammar could never do. A grammar knows whether
// text is well formed; it cannot know that `fn.nope` is not a function or that
// `1e3` is not a number. The wasm module is the compiler's own front end, so
// what the editor underlines is what `highorder run` would reject.

import { linter } from '@codemirror/lint'

/**
 * A lint source over the wasm module.
 *
 * @param {{parse: (source: string) => {diagnostics: {from: number, to: number, message: string}[]}}} wasm
 */
export function holaLinter(wasm) {
    return linter(
        (view) => {
            const source = view.state.doc.toString()

            // Cheap enough to do on every lint pass: the module is the same one
            // the tree came from, and a file of a few hundred lines parses in
            // well under a millisecond.
            return wasm.parse(source).diagnostics.map(({ from, to, message }) => ({
                from,
                to,
                severity: 'error',
                message,
            }))
        },
        // The editor is for writing, not for shouting: wait for a pause.
        { delay: 400 },
    )
}
