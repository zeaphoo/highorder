// Highlighting: node name → lezer style tag.
//
// The names come from `crates/hola_wasm/src/tree.rs` (`NodeKind`), so a kind
// added on the Rust side gets highlighting by adding a line here. A kind
// without a line is simply unstyled, which is a missing colour and not a broken
// tree.

import { styleTags, tags as t } from '@lezer/highlight'

export const holaHighlighting = styleTags({
    ObjectName: t.className,
    PropertyKey: t.propertyName,
    String: t.string,
    Number: t.number,
    Boolean: t.bool,
    Null: t.null,
    Color: t.color,
    Comment: t.lineComment,
    Operator: t.operator,
    Punctuation: t.punctuation,
    Variable: t.variableName,
    Call: t.function(t.variableName),
    Get: t.derefOperator,
    OptionalGet: t.derefOperator,
    Is: t.operator,
    As: t.operator,
    TypeName: t.typeName,
    Index: t.squareBracket,
    Slice: t.squareBracket,
    Unknown: t.invalid,
})
