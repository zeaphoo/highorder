//! The syntax tree the editor consumes: parser output, as a flat node table.
//!
//! # Why a flat table
//!
//! CodeMirror's `Tree.build` takes exactly this shape — four numbers per node,
//! children before their parent, in pre-order-except-parents-last ("post
//! order"):
//!
//! ```text
//! [type, start, end, extent]         extent = subtree's own array space
//! ```
//!
//! so the WebAssembly boundary can hand over one `u32` blob instead of a
//! serialised tree. Nothing here knows about CodeMirror; this is "the tree as
//! numbers", which also makes it testable natively.
//!
//! # Tokens fill the gaps
//!
//! The parser records the structure — objects, properties, expressions — and
//! deliberately throws away punctuation, because the compiler does not need it.
//! The editor does: `+`, `{{`, `,` and a comment all want their own colour. So
//! the tree is the AST *plus* a leaf for every token the AST does not already
//! cover. That is why a parse error is not fatal here: with no AST the tokens
//! alone still give a highlighter something to work with.

use std::collections::HashSet;
use std::sync::OnceLock;

use hola_compiler::{semantic, FunctionRegistry};
use hola_parser::ast::{
    AstRoot, Expr, ExprKind, LiteralKind, NumberValue, ObjectNode, Properties, PropertyValue,
    PropertyValueKind, Span,
};
use hola_parser::error::SyntaxError;
use hola_parser::parser::Parser;
use hola_parser::tokenizer::{TokenKind, Tokenizer};

/// What a node is.
///
/// The numbers are the contract with `packages/codemirror-hola`: they are the
/// `id` of each lezer `NodeType`, and the names arrive with them
/// ([`NAMES`]) so the two lists cannot drift — the JS side builds its types
/// from this enum rather than repeating it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum NodeKind {
    /// The whole file, spanning all of the text.
    Document = 0,
    /// `Page { ... }` or an anonymous `{ ... }`.
    Object,
    /// The type name of an object: `Page`, `System.String`.
    ObjectName,
    /// One `key: value`.
    Property,
    /// The key of a property, as written (possibly a quoted string).
    PropertyKey,
    /// A list value, `[ ... ]`.
    List,
    /// A `{{ ... }}` block, including its braces.
    Expression,
    /// A string literal.
    String,
    /// A number literal.
    Number,
    /// `true` or `false`.
    Boolean,
    /// `null`.
    Null,
    /// A colour literal.
    Color,
    /// `a + b`, `a * b`, ….
    Binary,
    /// `a && b`, `a || b`.
    Logical,
    /// `!a`, `-a`.
    Unary,
    /// A bare name in an expression.
    Variable,
    /// `f(...)`.
    Call,
    /// `a.b`.
    Get,
    /// `a?.b`.
    OptionalGet,
    /// `( ... )`.
    Grouping,
    /// `[a, b]` inside an expression.
    ExprList,
    /// `a[i]`.
    Index,
    /// `a[1:2]`.
    Slice,
    /// `a ? b : c`.
    Conditional,
    /// `a ?? b`.
    Coalesce,
    /// `a is int`.
    Is,
    /// `a as int`.
    As,
    /// The type name of an `is`/`as`, e.g. the `int`.
    TypeName,
    /// A `//` or `/* */` comment.
    Comment,
    /// An operator which is not part of a larger construct, e.g. `in`.
    Operator,
    /// Braces, brackets, commas, colons.
    Punctuation,
    /// A token the lexer refused.
    Unknown,
}

/// Every node kind, by id. The JS side reads this to build its node types.
pub const NAMES: &[&str] = &[
    "Document",
    "Object",
    "ObjectName",
    "Property",
    "PropertyKey",
    "List",
    "Expression",
    "String",
    "Number",
    "Boolean",
    "Null",
    "Color",
    "Binary",
    "Logical",
    "Unary",
    "Variable",
    "Call",
    "Get",
    "OptionalGet",
    "Grouping",
    "ExprList",
    "Index",
    "Slice",
    "Conditional",
    "Coalesce",
    "Is",
    "As",
    "TypeName",
    "Comment",
    "Operator",
    "Punctuation",
    "Unknown",
];

/// A problem in the source, with the range it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub start: u32,
    pub end: u32,
    pub message: String,
}

/// One node of the tree, before it is flattened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub start: u32,
    pub end: u32,
    pub children: Vec<Node>,
}

impl Node {
    fn new(kind: NodeKind, span: Span) -> Self {
        Self {
            kind,
            start: span.start.0,
            end: span.end.0,
            children: Vec::new(),
        }
    }

    fn contains(&self, node: &Node) -> bool {
        self.start <= node.start && node.end <= self.end
    }
}

/// A parsed file: the tree and whatever went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseOutput {
    pub nodes: Node,
    pub diagnostics: Vec<Diagnostic>,
}

/// Parse `source` into a tree the editor can use.
///
/// A parse error does not lose the tree: the tokens still describe the text, so
/// a file half-written in the editor keeps its colours. The error is reported
/// alongside, for the squiggle.
pub fn parse(source: &str) -> ParseOutput {
    let mut diagnostics = Vec::new();

    let ast = match Parser::new(source).parse() {
        Ok(ast) => ast,
        Err(error) => {
            diagnostics.push(diagnostic(&error));

            // Already made of tokens, so there is nothing to fill in.
            return ParseOutput {
                nodes: token_tree(source),
                diagnostics,
            };
        }
    };

    let mut root = ast_node(source, &ast);

    for error in semantic::check(&ast, semantic_registry()) {
        if let Some(span) = error.span {
            diagnostics.push(Diagnostic {
                start: span.start.0,
                end: span.end.0,
                message: error.message,
            });
        }
    }

    // The AST is a syntax tree, not a token stream: what it does not cover is
    // filled in from the tokens so operators, braces and comments have a node.
    let covered = covered_spans(&root);
    let mut leaves = Vec::new();

    for token in Tokenizer::new(source) {
        if token.kind == TokenKind::LineBreak {
            continue;
        }

        if covered.contains(&(token.span.start.0, token.span.end.0)) {
            continue;
        }

        let Some(kind) = token_kind(token.kind) else {
            continue;
        };

        let node = Node::new(kind, token.span);

        // A zero-length node would be a tree entry covering no text.
        if node.start == node.end {
            continue;
        }

        leaves.push(node);
    }

    leaves.sort_by_key(|node| (node.start, node.end));

    for leaf in leaves {
        insert(&mut root, leaf);
    }

    sort_children(&mut root);

    ParseOutput {
        nodes: root,
        diagnostics,
    }
}

fn diagnostic(error: &SyntaxError) -> Diagnostic {
    Diagnostic {
        start: error.span.start.0,
        end: error.span.end.0,
        message: error.message.clone(),
    }
}

/// The installed names, built once per wasm instance.
///
/// This is the registry table, not the host installer: the table and the
/// installed set are asserted equal by `highorder_core::functions`, and the
/// editor must not link the console/network hosts just to lint a call.
fn semantic_registry() -> &'static FunctionRegistry {
    static REGISTRY: OnceLock<FunctionRegistry> = OnceLock::new();

    REGISTRY.get_or_init(|| {
        FunctionRegistry::new().allow_all(hola_bytecode::registry::implemented_callables())
    })
}

/// A tree made of tokens only, for a file which does not parse.
fn token_tree(source: &str) -> Node {
    let mut root = Node {
        kind: NodeKind::Document,
        start: 0,
        end: source.len() as u32,
        children: Vec::new(),
    };

    for token in Tokenizer::new(source) {
        if token.kind == TokenKind::LineBreak {
            continue;
        }

        let Some(kind) = fallback_token_kind(token.kind) else {
            continue;
        };

        let node = Node::new(kind, token.span);

        if node.start < node.end {
            root.children.push(node);
        }
    }

    root
}

fn ast_node(source: &str, ast: &AstRoot) -> Node {
    let mut root = Node {
        kind: NodeKind::Document,
        start: 0,
        // The whole text, not just the last object: the editor's tree has to
        // cover the document or CodeMirror pads it itself.
        end: source.len() as u32,
        children: ast.objects.iter().map(object_node).collect(),
    };

    sort_children(&mut root);
    root
}

fn object_node(object: &ObjectNode) -> Node {
    let mut node = Node::new(NodeKind::Object, object.span);

    if let Some(span) = object.name_span {
        node.children.push(Node::new(NodeKind::ObjectName, span));
    }

    properties_node(&object.properties, &mut node.children);

    for child in &object.children {
        node.children.push(object_node(child));
    }

    sort_children(&mut node);
    node
}

fn properties_node(properties: &Properties, out: &mut Vec<Node>) {
    for property in properties.iter() {
        let mut node = Node::new(NodeKind::Property, property.span);
        node.children
            .push(Node::new(NodeKind::PropertyKey, property.key_span));
        node.children.push(value_node(&property.value));
        sort_children(&mut node);

        out.push(node);
    }
}

fn value_node(value: &PropertyValue) -> Node {
    match &value.kind {
        PropertyValueKind::Literal(literal) => literal_node(literal, value.span),
        PropertyValueKind::List(items) => {
            let mut node = Node::new(NodeKind::List, value.span);

            for item in items {
                node.children.push(value_node(item));
            }

            sort_children(&mut node);
            node
        }
        PropertyValueKind::Object(object) => object_node(object),
        PropertyValueKind::Expression(expression) => {
            let mut node = Node::new(NodeKind::Expression, value.span);
            node.children.push(expr_node(expression));
            sort_children(&mut node);

            node
        }
    }
}

fn literal_node(literal: &LiteralKind, span: Span) -> Node {
    let kind = match literal {
        LiteralKind::String(_) => NodeKind::String,
        LiteralKind::Number(
            NumberValue::Int(_)
            | NumberValue::BigInt(_)
            | NumberValue::Decimal(_)
            | NumberValue::Float(_),
        ) => NodeKind::Number,
        LiteralKind::Bool(_) => NodeKind::Boolean,
        LiteralKind::Null => NodeKind::Null,
        LiteralKind::Color(_) => NodeKind::Color,
    };

    Node::new(kind, span)
}

fn expr_node(expression: &Expr) -> Node {
    let kind = match &expression.kind {
        ExprKind::Binary(..) => NodeKind::Binary,
        ExprKind::Logical(..) => NodeKind::Logical,
        ExprKind::Unary(..) => NodeKind::Unary,
        ExprKind::Variable(_) => NodeKind::Variable,
        ExprKind::Call(..) => NodeKind::Call,
        ExprKind::Get(..) => NodeKind::Get,
        ExprKind::OptionalGet(..) => NodeKind::OptionalGet,
        ExprKind::Literal(literal) => return literal_node(literal, expression.span),
        ExprKind::Grouping(_) => NodeKind::Grouping,
        ExprKind::List(_) => NodeKind::ExprList,
        ExprKind::ListGet(..) => NodeKind::Index,
        ExprKind::Slice(..) => NodeKind::Slice,
        ExprKind::Conditional(..) => NodeKind::Conditional,
        ExprKind::Coalesce(..) => NodeKind::Coalesce,
        ExprKind::Is(..) => NodeKind::Is,
        ExprKind::As(..) => NodeKind::As,
    };

    let mut node = Node::new(kind, expression.span);

    match &expression.kind {
        ExprKind::Binary(left, _, right)
        | ExprKind::Logical(left, _, right)
        | ExprKind::Coalesce(left, right) => {
            node.children.push(expr_node(left));
            node.children.push(expr_node(right));
        }
        ExprKind::Unary(_, operand) => node.children.push(expr_node(operand)),
        ExprKind::Grouping(inner) => node.children.push(expr_node(inner)),
        ExprKind::Call(callee, args) => {
            node.children.push(expr_node(callee));
            node.children.extend(args.iter().map(expr_node));
        }
        ExprKind::Get(base, _) | ExprKind::OptionalGet(base, _) => {
            node.children.push(expr_node(base))
        }
        ExprKind::List(items) => node.children.extend(items.iter().map(expr_node)),
        ExprKind::ListGet(target, index) => {
            node.children.push(expr_node(target));
            node.children.push(expr_node(index));
        }
        ExprKind::Slice(target, start, end) => {
            node.children.push(expr_node(target));

            if let Some(start) = start {
                node.children.push(expr_node(start));
            }

            if let Some(end) = end {
                node.children.push(expr_node(end));
            }
        }
        ExprKind::Conditional(condition, then, other) => {
            node.children.push(expr_node(condition));
            node.children.push(expr_node(then));
            node.children.push(expr_node(other));
        }
        ExprKind::Is(value, name) | ExprKind::As(value, name) => {
            node.children.push(expr_node(value));

            // The AST keeps the type name as a string, not as a node with a
            // span: it is always the expression's last token, so its range is
            // the tail of the expression. (The parser rejects trailing tokens,
            // which is what makes that exact.)
            let end = expression.span.end.0;
            let start = end - name.len() as u32;

            node.children.push(Node {
                kind: NodeKind::TypeName,
                start,
                end,
                children: Vec::new(),
            });
        }
        ExprKind::Variable(_) | ExprKind::Literal(_) => {}
    }

    sort_children(&mut node);
    node
}

/// The token kind a leaf should be, or `None` when the AST owns it.
fn token_kind(kind: TokenKind) -> Option<NodeKind> {
    Some(match kind {
        // Structure is the AST's job: an identifier in document position is an
        // object name or a property key, and both already have a node.
        TokenKind::Identifier | TokenKind::PropertyName => return None,
        // A literal is covered by the value node the parser built.
        TokenKind::StringLiteral
        | TokenKind::NumberLiteral
        | TokenKind::BoolLiteral
        | TokenKind::NullLiteral
        | TokenKind::ColorLiteral => return None,
        TokenKind::LineBreak => return None,

        TokenKind::Eof => return None,
        TokenKind::Comment => NodeKind::Comment,
        TokenKind::In => NodeKind::Operator,
        TokenKind::Unknown => NodeKind::Unknown,
        // `is` / `as` are operators; the type name after them is a leaf the
        // AST adds, like a variable.
        TokenKind::Is | TokenKind::As => NodeKind::Operator,

        TokenKind::Plus
        | TokenKind::Minus
        | TokenKind::Star
        | TokenKind::StarStar
        | TokenKind::Slash
        | TokenKind::Percent
        | TokenKind::Question
        | TokenKind::QuestionDot
        | TokenKind::Dot
        | TokenKind::Bang
        | TokenKind::Equal
        | TokenKind::EqualEqual
        | TokenKind::BangEqual
        | TokenKind::Greater
        | TokenKind::GreaterEqual
        | TokenKind::Less
        | TokenKind::LessEqual
        | TokenKind::AndAnd
        | TokenKind::OrOr => NodeKind::Operator,

        TokenKind::LBrace
        | TokenKind::RBrace
        | TokenKind::LBraceLBrace
        | TokenKind::RBraceRBrace
        | TokenKind::LBracket
        | TokenKind::RBracket
        | TokenKind::LParen
        | TokenKind::RParen
        | TokenKind::Colon
        | TokenKind::Comma => NodeKind::Punctuation,
    })
}

/// The token kind for a tree built without an AST.
///
/// The lexer already distinguishes a lower-case word in document position (a
/// property key) from an upper-case one (a type name), so its classification is
/// exactly what a highlighter wants when there is no structure to ask.
fn fallback_token_kind(kind: TokenKind) -> Option<NodeKind> {
    Some(match kind {
        TokenKind::Identifier => NodeKind::ObjectName,
        TokenKind::PropertyName => NodeKind::PropertyKey,
        TokenKind::StringLiteral => NodeKind::String,
        TokenKind::NumberLiteral => NodeKind::Number,
        TokenKind::BoolLiteral => NodeKind::Boolean,
        TokenKind::NullLiteral => NodeKind::Null,
        TokenKind::ColorLiteral => NodeKind::Color,
        other => return token_kind(other),
    })
}

/// The spans the AST already covers, so their tokens are not added twice.
fn covered_spans(root: &Node) -> HashSet<(u32, u32)> {
    let mut spans = HashSet::new();
    collect_leaves(root, &mut spans);
    spans
}

fn collect_leaves(node: &Node, out: &mut HashSet<(u32, u32)>) {
    match node.kind {
        NodeKind::ObjectName
        | NodeKind::PropertyKey
        | NodeKind::String
        | NodeKind::Number
        | NodeKind::Boolean
        | NodeKind::Null
        | NodeKind::Color
        | NodeKind::Variable
        | NodeKind::TypeName => {
            out.insert((node.start, node.end));
        }
        _ => {}
    }

    for child in &node.children {
        collect_leaves(child, out);
    }
}

/// Put `leaf` in the deepest node which contains it.
fn insert(root: &mut Node, leaf: Node) {
    let mut node = root;

    loop {
        // A child which strictly contains the leaf is a better home; a child
        // with the same span would recurse for ever.
        let next = node.children.iter().position(|child| {
            child.contains(&leaf) && (child.start, child.end) != (leaf.start, leaf.end)
        });

        match next {
            Some(index) => node = &mut node.children[index],
            None => break,
        }
    }

    node.children.push(leaf);
}

fn sort_children(node: &mut Node) {
    node.children.sort_by_key(|child| (child.start, child.end));

    for child in &mut node.children {
        sort_children(child);
    }
}

/// Flatten a tree into the array `Tree.build` expects.
///
/// Four numbers per node, children first: `[type, start, end, extent]`, where
/// `extent` is the space the node's subtree takes (itself plus descendants,
/// times four).
pub fn flatten(root: &Node) -> Vec<u32> {
    let mut buffer = Vec::new();
    write_node(root, &mut buffer);
    buffer
}

fn write_node(node: &Node, buffer: &mut Vec<u32>) -> usize {
    let before = buffer.len();

    for child in &node.children {
        write_node(child, buffer);
    }

    let extent = buffer.len() - before + 4;

    buffer.push(node.kind as u32);
    buffer.push(node.start);
    buffer.push(node.end);
    buffer.push(extent as u32);

    extent
}

/// Encode a parse for the JavaScript side.
///
/// ```text
/// [u32 total_len][u32 node_count][u32 diagnostic_count][u32 message_bytes]
/// [node_count * 4 u32]   type, start, end, extent
/// [diagnostic_count * 3 u32]   start, end, offset into the message bytes
/// [message bytes]   UTF-8, back to back
/// ```
pub fn encode(output: &ParseOutput) -> Vec<u8> {
    let nodes = flatten(&output.nodes);

    let mut messages = Vec::new();
    let mut offsets = Vec::new();

    for diagnostic in &output.diagnostics {
        offsets.push(messages.len() as u32);
        messages.extend_from_slice(diagnostic.message.as_bytes());
    }

    let total = 16 + nodes.len() * 4 + output.diagnostics.len() * 12 + messages.len();
    let mut blob = Vec::with_capacity(total);

    for value in [
        total as u32,
        (nodes.len() / 4) as u32,
        output.diagnostics.len() as u32,
        messages.len() as u32,
    ] {
        blob.extend_from_slice(&value.to_le_bytes());
    }

    for value in &nodes {
        blob.extend_from_slice(&value.to_le_bytes());
    }

    for (index, diagnostic) in output.diagnostics.iter().enumerate() {
        for value in [diagnostic.start, diagnostic.end, offsets[index]] {
            blob.extend_from_slice(&value.to_le_bytes());
        }
    }

    blob.extend_from_slice(&messages);
    blob
}

/// Every token kind, for a test which pins that the mapping has no gaps.
#[cfg(test)]
fn all_token_kinds() -> Vec<TokenKind> {
    vec![
        TokenKind::Identifier,
        TokenKind::PropertyName,
        TokenKind::StringLiteral,
        TokenKind::NumberLiteral,
        TokenKind::ColorLiteral,
        TokenKind::BoolLiteral,
        TokenKind::NullLiteral,
        TokenKind::LineBreak,
        TokenKind::Comment,
        TokenKind::LBracket,
        TokenKind::RBracket,
        TokenKind::LBrace,
        TokenKind::RBrace,
        TokenKind::LBraceLBrace,
        TokenKind::RBraceRBrace,
        TokenKind::LParen,
        TokenKind::RParen,
        TokenKind::Colon,
        TokenKind::Comma,
        TokenKind::Dot,
        TokenKind::Plus,
        TokenKind::Minus,
        TokenKind::Star,
        TokenKind::StarStar,
        TokenKind::Slash,
        TokenKind::Percent,
        TokenKind::Bang,
        TokenKind::Equal,
        TokenKind::EqualEqual,
        TokenKind::BangEqual,
        TokenKind::Greater,
        TokenKind::GreaterEqual,
        TokenKind::Less,
        TokenKind::LessEqual,
        TokenKind::AndAnd,
        TokenKind::OrOr,
        TokenKind::Question,
        TokenKind::QuestionDot,
        TokenKind::In,
        TokenKind::Unknown,
        TokenKind::Eof,
        TokenKind::Is,
        TokenKind::As,
    ]
}

/// Tokens which are not an `#[non_exhaustive]` risk: adding one to the tokenizer
/// makes this test fail, which is the point.
#[cfg(test)]
mod tests {
    use super::*;

    fn names(kind: NodeKind) -> &'static str {
        NAMES[kind as usize]
    }

    #[test]
    fn names_are_indexed_by_kind() {
        assert_eq!(names(NodeKind::Document), "Document");
        assert_eq!(names(NodeKind::Unknown), "Unknown");
        assert_eq!(NAMES.len(), NodeKind::Unknown as usize + 1);
    }

    #[test]
    fn every_token_kind_maps_to_something() {
        assert_eq!(all_token_kinds().len(), 43);
        assert_eq!(token_kind(TokenKind::LineBreak), None);
        assert_eq!(token_kind(TokenKind::Plus), Some(NodeKind::Operator));
        assert_eq!(token_kind(TokenKind::LBrace), Some(NodeKind::Punctuation));
    }

    /// Every node sits inside its parent, and the top node is the whole text.
    fn check(node: &Node, source_len: u32, parent: Option<(NodeKind, u32, u32)>) {
        if let Some((kind, start, end)) = parent {
            assert!(
                start <= node.start && node.end <= end,
                "{} {}..{} is not inside {} {start}..{end}",
                names(node.kind),
                node.start,
                node.end,
                names(kind)
            );
        }

        if node.kind == NodeKind::Document {
            assert_eq!(node.start, 0);
            assert_eq!(node.end, source_len);
        }

        for child in &node.children {
            check(child, source_len, Some((node.kind, node.start, node.end)));
        }

        // Children are in source order, which is what a tree walk assumes.
        for pair in node.children.windows(2) {
            assert!(
                (pair[0].start, pair[0].end) <= (pair[1].start, pair[1].end),
                "children of {} are out of order",
                names(node.kind)
            );
        }
    }

    fn kinds(node: &Node, out: &mut Vec<(NodeKind, u32, u32)>) {
        out.push((node.kind, node.start, node.end));

        for child in &node.children {
            kinds(child, out);
        }
    }

    fn all_kinds(root: &Node) -> Vec<(NodeKind, u32, u32)> {
        let mut out = Vec::new();
        kinds(root, &mut out);
        out
    }

    const SAMPLE: &str = r#"
Program {
    name: "demo"
    locals: {
        list: [1, 2, , 3]
        calc: {{ len(locals.list) + 2 ** 3 }}
        title: "héllo"
        user: { name: "a" }
    }
    ConsoleOut { text: {{ locals.title[1:3] }} }
}
"#;

    #[test]
    fn the_tree_covers_the_text_and_nests() {
        let output = parse(SAMPLE);

        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        check(&output.nodes, SAMPLE.len() as u32, None);
    }

    #[test]
    fn the_tree_has_a_node_for_operators_and_punctuation() {
        let output = parse(SAMPLE);
        let kinds = all_kinds(&output.nodes);

        for wanted in [
            NodeKind::Object,
            NodeKind::ObjectName,
            NodeKind::Property,
            NodeKind::PropertyKey,
            NodeKind::List,
            NodeKind::Expression,
            NodeKind::Call,
            NodeKind::Get,
            NodeKind::Binary,
            NodeKind::Number,
            NodeKind::String,
            NodeKind::Operator,
            NodeKind::Punctuation,
        ] {
            assert!(
                kinds.iter().any(|(kind, ..)| *kind == wanted),
                "no {} node in the tree",
                names(wanted)
            );
        }
    }

    #[test]
    fn a_string_slice_points_at_the_text_it_came_from() {
        let output = parse(SAMPLE);
        let kinds = all_kinds(&output.nodes);

        // The `[1:3]` slice, which is what the editor colours as a slice.
        let slice = kinds
            .iter()
            .find(|(kind, ..)| *kind == NodeKind::Slice)
            .expect("a slice node");

        assert_eq!(
            &SAMPLE[slice.1 as usize..slice.2 as usize],
            "locals.title[1:3]"
        );
    }

    #[test]
    fn a_broken_file_still_produces_a_tree_and_a_diagnostic() {
        let source = "Program {\n    a: 1e3\n}\n";
        let output = parse(source);

        assert_eq!(output.diagnostics.len(), 1);
        assert_eq!(
            output.diagnostics[0].message,
            "Unexpected token Unknown `1e3` as a value."
        );

        let kinds = all_kinds(&output.nodes);
        assert!(
            kinds.iter().any(|(kind, ..)| *kind == NodeKind::ObjectName),
            "the tokens still describe the text"
        );
        check(&output.nodes, source.len() as u32, None);
    }

    #[test]
    fn an_unknown_call_is_reported_as_a_semantic_diagnostic() {
        let source = "Program { a: {{ fn.nope(1) }} }\n";
        let output = parse(source);

        assert_eq!(output.diagnostics.len(), 1, "{:?}", output.diagnostics);
        assert!(output.diagnostics[0]
            .message
            .contains("no function named `fn.nope`"));

        let diagnostic = &output.diagnostics[0];
        assert_eq!(
            &source[diagnostic.start as usize..diagnostic.end as usize],
            "fn.nope(1)"
        );
    }

    #[test]
    fn is_and_as_carry_their_type_name() {
        // The type name is a leaf: it is what the editor colours as a type.
        let source = "Program { a: {{ 1 is int }} b: {{ 2 as float }} }\n";
        let output = parse(source);
        let kinds = all_kinds(&output.nodes);

        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);

        let type_name = kinds
            .iter()
            .find(|(kind, ..)| *kind == NodeKind::TypeName)
            .expect("a type name node");

        assert_eq!(&source[type_name.1 as usize..type_name.2 as usize], "int");
        assert!(kinds.iter().any(|(kind, ..)| *kind == NodeKind::Is));
        assert!(kinds.iter().any(|(kind, ..)| *kind == NodeKind::As));
    }

    #[test]
    fn flattening_puts_children_first_and_sizes_them() {
        // The shape CodeMirror's `Tree.build` reads.
        let leaf_a = Node {
            kind: NodeKind::Number,
            start: 0,
            end: 1,
            children: Vec::new(),
        };
        let leaf_b = Node {
            kind: NodeKind::Number,
            start: 2,
            end: 4,
            children: Vec::new(),
        };
        let parent = Node {
            kind: NodeKind::List,
            start: 0,
            end: 5,
            children: vec![leaf_a, leaf_b],
        };

        assert_eq!(
            flatten(&parent),
            vec![
                NodeKind::Number as u32,
                0,
                1,
                4,
                NodeKind::Number as u32,
                2,
                4,
                4,
                NodeKind::List as u32,
                0,
                5,
                12,
            ]
        );
    }

    #[test]
    fn encoding_carries_nodes_diagnostics_and_messages() {
        let source = "Program {\n    a: 1e3\n}\n";
        let blob = encode(&parse(source));

        let read = |at: usize| {
            let bytes: [u8; 4] = blob[at..at + 4].try_into().expect("four bytes");
            u32::from_le_bytes(bytes) as usize
        };

        assert_eq!(read(0), blob.len(), "total length");

        let nodes = read(4);
        let diagnostics = read(8);
        let message_bytes = read(12);

        assert!(nodes > 0);
        assert_eq!(diagnostics, 1);
        assert!(message_bytes > 0);
        assert_eq!(
            blob.len(),
            16 + nodes * 16 + diagnostics * 12 + message_bytes
        );

        // The diagnostic's message offset points into the pool at the end.
        let pool = 16 + nodes * 16 + diagnostics * 12;
        let offset = read(16 + nodes * 16 + 8);
        let message = std::str::from_utf8(&blob[pool + offset..]).expect("utf-8");

        assert_eq!(message, "Unexpected token Unknown `1e3` as a value.");
    }

    #[test]
    fn spans_are_bytes_not_characters() {
        // `héllo` is 5 characters and 6 bytes; the editor converts, and this
        // pins which one it is converting from.
        let source = "Program { t: \"héllo\" }\n";
        let output = parse(source);
        let kinds = all_kinds(&output.nodes);

        let string = kinds
            .iter()
            .find(|(kind, ..)| *kind == NodeKind::String)
            .expect("a string node");

        // Two quotes plus five characters, one of which is two bytes.
        assert_eq!(string.2 - string.1, 8);
        assert_eq!(
            &source[string.1 as usize..string.2 as usize],
            "\"héllo\"",
            "the span slices the source in bytes"
        );
        assert_eq!(string.2 as usize, source.len() - 3);
    }

    #[test]
    fn the_syntax_corpus_produces_a_tree() {
        // The same corpus the parser is checked against, so the editor's tree
        // builder cannot silently stop handling a construct the language
        // accepts. Syntax-only cases may carry semantic diagnostics (for
        // example `Child { }` as a command name); those do not make the tree
        // invalid, and the parser's own tests pin syntax errors.
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../hola_parser/tests/syntax/accept");

        let mut checked = 0;

        for entry in std::fs::read_dir(&directory).expect("the corpus should exist") {
            let path = entry.expect("a directory entry").path();

            if path.extension().is_none_or(|extension| extension != "hola") {
                continue;
            }

            let source = std::fs::read_to_string(&path).expect("a readable case");
            let output = parse(&source);

            check(&output.nodes, source.len() as u32, None);
            checked += 1;
        }

        assert!(checked >= 10, "only {checked} cases were found");
    }

    #[test]
    fn the_compiler_and_the_editor_report_the_same_semantic_error() {
        let registry =
            FunctionRegistry::new().allow_all(hola_bytecode::registry::implemented_callables());
        let sources = [
            r#"Program { a: {{ fn.nope(1) }} }"#,
            r#"Program { ConsoleOut { nope: 1 text: "x" } }"#,
            "Program { }\nFrobnicator { }",
        ];

        for source in sources {
            let compiled = hola_compiler::compile_source_with(source, &registry)
                .expect_err("the compiler should reject the source");
            let output = parse(source);

            assert_eq!(
                output.diagnostics.len(),
                1,
                "{source}: {:?}",
                output.diagnostics
            );
            assert_eq!(output.diagnostics[0].message, compiled.message);

            let span = compiled.span.expect("compile errors carry a span");
            assert_eq!(output.diagnostics[0].start, span.start.0);
            assert_eq!(output.diagnostics[0].end, span.end.0);
        }
    }

    #[test]
    fn the_semantics_corpus_has_no_semantic_diagnostics() {
        // Runnable language cases are valid inputs, not syntax probes. They are
        // the guard against a closed property list being narrower than the
        // compiler that accepts the same programs.
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../highorder_core/tests/semantics");

        let mut checked = 0;

        for entry in std::fs::read_dir(&directory).expect("the corpus should exist") {
            let path = entry.expect("a directory entry").path();

            if path.extension().is_none_or(|extension| extension != "hola") {
                continue;
            }

            let source = std::fs::read_to_string(&path).expect("a readable case");
            let output = parse(&source);

            assert!(
                output.diagnostics.is_empty(),
                "{}: {:?}",
                path.display(),
                output.diagnostics
            );

            checked += 1;
        }

        assert!(checked >= 10, "only {checked} cases were found");
    }

    #[test]
    fn an_empty_file_is_a_document() {
        let output = parse("");

        assert_eq!(output.nodes.kind, NodeKind::Document);
        assert!(output.nodes.children.is_empty());
        assert!(encode(&output).len() >= 16);
    }
}
