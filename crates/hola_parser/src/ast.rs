//! The syntax tree: what the parser produces and the compiler lowers.
//!
//! # Why every node has a span
//!
//! A span is a byte range in the source. Two things need it and neither can
//! recover it later:
//!
//! - **A diagnostic** which points at a line and a column. Without spans the
//!   best a message can do is name a path (`Program.ConsoleOut.text`), which is
//!   what the compiler did while the tree was positional.
//! - **The editor**, which needs a tree in which every node covers a range of
//!   text, children sit inside their parent and are in source order. A
//!   `HashMap` of properties cannot be walked in source order at all, which is
//!   why [`Properties`] is a list here.
//!
//! Spans are byte offsets, not characters: they are what a Rust `&str` slice
//! and a JavaScript `Text` offset both use.

pub use crate::position::Span;

/// The root of a Hola file.
#[derive(Debug, PartialEq, Clone)]
pub struct AstRoot {
    /// The top-level objects, in source order.
    pub objects: Vec<ObjectNode>,
}

/// An object, `Page { ... }` or an anonymous `{ ... }`.
#[derive(Debug, PartialEq, Clone)]
pub struct ObjectNode {
    /// The input file this object was parsed from (0 for a single source).
    ///
    /// Spans are byte ranges inside one file; multi-file compilation needs the
    /// id so a runtime error can name the right file.
    pub file: u32,
    /// The type name, empty when the object is anonymous.
    pub name: String,
    /// The span of the name, absent when the object is anonymous.
    pub name_span: Option<Span>,
    /// The whole object, from its name to its closing brace.
    pub span: Span,
    pub properties: Properties,
    /// Child objects, in source order.
    pub children: Vec<ObjectNode>,
}

impl ObjectNode {
    /// The span to report a problem about this object's name with.
    pub fn name_span_or_whole(&self) -> Span {
        self.name_span.unwrap_or(self.span)
    }

    /// Assign a source id to this object and every nested object/value.
    pub fn set_file(&mut self, file: u32) {
        self.file = file;

        for property in self.properties.iter_mut() {
            set_value_file(&mut property.value, file);
        }

        for child in &mut self.children {
            child.set_file(file);
        }
    }
}

fn set_value_file(value: &mut PropertyValue, file: u32) {
    match &mut value.kind {
        PropertyValueKind::Object(object) => object.set_file(file),
        PropertyValueKind::List(items) => {
            for item in items {
                set_value_file(item, file);
            }
        }
        _ => {}
    }
}

/// The properties of one object, in source order.
///
/// A list rather than a map: two properties in a different order are the same
/// object to the compiler, but they are not the same text, and the editor has
/// to walk them in the order they were written. Lookup is a linear scan, which
/// is fine for the handful of keys an object holds.
#[derive(Debug, PartialEq, Clone, Default)]
pub struct Properties(Vec<Property>);

impl Properties {
    /// An empty set.
    pub fn new() -> Self {
        Self(Vec::new())
    }

    /// The number of properties.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the object has no properties.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every property, in source order.
    pub fn iter(&self) -> impl Iterator<Item = &Property> {
        self.0.iter()
    }

    /// Every property, mutably.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Property> {
        self.0.iter_mut()
    }

    /// Every key, in source order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|property| property.key.as_str())
    }

    /// The property called `key`.
    pub fn get_property(&self, key: &str) -> Option<&Property> {
        self.0.iter().find(|property| property.key == key)
    }

    /// The value of `key`.
    pub fn get(&self, key: &str) -> Option<&PropertyValue> {
        self.get_property(key).map(|property| &property.value)
    }

    /// Whether `key` is present.
    pub fn contains(&self, key: &str) -> bool {
        self.get_property(key).is_some()
    }

    /// Insert a property, replacing one with the same key in place.
    ///
    /// Replacing in place rather than appending keeps the position of the first
    /// occurrence, so a later duplicate does not move the property to the end
    /// of the object. The parser rejects duplicates before it gets here; this
    /// rule only matters to a tree built by hand.
    pub fn insert(&mut self, property: Property) -> Option<Property> {
        match self
            .0
            .iter_mut()
            .find(|existing| existing.key == property.key)
        {
            Some(existing) => Some(std::mem::replace(existing, property)),
            None => {
                self.0.push(property);
                None
            }
        }
    }

    /// Insert a property built from its parts, replacing one with the same key.
    pub fn insert_at(&mut self, key: impl Into<String>, key_span: Span, value: PropertyValue) {
        let key = key.into();

        self.insert(Property {
            span: Span::union_span(key_span, value.span),
            key,
            key_span,
            value,
        });
    }
}

impl<'a> IntoIterator for &'a Properties {
    type Item = &'a Property;
    type IntoIter = std::slice::Iter<'a, Property>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl FromIterator<Property> for Properties {
    fn from_iter<I: IntoIterator<Item = Property>>(iter: I) -> Self {
        let mut properties = Self::new();

        for property in iter {
            properties.insert(property);
        }

        properties
    }
}

/// One `key: value` pair.
#[derive(Debug, PartialEq, Clone)]
pub struct Property {
    pub key: String,
    /// The key as written, which may be a quoted string.
    pub key_span: Span,
    pub value: PropertyValue,
    /// From the start of the key to the end of the value.
    pub span: Span,
}

/// A value in a property position.
#[derive(Debug, PartialEq, Clone)]
pub struct PropertyValue {
    pub kind: PropertyValueKind,
    /// The value itself, without the key or the separating colon.
    pub span: Span,
}

impl PropertyValue {
    /// Construct a value from its parts.
    pub fn new(kind: PropertyValueKind, span: Span) -> Self {
        Self { kind, span }
    }
}

/// What a property value is.
#[derive(Debug, PartialEq, Clone)]
pub enum PropertyValueKind {
    /// A literal, including a signed number and a colour.
    Literal(LiteralKind),
    /// A list, whose items are values.
    List(Vec<PropertyValue>),
    /// A nested object; anonymous when it has no name.
    Object(ObjectNode),
    /// `{{ ... }}`.
    Expression(Expr),
}

/// The literal kinds the lexer knows.
#[derive(Debug, PartialEq, Clone)]
pub enum LiteralKind {
    String(String),
    Number(NumberValue),
    Bool(bool),
    Null,
    /// A colour literal, carried as its text until the language has a colour
    /// type.
    Color(String),
}

/// A number, keeping the distinction the source made.
///
/// A fraction (`12.50`) is a `decimal`, not a `float`: `docs/hola/types.md`
/// §9.2 decision 2. `Float` remains for values a host or a test constructs
/// directly; there is no float literal.
#[derive(Debug, PartialEq, Clone)]
pub enum NumberValue {
    Int(i64),
    BigInt(String),
    Decimal(String),
    Float(f64),
}

/// An expression inside `{{ ... }}`.
#[derive(Debug, PartialEq, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    /// The whole expression, from its first token to its last.
    pub span: Span,
}

impl Expr {
    /// Construct an expression from its parts.
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Self { kind, span }
    }

    /// A binary operation from its operands, which supplies the span.
    pub fn binary(left: Expr, operator: BinaryOperator, right: Expr) -> Self {
        let span = Span::union_span(left.span, right.span);

        Self::new(
            ExprKind::Binary(Box::new(left), operator, Box::new(right)),
            span,
        )
    }

    /// The span of a run of expressions, from the first to the last.
    pub fn span_of(expressions: &[Expr]) -> Option<Span> {
        let first = expressions.first()?;
        let last = expressions.last()?;

        Some(Span::union_span(first.span, last.span))
    }
}

/// What an expression is.
#[derive(Debug, PartialEq, Clone)]
pub enum ExprKind {
    Binary(Box<Expr>, BinaryOperator, Box<Expr>),
    Logical(Box<Expr>, LogicalOperator, Box<Expr>),
    Unary(UnaryOperator, Box<Expr>),
    Variable(String),
    /// `name(args)`, where the name may be dotted (`fn.len`).
    Call(Box<Expr>, Vec<Expr>),
    /// `base.field`.
    Get(Box<Expr>, String),
    /// `base?.field`, which is `null` when `base` is.
    OptionalGet(Box<Expr>, String),
    Literal(LiteralKind),
    /// `( inner )`.
    Grouping(Box<Expr>),
    /// `[a, b]`.
    List(Vec<Expr>),
    /// `base[index]`.
    ListGet(Box<Expr>, Box<Expr>),
    /// `base[start:end]`; either bound may be missing.
    Slice(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
    /// `condition ? then : other`.
    Conditional(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `left ?? right`, which is `left` unless it is `null`.
    Coalesce(Box<Expr>, Box<Expr>),
    /// `value is int` — whether `value` is of the named type.
    ///
    /// The right-hand side is a *type name*, not an expression: `int` is not a
    /// variable, and writing one has to reach the runtime as the string it is.
    Is(Box<Expr>, String),
    /// `value as int` — a conversion, which fails rather than answering `null`.
    As(Box<Expr>, String),
}

#[derive(Debug, PartialEq, Copy, Clone)]
pub enum BinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Power,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    In,
}

#[derive(Debug, PartialEq, Copy, Clone)]
pub enum UnaryOperator {
    Not,
    Negate,
}

#[derive(Debug, PartialEq, Copy, Clone)]
pub enum LogicalOperator {
    And,
    Or,
}
