//! The default objects, in one table.
//!
//! Every object the language documents has one row here: what it is, whether
//! the implementation exists, and which part of `docs/hola/` defines it. Three
//! things read this table:
//!
//! - the compiler, so a call to something which is specified but not built yet
//!   says exactly that instead of "no function named";
//! - the host assembler (`highorder_core::functions`), whose installed names
//!   must equal [`implemented_callables`];
//! - the test corpus, through [`crate::registry::find`], so a corpus case can
//!   name the spec it checks.
//!
//! It is deliberately data, not code. A new object is a row; the row is what
//! `spec-status.md` and the tests get to disagree with.

/// What kind of thing an object is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    /// A program entry (`Program`).
    Entry,
    /// A callable command the host installs (`ConsoleOut`, `Fetch`).
    Command,
    /// A pure function (`len`, `fn.len`).
    Function,
    /// A command or value position construct the compiler lowers itself.
    Container,
    /// A top-level declaration (`Shape`, `Function`, `Page`).
    Declaration,
    /// A data command (`Query`, `UpdateObject`).
    Data,
    /// A client-side UI object (`Card`, `Input`).
    Ui,
    /// A compatibility carrier for an old expression/template (`Expr`).
    Template,
    /// A protocol object (`Serve`, `Service`).
    Protocol,
}

/// How far the implementation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// Code exists and is reached by a real entry point.
    Implemented,
    /// Parameters, semantics, failure and visibility are defined; no code.
    Specified,
    /// The name appeared, the definition is not complete.
    Undecided,
}

/// One documented object.
#[derive(Debug, Clone, Copy)]
pub struct ObjectSpec {
    pub name: &'static str,
    pub category: Category,
    pub status: Status,
    /// File under `docs/hola/` which defines it, without the directory.
    pub doc: &'static str,
    /// Section or one-line pointer inside that file.
    pub section: &'static str,
}

const fn row(
    name: &'static str,
    category: Category,
    status: Status,
    doc: &'static str,
    section: &'static str,
) -> ObjectSpec {
    ObjectSpec {
        name,
        category,
        status,
        doc,
        section,
    }
}

use Category::*;
use Status::*;

/// Every object the documents name, in one table.
///
/// UI names are included even though the client, not the compiler, draws them:
/// "documented but unknown to the compiler" is exactly the drift this table
/// exists to make visible.
pub static OBJECTS: &[ObjectSpec] = &[
    // -- implemented ----------------------------------------------------
    row("Program", Entry, Implemented, "io-objects.md", "§3"),
    row("ConsoleOut", Command, Implemented, "io-objects.md", "§4"),
    row("ConsoleInput", Command, Implemented, "io-objects.md", "§5"),
    row("Fetch", Command, Implemented, "net-objects.md", "§2"),
    row("len", Function, Implemented, "builtin-objects.md", "§7"),
    row("fn.len", Function, Implemented, "builtin-objects.md", "§7"),
    row("str", Function, Implemented, "builtin-objects.md", "§7"),
    row("fn.str", Function, Implemented, "builtin-objects.md", "§7"),
    row("int", Function, Implemented, "builtin-objects.md", "§7"),
    row("fn.int", Function, Implemented, "builtin-objects.md", "§7"),
    row("float", Function, Implemented, "builtin-objects.md", "§7"),
    row(
        "fn.float",
        Function,
        Implemented,
        "builtin-objects.md",
        "§7",
    ),
    row("bool", Function, Implemented, "builtin-objects.md", "§7"),
    row("fn.bool", Function, Implemented, "builtin-objects.md", "§7"),
    row("abs", Function, Implemented, "builtin-objects.md", "§7"),
    row("fn.abs", Function, Implemented, "builtin-objects.md", "§7"),
    row(
        "is_empty",
        Function,
        Implemented,
        "builtin-objects.md",
        "§7",
    ),
    row(
        "fn.is_empty",
        Function,
        Implemented,
        "builtin-objects.md",
        "§7",
    ),
    row("join", Function, Implemented, "builtin-objects.md", "§7"),
    row("fn.join", Function, Implemented, "builtin-objects.md", "§7"),
    row("clamp", Function, Implemented, "builtin-objects.md", "§7"),
    row(
        "fn.clamp",
        Function,
        Implemented,
        "builtin-objects.md",
        "§7",
    ),
    row(
        "round_to",
        Function,
        Implemented,
        "builtin-objects.md",
        "§7",
    ),
    row(
        "fn.round_to",
        Function,
        Implemented,
        "builtin-objects.md",
        "§7",
    ),
    row("divide", Function, Implemented, "values.md", "§5"),
    row("fn.divide", Function, Implemented, "values.md", "§5"),
    row("format_date", Function, Implemented, "values.md", "§6"),
    row("fn.format_date", Function, Implemented, "values.md", "§6"),
    row("format_datetime", Function, Implemented, "values.md", "§6"),
    row(
        "fn.format_datetime",
        Function,
        Implemented,
        "values.md",
        "§6",
    ),
    row(
        "coalesce",
        Function,
        Implemented,
        "builtin-objects.md",
        "§7",
    ),
    row(
        "fn.coalesce",
        Function,
        Implemented,
        "builtin-objects.md",
        "§7",
    ),
    // -- value layer: strings (`values.md` §2) -------------------------
    row("trim", Function, Implemented, "values.md", "§2"),
    row("fn.trim", Function, Implemented, "values.md", "§2"),
    row("upper", Function, Implemented, "values.md", "§2"),
    row("fn.upper", Function, Implemented, "values.md", "§2"),
    row("lower", Function, Implemented, "values.md", "§2"),
    row("fn.lower", Function, Implemented, "values.md", "§2"),
    row("split", Function, Implemented, "values.md", "§2"),
    row("fn.split", Function, Implemented, "values.md", "§2"),
    row("replace", Function, Implemented, "values.md", "§2"),
    row("fn.replace", Function, Implemented, "values.md", "§2"),
    row("starts_with", Function, Implemented, "values.md", "§2"),
    row("fn.starts_with", Function, Implemented, "values.md", "§2"),
    row("ends_with", Function, Implemented, "values.md", "§2"),
    row("fn.ends_with", Function, Implemented, "values.md", "§2"),
    row("index_of", Function, Implemented, "values.md", "§2"),
    row("fn.index_of", Function, Implemented, "values.md", "§2"),
    row("matches", Function, Implemented, "values.md", "§7"),
    row("fn.matches", Function, Implemented, "values.md", "§7"),
    row("pad_start", Function, Implemented, "values.md", "§2"),
    row("fn.pad_start", Function, Implemented, "values.md", "§2"),
    row("pad_end", Function, Implemented, "values.md", "§2"),
    row("fn.pad_end", Function, Implemented, "values.md", "§2"),
    // -- value layer: collections (`values.md` §3) ---------------------
    row("lookup", Function, Implemented, "values.md", "§3"),
    row("fn.lookup", Function, Implemented, "values.md", "§3"),
    row("sort", Function, Implemented, "values.md", "§3"),
    row("fn.sort", Function, Implemented, "values.md", "§3"),
    row("unique", Function, Implemented, "values.md", "§3"),
    row("fn.unique", Function, Implemented, "values.md", "§3"),
    row("reverse", Function, Implemented, "values.md", "§3"),
    row("fn.reverse", Function, Implemented, "values.md", "§3"),
    row("flatten", Function, Implemented, "values.md", "§3"),
    row("fn.flatten", Function, Implemented, "values.md", "§3"),
    row("map", Function, Implemented, "values.md", "§4"),
    row("fn.map", Function, Implemented, "values.md", "§4"),
    row("filter", Function, Implemented, "values.md", "§4"),
    row("fn.filter", Function, Implemented, "values.md", "§4"),
    row("reduce", Function, Implemented, "values.md", "§4"),
    row("fn.reduce", Function, Implemented, "values.md", "§4"),
    row("any", Function, Implemented, "values.md", "§4"),
    row("fn.any", Function, Implemented, "values.md", "§4"),
    row("all", Function, Implemented, "values.md", "§4"),
    row("fn.all", Function, Implemented, "values.md", "§4"),
    row("sum", Function, Implemented, "values.md", "§3"),
    row("fn.sum", Function, Implemented, "values.md", "§3"),
    row("avg", Function, Implemented, "values.md", "§3"),
    row("fn.avg", Function, Implemented, "values.md", "§3"),
    row("min", Function, Implemented, "values.md", "§3"),
    row("fn.min", Function, Implemented, "values.md", "§3"),
    row("max", Function, Implemented, "values.md", "§3"),
    row("fn.max", Function, Implemented, "values.md", "§3"),
    row("take", Function, Implemented, "values.md", "§3"),
    row("fn.take", Function, Implemented, "values.md", "§3"),
    row("skip", Function, Implemented, "values.md", "§3"),
    row("fn.skip", Function, Implemented, "values.md", "§3"),
    // -- value layer: number display (`values.md` §5) ------------------
    row("format_number", Function, Implemented, "values.md", "§5"),
    row("fn.format_number", Function, Implemented, "values.md", "§5"),
    // -- core document objects ------------------------------------------
    row("Page", Declaration, Implemented, "page.md", "§2"),
    row(
        "Modal",
        Declaration,
        Implemented,
        "builtin-objects.md",
        "§3.2",
    ),
    row(
        "Component",
        Declaration,
        Implemented,
        "builtin-objects.md",
        "§3.3",
    ),
    row(
        "ComponentUse",
        Container,
        Implemented,
        "builtin-objects.md",
        "§3.4",
    ),
    row(
        "Action",
        Declaration,
        Implemented,
        "builtin-objects.md",
        "§3.5",
    ),
    row("Function", Declaration, Implemented, "flow.md", "§4.1"),
    row("Routine", Declaration, Implemented, "flow.md", "§4.6"),
    // -- data model ------------------------------------------------------
    row("Shape", Declaration, Implemented, "data-model.md", "§3"),
    row("Schema", Declaration, Implemented, "data-model.md", "§4"),
    row("Property", Declaration, Implemented, "data-model.md", "§2"),
    row("Enum", Declaration, Implemented, "data-model.md", "§2.3"),
    row("Memory", Declaration, Implemented, "data-model.md", "§5.1"),
    row("Session", Declaration, Implemented, "session.md", "§2"),
    row("Store", Declaration, Implemented, "data-model.md", "§5.3"),
    row("Migration", Declaration, Implemented, "migration.md", "§3"),
    // -- data commands ---------------------------------------------------
    row("Load", Data, Implemented, "data-model.md", "§6.1"),
    row("Save", Data, Implemented, "data-model.md", "§6.1"),
    row("Update", Data, Implemented, "data-model.md", "§6.1"),
    row("CreateObject", Data, Implemented, "data-objects.md", "§3"),
    row("UpdateObject", Data, Implemented, "data-objects.md", "§3"),
    row("DeleteObject", Data, Implemented, "data-objects.md", "§3"),
    row("Query", Data, Implemented, "query.md", "§2"),
    row("Aggregate", Data, Implemented, "query.md", "§7"),
    row("Transaction", Data, Implemented, "data-objects.md", "§4"),
    row("LocalValue", Data, Implemented, "query-objects.md", "§1.2"),
    // -- flow and calls --------------------------------------------------
    row("Branch", Container, Implemented, "flow.md", "§2.3"),
    row("Each", Container, Implemented, "flow.md", "§3.1"),
    row("Match", Container, Implemented, "flow.md", "§2.4"),
    row(
        "CaseValue",
        Container,
        Implemented,
        "query-objects.md",
        "§1.4",
    ),
    row("Foreach", Container, Implemented, "flow.md", "§3.2"),
    row(
        "InvokeAction",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.2",
    ),
    row(
        "ExecuteAction",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.2",
    ),
    row("InvokeFunction", Command, Implemented, "flow.md", "§4.1"),
    row("InvokeRoutine", Command, Implemented, "flow.md", "§4.6"),
    // -- validation and failure -----------------------------------------
    row(
        "Validate",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.3",
    ),
    row(
        "ValidateLocals",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.3",
    ),
    row("Assert", Command, Implemented, "failure.md", "§5"),
    row(
        "ConditionCheck",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.3",
    ),
    row("OnError", Container, Implemented, "failure.md", "§4"),
    // -- navigation and session -----------------------------------------
    row(
        "RouteTo",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.4",
    ),
    row(
        "ShowModal",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.4",
    ),
    row(
        "ShowAlert",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.4",
    ),
    row(
        "Refresh",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.4",
    ),
    row(
        "CloseModal",
        Command,
        Implemented,
        "builtin-objects.md",
        "§5.4",
    ),
    row("Logout", Command, Implemented, "session.md", "§4"),
    row("ClearSession", Command, Implemented, "session.md", "§4"),
    row("SetSession", Command, Implemented, "session.md", "§4"),
    // -- templates and compatibility ------------------------------------
    row("Format", Template, Implemented, "query-objects.md", "§1.5"),
    row("Expr", Template, Implemented, "query-objects.md", "§1.5"),
    row(
        "DatetimeFormat",
        Template,
        Specified,
        "query-objects.md",
        "§1.5",
    ),
    row("Locals", Container, Implemented, "query-objects.md", "§1.6"),
    // -- services --------------------------------------------------------
    row("Serve", Protocol, Implemented, "service.md", "§2"),
    row("Service", Protocol, Implemented, "service.md", "§3"),
    row("Subscribe", Command, Implemented, "service.md", "§5.2"),
    row("Unsubscribe", Command, Implemented, "service.md", "§5.2"),
    row("Publish", Command, Implemented, "service.md", "§5.2"),
    // -- UI objects ------------------------------------------------------
    row("Column", Ui, Implemented, "ui-objects.md", "§1"),
    row("Row", Ui, Implemented, "ui-objects.md", "§1"),
    row("Card", Ui, Implemented, "ui-objects.md", "§1"),
    row("CardSwiper", Ui, Implemented, "ui-objects.md", "§1"),
    row("Header", Ui, Implemented, "ui-objects.md", "§1"),
    row("Footer", Ui, Implemented, "ui-objects.md", "§1"),
    row("Navbar", Ui, Implemented, "ui-objects.md", "§1"),
    row("SideBar", Ui, Implemented, "ui-objects.md", "§1"),
    row("Menu", Ui, Implemented, "ui-objects.md", "§1"),
    row("MenuItem", Ui, Implemented, "ui-objects.md", "§1"),
    row("NavMenu", Ui, Implemented, "ui-objects.md", "§1"),
    row("Toolbar", Ui, Implemented, "ui-objects.md", "§1"),
    row("TabBar", Ui, Implemented, "ui-objects.md", "§1"),
    row("ActionBar", Ui, Implemented, "ui-objects.md", "§1"),
    row("PopupMenu", Ui, Implemented, "ui-objects.md", "§1"),
    row("DataTable", Ui, Implemented, "ui-objects.md", "§1"),
    row("TableColumn", Ui, Implemented, "ui-objects.md", "§1"),
    row("TableView", Ui, Implemented, "ui-objects.md", "§1"),
    row("Divider", Ui, Implemented, "ui-objects.md", "§1"),
    row("Separator", Ui, Implemented, "ui-objects.md", "§1"),
    row("PlainText", Ui, Implemented, "ui-objects.md", "§2"),
    row("Title", Ui, Implemented, "ui-objects.md", "§2"),
    row("Paragraph", Ui, Implemented, "ui-objects.md", "§2"),
    row("AnnotationText", Ui, Implemented, "ui-objects.md", "§2"),
    row("StatusText", Ui, Implemented, "ui-objects.md", "§2"),
    row("BulletedList", Ui, Implemented, "ui-objects.md", "§2"),
    row("Link", Ui, Implemented, "ui-objects.md", "§2"),
    row("Image", Ui, Implemented, "ui-objects.md", "§2"),
    row("Video", Ui, Implemented, "ui-objects.md", "§2"),
    row("Icon", Ui, Implemented, "ui-objects.md", "§2"),
    row("IconText", Ui, Implemented, "ui-objects.md", "§2"),
    row("IconNumber", Ui, Implemented, "ui-objects.md", "§2"),
    row("IconTitle", Ui, Implemented, "ui-objects.md", "§2"),
    row("IconNumberText", Ui, Implemented, "ui-objects.md", "§2"),
    row("IconNumberButton", Ui, Implemented, "ui-objects.md", "§2"),
    row("IconButton", Ui, Implemented, "ui-objects.md", "§2"),
    row("StarRating", Ui, Implemented, "ui-objects.md", "§2"),
    row("Avatar", Ui, Implemented, "ui-objects.md", "§2"),
    row("Tag", Ui, Implemented, "ui-objects.md", "§2"),
    row("Progressbar", Ui, Implemented, "ui-objects.md", "§2"),
    row("Clock", Ui, Implemented, "ui-objects.md", "§2"),
    row("Qrcode", Ui, Implemented, "ui-objects.md", "§2"),
    row("Hero", Ui, Implemented, "ui-objects.md", "§2"),
    row("Logo", Ui, Implemented, "ui-objects.md", "§2"),
    row("Chart", Ui, Implemented, "../webclient.md", "§9"),
    row("Button", Ui, Implemented, "ui-objects.md", "§3"),
    row("Input", Ui, Implemented, "ui-objects.md", "§3"),
    row("Textarea", Ui, Implemented, "ui-objects.md", "§3"),
    row("Dropdown", Ui, Implemented, "ui-objects.md", "§3"),
    row("MultiSelect", Ui, Implemented, "ui-objects.md", "§3"),
    row("Checkbox", Ui, Implemented, "ui-objects.md", "§3"),
    row("InputSwitch", Ui, Implemented, "ui-objects.md", "§3"),
    row("Calendar", Ui, Implemented, "ui-objects.md", "§3"),
    row("TextOption", Ui, Implemented, "ui-objects.md", "§3"),
    row("ElementOption", Ui, Implemented, "ui-objects.md", "§3"),
];

/// Look an object up by its written name.
pub fn find(name: &str) -> Option<&'static ObjectSpec> {
    OBJECTS.iter().find(|object| object.name == name)
}

/// Every documented name, including the specified-but-unbuilt ones.
pub fn names() -> impl Iterator<Item = &'static str> {
    OBJECTS.iter().map(|object| object.name)
}

/// Names the compiler handles itself instead of dispatching to a host call.
pub const COMPILER_LOWERED: &[&str] = &[
    "InvokeFunction",
    "InvokeAction",
    "ExecuteAction",
    "InvokeRoutine",
    "ConditionCheck",
    "SetSession",
    "LocalValue",
    "Query",
    "Aggregate",
    "Validate",
    "ValidateLocals",
    "ClearSession",
    "Logout",
    "RouteTo",
    "ShowModal",
    "ShowAlert",
    "Refresh",
    "CloseModal",
    "Subscribe",
    "Unsubscribe",
    "Publish",
    "Transaction",
    "Branch",
    "Each",
    "Match",
    "OnError",
    "Routine",
    "map",
    "fn.map",
    "filter",
    "fn.filter",
    "reduce",
    "fn.reduce",
    "any",
    "fn.any",
    "all",
    "fn.all",
];

/// Whether the compiler lowers this name itself.
///
/// Containers and data verbs never reach the installed-callable check, but the
/// editor still needs to know they are valid in command position.
pub fn is_compiler_lowered(name: &str) -> bool {
    COMPILER_LOWERED.contains(&name)
}

/// The names a host actually installs: implemented commands and functions.
///
/// `Program` is excluded because it is an entry, not a call target; UI objects
/// are excluded because the client draws them, not the host.
pub fn implemented_callables() -> impl Iterator<Item = &'static str> {
    // Commands the compiler lowers itself (`InvokeFunction`, `InvokeAction`,
    // `InvokeRoutine`) are `Command` rows for readability but are not installed
    // by a host; the call-site check never asks whether they are.

    OBJECTS
        .iter()
        .filter(|object| {
            object.status == Status::Implemented
                && matches!(
                    object.category,
                    Category::Command | Category::Function | Category::Data
                )
                && !COMPILER_LOWERED.contains(&object.name)
        })
        .map(|object| object.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn names_are_unique() {
        let mut seen = BTreeSet::new();

        for object in OBJECTS {
            assert!(
                seen.insert(object.name),
                "`{}` appears twice in the registry",
                object.name
            );
        }
    }

    #[test]
    fn every_row_points_at_a_real_document() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/hola");

        for object in OBJECTS {
            let path = directory.join(object.doc);
            assert!(
                path.is_file(),
                "`{}` points at {}, which does not exist",
                object.name,
                path.display()
            );
            assert!(
                !object.section.is_empty(),
                "`{}` does not say where it is defined",
                object.name
            );

            let text = std::fs::read_to_string(&path).expect("a readable document");
            let documented = object.name.strip_prefix("fn.").unwrap_or(object.name);
            assert!(
                text.contains(documented),
                "`{}` is not mentioned in {}",
                object.name,
                path.display()
            );
        }
    }

    #[test]
    fn implemented_callables_are_exactly_what_the_hosts_declare() {
        // The host side of this equality lives in `highorder_core::functions`;
        // this half keeps the list itself from growing a duplicate or a typo.
        let names = implemented_callables().collect::<Vec<_>>();

        assert!(names.contains(&"ConsoleOut"));
        assert!(names.contains(&"ConsoleInput"));
        assert!(names.contains(&"Fetch"));
        assert!(names.contains(&"len"));
        assert!(names.contains(&"fn.len"));
        assert!(names.contains(&"trim"));
        assert!(names.contains(&"fn.trim"));
        assert!(names.contains(&"format_number"));
        assert!(!names.contains(&"Branch"));
        assert!(!names.contains(&"Page"));
    }

    #[test]
    fn a_specified_object_is_not_reported_as_implemented() {
        assert_eq!(find("DatetimeFormat").unwrap().status, Status::Specified);
        assert_eq!(find("ConsoleOut").unwrap().status, Status::Implemented);
        for name in [
            "SetSession",
            "Format",
            "Expr",
            "Modal",
            "Component",
            "ComponentUse",
            "Locals",
            "Card",
            "DataTable",
            "Qrcode",
        ] {
            assert_eq!(
                find(name).unwrap().status,
                Status::Implemented,
                "{name} is implemented but still marked specified"
            );
        }
    }
}
