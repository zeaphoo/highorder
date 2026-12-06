use hola_compiler::compile_source;
use hola_bytecode::OpCode;

#[test]
fn compiles_a_single_unnamed_program_with_a_warning() {
    let compiled = compile_source(r#"Program { ConsoleOut { text: "Hello" } }"#).unwrap();

    assert_eq!(compiled.programs.len(), 1);
    assert_eq!(compiled.programs[0].name, None);
    assert_eq!(compiled.warnings.len(), 1);
    assert!(compiled.warnings[0].contains("cannot be selected with --program"));
    assert!(matches!(
        compiled.programs[0].module.instructions.last(),
        Some(OpCode::Halt)
    ));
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

    let instructions = &compiled.programs[0].module.instructions;
    assert!(instructions
        .iter()
        .any(|instruction| matches!(instruction, OpCode::Add { .. })));
    assert!(instructions.iter().any(
        |instruction| matches!(instruction, OpCode::CallHost { name, .. } if name == "ConsoleOut")
    ));
}
