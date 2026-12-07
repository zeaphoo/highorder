use hola_bytecode::inst::{InstArithmeticOp, Kind};
use hola_compiler::compile_source;
use hola_core::Hash;

#[test]
fn compiles_a_single_unnamed_program_with_a_warning() {
    let compiled = compile_source(r#"Program { ConsoleOut { text: "Hello" } }"#).unwrap();

    assert_eq!(compiled.programs.len(), 1);
    assert_eq!(compiled.programs[0].name, None);
    assert_eq!(compiled.warnings.len(), 1);
    assert!(compiled.warnings[0].contains("cannot be selected with --program"));
    let unit = &compiled.programs[0].unit;
    let last = unit
        .instruction_at(unit.instructions_len() - 1)
        .unwrap()
        .unwrap()
        .0;
    assert!(matches!(last.kind, Kind::ReturnUnit));
    assert!(compiled.select(None).is_ok());
}

#[test]
fn a_single_named_program_can_be_selected() {
    let compiled = compile_source(
        r#"
Program {
    name: "hello"
    ConsoleOut { text: "Hello" }
}
"#,
    )
    .unwrap();

    assert!(compiled.warnings.is_empty());
    assert!(compiled.select(None).is_ok());
    assert!(compiled.select(Some("hello")).is_ok());
    assert!(compiled.select(Some("other")).is_err());
}

#[test]
fn multiple_programs_need_unique_names() {
    let compiled = compile_source(
        r#"
Program {
    name: "hello"
    ConsoleOut { text: "hello" }
}

Program {
    name: "bye"
    ConsoleOut { text: "bye" }
}
"#,
    )
    .unwrap();

    assert_eq!(compiled.programs.len(), 2);
    assert!(compiled.select(Some("bye")).is_ok());
    assert!(compiled.select(None).is_err());
    assert!(compiled.select(Some("missing")).is_err());
}

#[test]
fn multiple_programs_without_names_are_a_compile_error() {
    let error = compile_source(
        r#"
Program {
    name: "hello"
    ConsoleOut { text: "hello" }
}

Program {
    ConsoleOut { text: "bye" }
}
"#,
    )
    .unwrap_err();

    assert!(error.to_string().contains("Program #2 has no name"));
}

#[test]
fn duplicate_names_are_a_compile_error() {
    let error = compile_source(
        r#"
Program {
    name: "same"
    ConsoleOut { text: "one" }
}

Program {
    name: "same"
    ConsoleOut { text: "two" }
}
"#,
    )
    .unwrap_err();

    assert!(error.to_string().contains("duplicate Program name `same`"));
}

#[test]
fn into_must_be_a_single_identifier() {
    let error = compile_source(
        r#"
Program {
    ConsoleInput { into: "a.b" }
}
"#,
    )
    .unwrap_err();

    assert!(error.to_string().contains("single identifier"));
}

#[test]
fn unknown_variables_are_a_compile_error() {
    let error = compile_source(
        r#"
Program {
    ConsoleOut { text: {{ missing.value }} }
}
"#,
    )
    .unwrap_err();

    assert!(error.to_string().contains("unknown variable `missing`"));
}

#[test]
fn logical_operators_are_short_circuited() {
    let compiled = compile_source(
        r#"
Program {
    ConsoleOut { text: {{ false && (1 / 0) }} }
}
"#,
    )
    .unwrap();

    let unit = &compiled.programs[0].unit;
    let kinds = (0..unit.instructions_len())
        .map(|ip| unit.instruction_at(ip).unwrap().unwrap().0.kind)
        .collect::<Vec<_>>();

    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, Kind::JumpIfNot { .. })),
        "kinds: {kinds:?}"
    );
    assert!(
        kinds.iter().any(|kind| matches!(kind, Kind::Jump { .. })),
        "kinds: {kinds:?}"
    );
}

#[test]
fn instructions_carry_object_tree_locations() {
    let compiled = compile_source(
        r#"
Program {
    name: "home"
    ConsoleOut { text: {{ locals.name }} }
}
"#,
    )
    .unwrap();

    let unit = &compiled.programs[0].unit;
    let locations = (0..unit.instructions_len())
        .filter_map(|ip| unit.location_at(ip))
        .collect::<Vec<_>>();

    assert!(
        locations
            .iter()
            .any(|location| *location == "Program.home.ConsoleOut.text"),
        "locations: {locations:?}"
    );
    assert!(locations.iter().any(|location| *location == "Program.home"));
}

#[test]
fn expressions_are_lowered_instead_of_kept_as_strings() {
    let compiled = compile_source(
        r#"
Program {
    locals: { name: "Hola" }
    ConsoleOut { text: {{ "Hello, " + locals.name }} }
}
"#,
    )
    .unwrap();

    let unit = &compiled.programs[0].unit;
    let instructions = unit.iter_instructions().collect::<Vec<_>>();

    assert!(instructions.iter().any(|(_, inst)| matches!(
        inst.kind,
        Kind::Arithmetic {
            op: InstArithmeticOp::Add,
            ..
        }
    )));

    assert!(instructions.iter().any(|(_, inst)| matches!(
        inst.kind,
        Kind::Call { hash, .. } if hash == Hash::type_hash(["ConsoleOut"])
    )));
}

#[test]
fn a_command_is_followed_by_an_implicit_await() {
    // HOLA has no `async` syntax: every command may be asynchronous, so the
    // compiler puts an `Await` after the call, which the machine treats as
    // "wait if it is not ready" (`docs/hola/vm-async.md` §3).
    let compiled = compile_source(r#"Program { ConsoleOut { text: "Hello" } }"#).unwrap();
    let unit = &compiled.programs[0].unit;

    let kinds: Vec<Kind> = unit
        .iter_instructions()
        .map(|(_, inst)| inst.kind)
        .collect();

    let call = kinds
        .iter()
        .position(|kind| matches!(kind, Kind::Call { .. }))
        .expect("the command is lowered to a call");

    assert!(
        matches!(kinds[call + 1], Kind::Await { .. }),
        "the instruction after the call is the await: {:?}",
        kinds[call + 1]
    );

    // The await writes back into the slot the call produced, so everything
    // which follows reads the awaited value.
    let Kind::Call { out, .. } = kinds[call] else {
        unreachable!()
    };
    let Kind::Await { addr, out: into } = kinds[call + 1] else {
        unreachable!()
    };

    assert_eq!(addr, out.as_addr().expect("the call keeps a value"));
    assert_eq!(into, out);
}
