//! A compiled unit: instruction stream plus the tables instructions index.
//!
//! This is HOLA's counterpart of rune's `runtime/unit.rs`, and it replaces the
//! old `module.rs` (which was just `constants + instructions`). Everything an
//! [`Inst`] refers to by name or slot lives here:
//!
//! | table | referred to by |
//! |---|---|
//! | `functions` | `Kind::Call` / `Kind::LoadFn` / `Kind::Closure` (by [`Hash`]) |
//! | `entries` | `Vm::execute(name)` — HOLA's `Program.name` |
//! | `static_strings` | `Kind::String` / `Kind::Format` (by slot) |
//! | `static_object_keys` | `Kind::Object*` / `Kind::MatchObject` (by slot) |
//! | `constants` | `Kind::Constant` (by content [`Hash`]) |
//! | `globals` | `Kind::GlobalGet` / `Kind::GlobalSet` (by slot) |
//! | `drop_sets` | scope-exit cleanup (by slot) |
//!
//! A unit is held behind an `Arc` by the VM, so all of it is `Send + Sync`.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use hola_core::{Hash, Map, Span};

use crate::const_value::ConstValue;
use crate::inst::{Address, Inst};

pub mod storage;

pub use self::storage::{ArrayUnit, BadInstruction, BadJump, Storage};

/// The default instruction storage.
pub type DefaultStorage = ArrayUnit;

/// The calling convention of a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Call {
    /// Called immediately, control handed over to the callee.
    Immediate,
    /// `async` function: calling it produces a future which must be awaited.
    Async,
    /// Function produces a stream (async generator).
    Stream,
    /// Function produces a generator.
    Generator,
}

impl Call {
    /// Test if the call produces a future.
    #[inline]
    pub const fn is_async(self) -> bool {
        matches!(self, Call::Async)
    }

    /// Test if the call produces a generator or a stream.
    #[inline]
    pub const fn is_yielding(self) -> bool {
        matches!(self, Call::Stream | Call::Generator)
    }
}

impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Call::Immediate => write!(f, "immediate"),
            Call::Async => write!(f, "async"),
            Call::Stream => write!(f, "stream"),
            Call::Generator => write!(f, "generator"),
        }
    }
}

/// The kind and metadata of a registered function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitFn {
    /// A function at an instruction offset inside the unit.
    Offset {
        /// Offset of the first instruction of the function.
        offset: usize,
        /// The calling convention.
        call: Call,
        /// The number of arguments the function takes.
        args: usize,
        /// The number of captures if this is a closure: the captures occupy the
        /// first argument slot.
        captures: Option<usize>,
    },
}

impl UnitFn {
    /// The instruction offset of the function.
    #[inline]
    pub const fn offset(&self) -> usize {
        match *self {
            UnitFn::Offset { offset, .. } => offset,
        }
    }

    /// The calling convention of the function.
    #[inline]
    pub const fn call(&self) -> Call {
        match *self {
            UnitFn::Offset { call, .. } => call,
        }
    }

    /// The number of arguments the function takes.
    #[inline]
    pub const fn args(&self) -> usize {
        match *self {
            UnitFn::Offset { args, .. } => args,
        }
    }

    /// The number of captures of a closure, if any.
    #[inline]
    pub const fn captures(&self) -> Option<usize> {
        match *self {
            UnitFn::Offset { captures, .. } => captures,
        }
    }
}

/// A static string, interned once per unit.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StaticString(Arc<str>);

impl StaticString {
    /// Construct a new static string.
    pub fn new(value: impl AsRef<str>) -> Self {
        Self(Arc::from(value.as_ref()))
    }

    /// Access the string.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StaticString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for StaticString {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// One source file a unit was compiled from.
///
/// The line starts are what turn a byte span into `line:column`; they are
/// recorded at compile time because a runtime error has the span but not the
/// text. Multi-file compilation gives each input its own id, which is what
/// `failure.md` §10 needs for `location.file`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourceInfo {
    name: String,
    /// Byte offset of the first character of every line, starting with 0.
    line_starts: Vec<usize>,
}

impl SourceInfo {
    /// The file name a diagnostic should print.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The `(line, column)` of a span, both 1-based.
    pub fn position(&self, span: Span) -> (usize, usize) {
        if self.line_starts.is_empty() {
            return (1, span.start + 1);
        }

        let line = match self.line_starts.binary_search(&span.start) {
            Ok(index) => index,
            Err(index) => index.saturating_sub(1),
        };

        let line_start = self.line_starts[line];
        (line + 1, span.start.saturating_sub(line_start) + 1)
    }
}

/// Debug information attached to a unit.
///
/// Deliberately minimal: HOLA diagnostics want *where in the object tree* and
/// *which source range*, not full variable-level debug info.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DebugInfo {
    /// Source files, indexed by the id stored with every span.
    sources: Vec<SourceInfo>,
    /// `(instruction pointer, source id, span)`, sorted by instruction pointer.
    spans: Vec<(usize, u32, Span)>,
    /// `(instruction pointer, object-tree location)`, sorted by instruction
    /// pointer. This is the path of the object the instruction was compiled
    /// from, e.g. `Program.home.ConsoleOut.text`; the source span is stored
    /// beside it, and the unit's source table turns it into `line:column`.
    locations: Vec<(usize, String)>,
    /// `(function hash, path)` for readable diagnostics, e.g. `Program.home`.
    names: Vec<(Hash, String)>,
}

impl DebugInfo {
    /// Register a source file, returning the id spans should carry.
    pub fn add_source(&mut self, name: impl Into<String>, line_starts: Vec<usize>) -> u32 {
        let id = self.sources.len() as u32;

        self.sources.push(SourceInfo {
            name: name.into(),
            line_starts,
        });

        id
    }

    /// The source registered under `file`, if any.
    pub fn source(&self, file: u32) -> Option<&SourceInfo> {
        self.sources.get(file as usize)
    }

    /// Attach a span to the instruction at `ip` in source `file`.
    ///
    /// Spans are stored sorted, so this may be called out of order.
    pub fn set_span_in(&mut self, ip: usize, file: u32, span: Span) {
        match self.spans.binary_search_by_key(&ip, |(ip, _, _)| *ip) {
            Ok(index) => self.spans[index] = (ip, file, span),
            Err(index) => self.spans.insert(index, (ip, file, span)),
        }
    }

    /// Attach a span to the instruction at `ip` in the first source.
    pub fn set_span(&mut self, ip: usize, span: Span) {
        self.set_span_in(ip, 0, span);
    }

    /// Attach an object-tree location to the instruction at `ip`.
    pub fn set_location(&mut self, ip: usize, location: impl Into<String>) {
        let location = location.into();

        match self.locations.binary_search_by_key(&ip, |(ip, _)| *ip) {
            Ok(index) => self.locations[index].1 = location,
            Err(index) => self.locations.insert(index, (ip, location)),
        }
    }

    /// Get the object-tree location of the instruction at `ip`.
    pub fn location_at(&self, ip: usize) -> Option<&str> {
        let index = match self.locations.binary_search_by_key(&ip, |(ip, _)| *ip) {
            Ok(index) => index,
            Err(0) => return None,
            Err(index) => index - 1,
        };

        Some(self.locations[index].1.as_str())
    }

    /// Get the span covering the instruction at `ip`.
    pub fn span_at(&self, ip: usize) -> Option<Span> {
        self.span_at_with_file(ip).map(|(_, span)| span)
    }

    /// Get the span and its source id for the instruction at `ip`.
    pub fn span_at_with_file(&self, ip: usize) -> Option<(u32, Span)> {
        let index = match self.spans.binary_search_by_key(&ip, |(ip, _, _)| *ip) {
            Ok(index) => index,
            // Fall back to the closest span before `ip`.
            Err(0) => return None,
            Err(index) => index - 1,
        };

        let (_, file, span) = self.spans[index];
        Some((file, span))
    }

    /// Register a readable name for a function.
    pub fn set_name(&mut self, hash: Hash, path: impl Into<String>) {
        self.names.push((hash, path.into()));
    }

    /// Look up the readable name of a function.
    pub fn name(&self, hash: Hash) -> Option<&str> {
        self.names
            .iter()
            .find(|(candidate, _)| *candidate == hash)
            .map(|(_, path)| path.as_str())
    }

    /// Iterate over the recorded spans as `(ip, source id, span)`.
    pub fn spans(&self) -> &[(usize, u32, Span)] {
        &self.spans
    }
}

/// The tables and instruction stream of a unit.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Logic<S = DefaultStorage> {
    storage: S,
    #[serde(with = "hash_map")]
    functions: Map<Hash, UnitFn>,
    #[serde(with = "hash_map")]
    entries: Map<Hash, Hash>,
    static_strings: Vec<Arc<StaticString>>,
    #[serde(skip)]
    static_string_index: HashMap<Arc<str>, usize>,
    static_object_keys: Vec<Arc<[String]>>,
    #[serde(skip)]
    static_object_keys_index: HashMap<Vec<String>, usize>,
    drop_sets: Vec<Arc<[Address]>>,
    #[serde(with = "hash_map")]
    constants: Map<Hash, ConstValue>,
    globals: Vec<Option<ConstValue>>,
    #[serde(with = "hash_map")]
    globals_rev: Map<Hash, usize>,
}

/// JSON has string keys; a `Map<Hash, _>` is encoded as sorted pairs instead.
/// Sorting keeps an artifact reproducible even though the runtime map is a
/// `HashMap`.
mod hash_map {
    use serde::de::{MapAccess, Visitor};
    use serde::ser::SerializeMap;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use hola_core::{Hash, Map};

    pub fn serialize<S, V>(map: &Map<Hash, V>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        V: Serialize,
    {
        let mut entries = map.iter().collect::<Vec<_>>();
        entries.sort_by_key(|(hash, _)| **hash);
        let mut out = serializer.serialize_map(Some(entries.len()))?;
        for (hash, value) in entries {
            out.serialize_entry(&hash.as_u64().to_string(), value)?;
        }
        out.end()
    }

    pub fn deserialize<'de, D, V>(deserializer: D) -> Result<Map<Hash, V>, D::Error>
    where
        D: Deserializer<'de>,
        V: Deserialize<'de>,
    {
        struct Pairs<V>(std::marker::PhantomData<V>);

        impl<'de, V> Visitor<'de> for Pairs<V>
        where
            V: Deserialize<'de>,
        {
            type Value = Map<Hash, V>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a map keyed by hash")
            }

            fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut map = Map::default();
                while let Some((key, value)) = access.next_entry::<String, V>()? {
                    let raw = key.parse::<u64>().map_err(serde::de::Error::custom)?;
                    map.insert(Hash::new(raw), value);
                }
                Ok(map)
            }
        }

        deserializer.deserialize_map(Pairs(std::marker::PhantomData))
    }
}

impl<S> Logic<S> {
    /// An empty set of tables over the given storage.
    fn empty(storage: S) -> Self {
        Self {
            storage,
            functions: Map::default(),
            entries: Map::default(),
            static_strings: Vec::new(),
            static_string_index: HashMap::new(),
            static_object_keys: Vec::new(),
            static_object_keys_index: HashMap::new(),
            drop_sets: Vec::new(),
            constants: Map::default(),
            globals: Vec::new(),
            globals_rev: Map::default(),
        }
    }

    /// The instruction at the given instruction pointer.
    #[inline]
    pub fn instruction_at(&self, ip: usize) -> Result<Option<(Inst, usize)>, BadInstruction>
    where
        S: Storage,
    {
        self.storage.get(ip)
    }

    /// Translate a relative jump offset to an instruction pointer.
    #[inline]
    pub fn translate(&self, jump: usize) -> Result<usize, BadJump>
    where
        S: Storage,
    {
        self.storage.translate(jump)
    }

    /// The number of instruction slots.
    #[inline]
    pub fn instructions_len(&self) -> usize
    where
        S: Storage,
    {
        self.storage.len()
    }

    /// Look up a function.
    #[inline]
    pub fn function(&self, hash: &Hash) -> Option<&UnitFn> {
        self.functions.get(hash)
    }

    /// Look up the function a `Program` name compiles to.
    #[inline]
    pub fn entry(&self, name: &Hash) -> Option<Hash> {
        self.entries.get(name).copied()
    }

    /// Look up a constant.
    #[inline]
    pub fn constant(&self, hash: &Hash) -> Option<&ConstValue> {
        self.constants.get(hash)
    }

    /// Look up a static string.
    #[inline]
    pub fn string(&self, slot: usize) -> Option<&StaticString> {
        self.static_strings.get(slot).map(|value| &**value)
    }

    /// Look up a static object key set.
    #[inline]
    pub fn object_keys(&self, slot: usize) -> Option<&[String]> {
        self.static_object_keys.get(slot).map(|keys| &**keys)
    }

    /// Look up a drop set.
    #[inline]
    pub fn drop_set(&self, slot: usize) -> Option<&[Address]> {
        self.drop_sets.get(slot).map(|set| &**set)
    }

    /// The initializer of a global slot, if it has one.
    #[inline]
    pub fn global(&self, slot: usize) -> Option<&ConstValue> {
        self.globals.get(slot).and_then(Option::as_ref)
    }

    /// The number of global slots the unit declares.
    #[inline]
    pub fn globals_len(&self) -> usize {
        self.globals.len()
    }

    /// The slot a static item with the given type hash lives in.
    #[inline]
    pub fn global_slot(&self, hash: &Hash) -> Option<usize> {
        self.globals_rev.get(hash).copied()
    }

    /// Iterate over all registered functions.
    pub fn functions(&self) -> impl Iterator<Item = (&Hash, &UnitFn)> {
        self.functions.iter()
    }
}

impl<S> Logic<S>
where
    S: Storage,
{
    /// Iterate over the instructions with their instruction pointers.
    pub fn iter_instructions(&self) -> Box<dyn Iterator<Item = (usize, Inst)> + '_>
    where
        S: InstructionIter,
    {
        self.storage.iter_instructions()
    }
}

/// Trait implemented by storages which can be iterated (used by disassembly).
pub trait InstructionIter {
    /// Iterate over the instructions with their instruction pointers.
    fn iter_instructions(&self) -> Box<dyn Iterator<Item = (usize, Inst)> + '_>;
}

impl InstructionIter for ArrayUnit {
    fn iter_instructions(&self) -> Box<dyn Iterator<Item = (usize, Inst)> + '_> {
        Box::new(self.iter())
    }
}

/// A compiled unit.
///
/// Cloning a unit is cheap for the tables it shares (static strings and key
/// sets are `Arc`ed) but copies the instruction stream; the VM takes an `Arc`
/// so this happens once per run.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Unit<S = DefaultStorage> {
    logic: Logic<S>,
    debug: Option<Box<DebugInfo>>,
}

impl<S> Unit<S> {
    /// Access the tables of the unit.
    #[inline]
    pub fn logic(&self) -> &Logic<S> {
        &self.logic
    }

    /// Access the debug information of the unit, if any.
    #[inline]
    pub fn debug_info(&self) -> Option<&DebugInfo> {
        self.debug.as_deref()
    }

    /// Attach debug information.
    #[inline]
    pub fn set_debug_info(&mut self, debug: DebugInfo) {
        self.debug = Some(Box::new(debug));
    }

    /// Register a source file, returning the id spans should carry.
    pub fn add_source(&mut self, name: impl Into<String>, line_starts: Vec<usize>) -> u32 {
        self.debug
            .get_or_insert_with(Default::default)
            .add_source(name, line_starts)
    }

    /// Attach a span to the instruction at `ip`.
    pub fn set_span(&mut self, ip: usize, span: Span) {
        self.set_span_in(ip, 0, span);
    }

    /// Attach a span in source `file` to the instruction at `ip`.
    pub fn set_span_in(&mut self, ip: usize, file: u32, span: Span) {
        self.debug
            .get_or_insert_with(Default::default)
            .set_span_in(ip, file, span);
    }

    /// Attach an object-tree location to the instruction at `ip`.
    pub fn set_location(&mut self, ip: usize, location: impl Into<String>) {
        self.debug
            .get_or_insert_with(Default::default)
            .set_location(ip, location);
    }

    /// Register a readable function name.
    pub fn set_name(&mut self, hash: Hash, path: impl Into<String>) {
        self.debug
            .get_or_insert_with(Default::default)
            .set_name(hash, path);
    }

    /// Access the instruction stream.
    #[inline]
    pub fn storage(&self) -> &S {
        &self.logic.storage
    }
}

impl<S> Unit<S>
where
    S: Storage,
{
    /// The instruction at the given instruction pointer.
    #[inline]
    pub fn instruction_at(&self, ip: usize) -> Result<Option<(Inst, usize)>, BadInstruction> {
        self.logic.instruction_at(ip)
    }

    /// Translate a relative jump offset to an instruction pointer.
    #[inline]
    pub fn translate(&self, jump: usize) -> Result<usize, BadJump> {
        self.logic.translate(jump)
    }

    /// The number of instruction slots.
    #[inline]
    pub fn instructions_len(&self) -> usize {
        self.logic.instructions_len()
    }

    /// Look up a function.
    #[inline]
    pub fn function(&self, hash: &Hash) -> Option<&UnitFn> {
        self.logic.function(hash)
    }

    /// Look up the function a `Program` name compiles to.
    #[inline]
    pub fn entry(&self, name: &Hash) -> Option<Hash> {
        self.logic.entry(name)
    }

    /// Look up a constant.
    #[inline]
    pub fn constant(&self, hash: &Hash) -> Option<&ConstValue> {
        self.logic.constant(hash)
    }

    /// Look up a static string.
    #[inline]
    pub fn string(&self, slot: usize) -> Option<&StaticString> {
        self.logic.string(slot)
    }

    /// Look up a static object key set.
    #[inline]
    pub fn object_keys(&self, slot: usize) -> Option<&[String]> {
        self.logic.object_keys(slot)
    }

    /// Look up a drop set.
    #[inline]
    pub fn drop_set(&self, slot: usize) -> Option<&[Address]> {
        self.logic.drop_set(slot)
    }

    /// The initializer of a global slot, if it has one.
    #[inline]
    pub fn global(&self, slot: usize) -> Option<&ConstValue> {
        self.logic.global(slot)
    }

    /// The number of global slots the unit declares.
    #[inline]
    pub fn globals_len(&self) -> usize {
        self.logic.globals_len()
    }

    /// The slot a static item with the given type hash lives in.
    #[inline]
    pub fn global_slot(&self, hash: &Hash) -> Option<usize> {
        self.logic.global_slot(hash)
    }

    /// The span of the instruction at `ip`, if debug info is present.
    pub fn span_at(&self, ip: usize) -> Option<Span> {
        self.debug.as_ref().and_then(|debug| debug.span_at(ip))
    }

    /// The span and source id of the instruction at `ip`.
    pub fn span_at_with_file(&self, ip: usize) -> Option<(u32, Span)> {
        self.debug
            .as_ref()
            .and_then(|debug| debug.span_at_with_file(ip))
    }

    /// The name of a registered source file.
    pub fn source_name(&self, file: u32) -> Option<&str> {
        self.debug
            .as_ref()
            .and_then(|debug| debug.source(file))
            .map(SourceInfo::name)
    }

    /// The `(line, column)` of a span in a registered source file.
    pub fn source_position(&self, file: u32, span: Span) -> Option<(usize, usize)> {
        self.debug
            .as_ref()
            .and_then(|debug| debug.source(file))
            .map(|source| source.position(span))
    }

    /// The object-tree location of the instruction at `ip`, if debug info is
    /// present.
    pub fn location_at(&self, ip: usize) -> Option<&str> {
        self.debug.as_ref().and_then(|debug| debug.location_at(ip))
    }

    /// The readable name of a function, if debug info is present.
    pub fn name(&self, hash: Hash) -> Option<&str> {
        self.debug.as_ref().and_then(|debug| debug.name(hash))
    }
}

// -- Construction. Used by `hola_compiler`; the VM only reads. ----------------

impl Unit<DefaultStorage> {
    /// Construct an empty unit backed by the default instruction storage.
    pub fn new() -> Self {
        Self::with_storage(DefaultStorage::default())
    }
}

impl<S> Unit<S> {
    /// Construct an empty unit over the given instruction storage.
    pub fn with_storage(storage: S) -> Self {
        Self {
            logic: Logic::empty(storage),
            debug: None,
        }
    }
}

impl<S> Unit<S> {
    /// Rebuild the lookup indexes which are skipped when a unit is deserialized.
    ///
    /// The indexes are derived data (`static_string_index`,
    /// `static_object_keys_index`), so they are not stored in an artifact;
    /// calling this after loading a serialized unit restores them.
    pub fn rebuild_indexes(&mut self) {
        self.logic.static_string_index = self
            .logic
            .static_strings
            .iter()
            .enumerate()
            .map(|(slot, string)| (Arc::clone(&string.0), slot))
            .collect();
        self.logic.static_object_keys_index = self
            .logic
            .static_object_keys
            .iter()
            .enumerate()
            .map(|(slot, keys)| (keys.to_vec(), slot))
            .collect();
    }
}

impl<S> Unit<S> {
    /// Register a function.
    ///
    /// Returns the previous registration, if the hash was already taken.
    pub fn insert_function(&mut self, hash: Hash, function: UnitFn) -> Option<UnitFn> {
        self.logic.functions.insert(hash, function)
    }

    /// Register the function a `Program` name compiles to.
    pub fn insert_entry(&mut self, name: Hash, function: Hash) -> Option<Hash> {
        self.logic.entries.insert(name, function)
    }

    /// Intern a static string and get its slot.
    pub fn insert_string(&mut self, value: impl AsRef<str>) -> usize {
        let value = value.as_ref();

        if let Some(slot) = self.logic.static_string_index.get(value) {
            return *slot;
        }

        let slot = self.logic.static_strings.len();
        let interned: Arc<str> = Arc::from(value);
        self.logic
            .static_strings
            .push(Arc::new(StaticString(interned.clone())));
        self.logic.static_string_index.insert(interned, slot);
        slot
    }

    /// Intern an object key set and get its slot.
    ///
    /// The keys are kept in the given order (which is the order of the object
    /// literal), because `Kind::Object` pushes values in that order.
    pub fn insert_object_keys<I>(&mut self, keys: I) -> usize
    where
        I: IntoIterator<Item = String>,
    {
        let keys = keys.into_iter().collect::<Vec<_>>();

        if let Some(slot) = self.logic.static_object_keys_index.get(&keys) {
            return *slot;
        }

        let slot = self.logic.static_object_keys.len();
        self.logic
            .static_object_keys
            .push(Arc::from(keys.clone().into_boxed_slice()));
        self.logic.static_object_keys_index.insert(keys, slot);
        slot
    }

    /// Register a drop set and get its slot.
    pub fn insert_drop_set(&mut self, addrs: Vec<Address>) -> usize {
        let slot = self.logic.drop_sets.len();
        self.logic
            .drop_sets
            .push(Arc::from(addrs.into_boxed_slice()));
        slot
    }

    /// Add a constant, deduplicated by content, and get its hash.
    pub fn insert_constant(&mut self, value: ConstValue) -> Hash {
        let hash = value.const_hash();
        self.logic.constants.entry(hash).or_insert(value);
        hash
    }

    /// Declare a global slot, with an optional initializer.
    ///
    /// # Panics
    ///
    /// Panics if the slot does not match `globals_len()`; slots are allocated
    /// in order, exactly like rune's statics.
    pub fn declare_global(&mut self, hash: Hash, init: Option<ConstValue>) -> usize {
        let slot = self.logic.globals.len();
        self.logic.globals.push(init);
        self.logic.globals_rev.insert(hash, slot);
        slot
    }
}

impl<S> Unit<S>
where
    S: Storage + InstructionIter,
{
    /// Iterate over the instructions with their instruction pointers.
    pub fn iter_instructions(&self) -> Box<dyn Iterator<Item = (usize, Inst)> + '_> {
        self.logic.iter_instructions()
    }
}

impl<S> Unit<S>
where
    S: PushInstruction,
{
    /// Append an instruction to the unit.
    pub fn push_instruction(&mut self, inst: Inst) {
        self.logic.storage.push_instruction(inst);
    }
}

impl<S> Unit<S>
where
    S: PatchInstruction,
{
    /// Replace the instruction at `ip`, used to patch forward jumps.
    pub fn replace_instruction(&mut self, ip: usize, inst: Inst) {
        self.logic.storage.replace_instruction(ip, inst);
    }
}

/// Storage which instructions can be appended to and patched in place.
pub trait PatchInstruction {
    /// Replace the instruction at `ip`.
    ///
    /// # Panics
    ///
    /// Panics if `ip` is not an instruction boundary; the compiler only patches
    /// instructions it just emitted.
    fn replace_instruction(&mut self, ip: usize, inst: Inst);
}

impl PatchInstruction for ArrayUnit {
    fn replace_instruction(&mut self, ip: usize, inst: Inst) {
        self.instructions_mut()[ip] = inst;
    }
}

/// Storage which instructions can be appended to.
pub trait PushInstruction {
    /// Append an instruction.
    fn push_instruction(&mut self, inst: Inst);
}

impl PushInstruction for ArrayUnit {
    fn push_instruction(&mut self, inst: Inst) {
        self.push(inst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inst::{Kind, Output};

    fn unit_with_add() -> Unit {
        let mut unit = Unit::new();

        let f = Hash::type_hash(["main"]);
        unit.insert_function(
            f,
            UnitFn::Offset {
                offset: 0,
                call: Call::Immediate,
                args: 0,
                captures: None,
            },
        );
        unit.insert_entry(Hash::ident("main"), f);

        unit.push_instruction(Inst::new(Kind::Store {
            value: crate::inst::InstValue::Signed(1),
            out: Output::keep(Address::ZERO),
        }));
        unit.push_instruction(Inst::new(Kind::Arithmetic {
            op: crate::inst::InstArithmeticOp::Add,
            a: Address::new(0),
            b: Address::new(0),
            out: Output::keep(Address::new(1)),
        }));
        unit.push_instruction(Inst::new(Kind::Return {
            addr: Address::new(1),
        }));

        unit
    }

    #[test]
    fn function_and_entry_lookup() {
        let unit = unit_with_add();
        let f = Hash::type_hash(["main"]);

        assert_eq!(unit.entry(&Hash::ident("main")), Some(f));
        assert_eq!(unit.function(&f).map(UnitFn::offset), Some(0));
        assert_eq!(unit.function(&f).map(UnitFn::call), Some(Call::Immediate));
        assert_eq!(unit.function(&f).map(UnitFn::args), Some(0));
        assert!(unit.function(&Hash::ident("nope")).is_none());
        assert!(unit.entry(&Hash::ident("nope")).is_none());
    }

    #[test]
    fn instruction_roundtrip() {
        let unit = unit_with_add();
        assert_eq!(unit.instructions_len(), 3);

        let (inst, len) = unit.instruction_at(2).unwrap().unwrap();
        assert_eq!(len, 1);
        assert_eq!(
            inst,
            Inst::new(Kind::Return {
                addr: Address::new(1)
            })
        );
        assert!(unit.instruction_at(3).unwrap().is_none());
    }

    #[test]
    fn strings_and_keys_are_deduplicated() {
        let mut unit = Unit::new();
        let a = unit.insert_string("hello");
        let b = unit.insert_string("hello");
        let c = unit.insert_string("world");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(unit.string(a).unwrap().as_str(), "hello");

        let keys = unit.insert_object_keys(vec!["a".to_owned(), "b".to_owned()]);
        let same = unit.insert_object_keys(vec!["a".to_owned(), "b".to_owned()]);
        let other = unit.insert_object_keys(vec!["a".to_owned()]);
        assert_eq!(keys, same);
        assert_ne!(keys, other);
        assert_eq!(unit.object_keys(keys).unwrap().len(), 2);
    }

    #[test]
    fn constants_are_deduplicated_by_content() {
        let mut unit = Unit::new();
        let a = unit.insert_constant(ConstValue::Signed(1));
        let b = unit.insert_constant(ConstValue::Signed(1));
        let c = unit.insert_constant(ConstValue::Signed(2));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(unit.constant(&a), Some(&ConstValue::Signed(1)));
    }

    #[test]
    fn globals_get_sequential_slots() {
        let mut unit = Unit::new();
        let a = unit.declare_global(Hash::type_hash(["locals"]), Some(ConstValue::Null));
        let b = unit.declare_global(Hash::type_hash(["user"]), None);
        assert_eq!((a, b), (0, 1));
        assert_eq!(unit.globals_len(), 2);
        assert_eq!(unit.global_slot(&Hash::type_hash(["user"])), Some(1));
        assert_eq!(unit.global(0), Some(&ConstValue::Null));
        assert_eq!(unit.global(1), None);
    }

    #[test]
    fn spans_are_sorted_and_looked_up() {
        let mut unit = unit_with_add();
        unit.set_span(2, Span::new(30, 40));
        unit.set_span(0, Span::new(0, 10));

        let debug = unit.debug_info().unwrap();
        assert_eq!(debug.spans()[0].0, 0);
        assert_eq!(debug.spans()[1].0, 2);

        assert_eq!(unit.span_at(0), Some(Span::new(0, 10)));
        assert_eq!(unit.span_at(1), Some(Span::new(0, 10)));
        assert_eq!(unit.span_at(2), Some(Span::new(30, 40)));
        assert_eq!(unit.span_at(3), Some(Span::new(30, 40)));
    }

    #[test]
    fn locations_are_sorted_and_looked_up() {
        let mut unit = unit_with_add();
        unit.set_location(2, "Program.home.ConsoleOut.text");
        unit.set_location(0, "Program.home");

        assert_eq!(unit.location_at(0), Some("Program.home"));
        assert_eq!(unit.location_at(1), Some("Program.home"));
        assert_eq!(unit.location_at(2), Some("Program.home.ConsoleOut.text"));
    }

    #[test]
    fn call_classification() {
        assert!(Call::Async.is_async());
        assert!(!Call::Immediate.is_async());
        assert!(Call::Generator.is_yielding());
        assert!(Call::Stream.is_yielding());
        assert_eq!(Call::Async.to_string(), "async");
    }

    #[test]
    fn a_unit_round_trips_through_json_and_rebuilds_indexes() {
        use crate::inst::{Kind, Output};
        use crate::unit::Call;

        let mut unit = Unit::new();
        let string = unit.insert_string("hello");
        let keys = unit.insert_object_keys(["a".to_owned(), "b".to_owned()]);
        let global = unit.declare_global(Hash::type_hash(["counter"]), Some(ConstValue::Signed(1)));
        let function = Hash::type_hash(["main", "run"]);
        unit.insert_function(
            function,
            UnitFn::Offset {
                offset: 0,
                call: Call::Immediate,
                args: 0,
                captures: None,
            },
        );
        unit.insert_entry(Hash::type_hash(["main"]), function);
        unit.push_instruction(Inst::new(Kind::String {
            slot: string,
            out: Output::discard(),
        }));
        unit.push_instruction(Inst::new(Kind::ReturnUnit));
        unit.add_source("app.hola", vec![0, 10]);

        let json = serde_json::to_string(&unit).expect("serialize");
        let mut loaded: Unit = serde_json::from_str(&json).expect("deserialize");
        loaded.rebuild_indexes();

        assert_eq!(
            loaded.string(string).map(StaticString::as_str),
            Some("hello")
        );
        assert_eq!(
            loaded.object_keys(keys),
            Some(&["a".to_owned(), "b".to_owned()][..])
        );
        assert_eq!(
            loaded.global(global),
            Some(&ConstValue::Signed(1)),
            "global initializer"
        );
        assert_eq!(
            loaded.global_slot(&Hash::type_hash(["counter"])),
            Some(global)
        );
        assert_eq!(loaded.function(&function).map(UnitFn::offset), Some(0));
        assert_eq!(
            loaded.entry(&Hash::type_hash(["main"])),
            Some(function),
            "entry"
        );
        assert_eq!(loaded.instructions_len(), 2);
        assert_eq!(
            loaded.instruction_at(0).unwrap().unwrap().0.kind,
            Kind::String {
                slot: string,
                out: Output::discard()
            }
        );
        assert_eq!(loaded.source_name(0), Some("app.hola"));
        assert_eq!(loaded.source_position(0, Span::new(10, 12)), Some((2, 1)));
    }
}
