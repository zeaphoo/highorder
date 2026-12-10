use hola_bytecode::inst::{InstArithmeticOp, InstOp, InstValue, Kind};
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

#[test]
fn a_call_is_lowered_to_the_hash_of_its_dotted_name() {
    // The compiler knows no function names: `len` is hashed into a `Call` and
    // the runtime decides whether anything answers to it, exactly like a
    // command. That is what lets a host add `fn.today` without touching this.
    let compiled = compile_source(
        r#"
Program {
    locals: { tags: ["a", "b"] }
    ConsoleOut { text: {{ len(locals.tags) }} }
}
"#,
    )
    .unwrap();

    let unit = &compiled.programs[0].unit;
    let hashes = unit
        .iter_instructions()
        .filter_map(|(_, inst)| match inst.kind {
            Kind::Call { hash, .. } => Some(hash),
            _ => None,
        })
        .collect::<Vec<_>>();

    assert!(hashes.contains(&Hash::type_hash(["len"])));
    assert!(hashes.contains(&Hash::type_hash(["ConsoleOut"])));

    // The name is recorded so a failure at the call site reads as a name.
    assert_eq!(unit.name(Hash::type_hash(["len"])), Some("len"));
}

#[test]
fn a_call_does_not_get_an_implicit_await() {
    // A call is a pure function returning a value; only a *command* may be
    // asynchronous, so only a command is followed by `Await`.
    let compiled = compile_source(
        r#"
Program {
    ConsoleOut { text: {{ str(len([1, 2])) }} }
}
"#,
    )
    .unwrap();

    let kinds = compiled.programs[0]
        .unit
        .iter_instructions()
        .map(|(_, inst)| inst.kind)
        .collect::<Vec<_>>();

    let calls = kinds
        .iter()
        .enumerate()
        .filter(|(_, kind)| matches!(kind, Kind::Call { .. }))
        .collect::<Vec<_>>();

    // `str`, `len` and `ConsoleOut`, in that order of appearance.
    assert_eq!(calls.len(), 3);

    for (index, kind) in calls {
        let Kind::Call { hash, .. } = kind else {
            unreachable!()
        };

        if *hash == Hash::type_hash(["ConsoleOut"]) {
            assert!(matches!(kinds[index + 1], Kind::Await { .. }));
        } else {
            assert!(
                !matches!(kinds[index + 1], Kind::Await { .. }),
                "`{hash}` is pure and should not be awaited"
            );
        }
    }
}

#[test]
fn a_call_that_is_not_a_name_is_a_compile_error() {
    let error = compile_source(r#"Program { ConsoleOut { text: {{ [len][0](1) }} } }"#)
        .expect_err("only a name or a dotted name may be called");

    assert!(
        error.to_string().contains("can be called"),
        "unexpected message: {error}"
    );
}

#[test]
fn an_optional_get_is_a_checked_access() {
    // `a?.b` fills the slot with `null` first, then only overwrites it when the
    // base is not `null` (`expressions.md` §5.2).
    let compiled = compile_source(
        r#"
Program {
    locals: { user: { name: "Hola" } }
    ConsoleOut { text: {{ locals.user?.name }} }
}
"#,
    )
    .unwrap();

    let kinds = compiled.programs[0]
        .unit
        .iter_instructions()
        .map(|(_, inst)| inst.kind)
        .collect::<Vec<_>>();

    let jump = kinds
        .iter()
        .position(|kind| matches!(kind, Kind::JumpIfNull { .. }))
        .expect("the access is skipped when the base is null");

    assert!(
        matches!(
            kinds[jump - 1],
            Kind::Store {
                value: InstValue::Null,
                ..
            }
        ),
        "the slot is filled with null first: {:?}",
        kinds[jump - 1]
    );
    assert!(
        matches!(kinds[jump + 1], Kind::ObjectIndexGetAt { .. }),
        "the guard falls through to the ordinary access: {:?}",
        kinds[jump + 1]
    );
}

#[test]
fn a_slice_is_lowered_with_only_the_bounds_it_has() {
    for (source, want_start, want_end) in [
        ("list[1:3]", true, true),
        ("list[1:]", true, false),
        ("list[:3]", false, true),
        ("list[:]", false, false),
    ] {
        let compiled = compile_source(&format!(
            r#"Program {{ locals: {{ list: [1, 2, 3] }} ConsoleOut {{ text: {{{{ locals.{source} }}}} }} }}"#
        ))
        .unwrap();

        let slice = compiled.programs[0]
            .unit
            .iter_instructions()
            .map(|(_, inst)| inst.kind)
            .find_map(|kind| match kind {
                Kind::IndexSlice { start, end, .. } => Some((start, end)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{source} should lower to a slice"));

        assert_eq!(slice.0.is_some(), want_start, "{source}");
        assert_eq!(slice.1.is_some(), want_end, "{source}");
    }
}

#[test]
fn a_compile_error_carries_a_span_which_renders_as_line_and_column() {
    // The parser records spans; the compiler keeps them so a message can say
    // where instead of only what.
    let source = "Program {\n    locals: {\n        a: {{ nope }}\n    }\n}\n";
    let error = compile_source(source).expect_err("`nope` is not a variable");

    assert_eq!(error.render(source), "3:15: unknown variable `nope`");
}

#[test]
fn a_problem_with_a_whole_object_still_points_at_it() {
    let source = "Program {\n    locals: 1\n}\n";
    let error = compile_source(source).expect_err("locals must be an object");

    assert!(
        error
            .render(source)
            .starts_with("2:13: Program.locals must be an object"),
        "{}",
        error.render(source)
    );
}

#[test]
fn a_call_to_something_nobody_implements_is_a_compile_error() {
    // The registry is what the host declares it installs, so this is caught
    // where it is written rather than the first time the line runs.
    let registry = hola_compiler::FunctionRegistry::new()
        .allow("ConsoleOut")
        .allow("len");

    let error = hola_compiler::compile_source_with(
        r#"Program { ConsoleOut { text: {{ fn.now() }} } }"#,
        &registry,
    )
    .expect_err("nothing implements fn.now here");

    let rendered = error.render(r#"Program { ConsoleOut { text: {{ fn.now() }} } }"#);

    // The call itself: `fn.now`, not the property which contains it.
    assert_eq!(rendered, "1:33: no function named `fn.now`");
}

#[test]
fn a_command_nobody_implements_is_a_compile_error_with_a_suggestion() {
    let registry = hola_compiler::FunctionRegistry::new().allow("ConsoleOut");
    let source = "Program {\n    ConsoleOutt { text: \"x\" }\n}\n";

    let error = hola_compiler::compile_source_with(source, &registry).expect_err("typo");

    assert!(
        error.message.contains("no function named `ConsoleOutt`")
            && error.message.contains("ConsoleOut"),
        "{}",
        error.message
    );
}

#[test]
fn a_declared_function_is_accepted() {
    let registry = hola_compiler::FunctionRegistry::new()
        .allow("ConsoleOut")
        .allow("fn.now");

    hola_compiler::compile_source_with(
        r#"Program { ConsoleOut { text: {{ fn.now() }} } }"#,
        &registry,
    )
    .expect("the host declared both");
}

#[test]
fn a_data_process_is_gone_and_says_so() {
    // It never had semantics of its own: commands already run in document
    // order. A file written with one gets a message which says what to do.
    let source = "Program { DataProcess { ConsoleOut { text: \"x\" } } }";
    let error = compile_source(source).expect_err("DataProcess was removed");

    assert!(error.message.contains("was removed"), "{}", error.message);
}

#[test]
fn a_command_cannot_hold_another_command() {
    // The children of a command used to be skipped, so this printed "outer"
    // and the inner call simply did not exist.
    let source =
        "Program {\n    ConsoleOut { text: \"outer\" ConsoleOut { text: \"inner\" } }\n}\n";
    let error = compile_source(source).expect_err("nested commands are not a thing");

    assert!(
        error.message.contains("cannot contain"),
        "{}",
        error.message
    );
}

#[test]
fn an_object_used_as_a_value_cannot_hold_commands() {
    // Same silence in value position: the object was built from its properties
    // and the children were dropped.
    let source = "Program {\n    locals: { o: { Child { a: 1 } } }\n}\n";
    let error = compile_source(source).expect_err("that child goes nowhere");

    assert!(
        error.message.contains("cannot contain `Child`"),
        "{}",
        error.message
    );
}

#[test]
fn a_type_name_which_is_not_a_type_is_a_compile_error() {
    // `is` answers `false` for an unknown name, so without this check a typo
    // would silently be false for ever.
    let source = "Program { ConsoleOut { text: {{ 1 is integerr }} } }\n";
    let error = compile_source(source).expect_err("not a type name");

    assert!(
        error.message.contains("unknown type name `integerr`"),
        "{}",
        error.message
    );
}

#[test]
fn is_and_as_lower_to_the_type_instructions() {
    let compiled = compile_source(r#"Program { ConsoleOut { text: {{ 1 is int }} } }"#).unwrap();

    let kinds = compiled.programs[0]
        .unit
        .iter_instructions()
        .map(|(_, inst)| inst.kind)
        .collect::<Vec<_>>();

    assert!(kinds
        .iter()
        .any(|kind| matches!(kind, Kind::Op { op: InstOp::Is, .. })));

    // The type name is a string value, so the instruction compares against an
    // ordinary operand rather than an immediate.
    assert!(kinds.iter().any(|kind| matches!(kind, Kind::String { .. })));
}

#[test]
fn two_values_without_an_operator_do_not_compile() {
    // `{{ 1 2 }}` used to evaluate to 1: the parser dropped the rest.
    let error = compile_source("Program { a: {{ 1 2 }} }").expect_err("that is not one expression");

    assert!(
        error.message.contains("after the expression"),
        "{}",
        error.message
    );
}

#[test]
fn as_needs_a_concrete_type() {
    // `as number` used to mean `as float`, which reads as "1" either way.
    let source = "Program { ConsoleOut { text: {{ 1 as number }} } }\n";
    let error = compile_source(source).expect_err("`number` is a predicate");

    assert!(
        error.message.contains("`as` needs a concrete type"),
        "{}",
        error.message
    );

    // Asking is still fine.
    compile_source("Program { ConsoleOut { text: {{ 1 is number }} } }")
        .expect("`is number` asks a question");
}

#[test]
fn instructions_carry_a_source_position() {
    // A runtime error has only the instruction pointer; the compiler is the
    // last place which knows which file and byte range that pointer came from.
    let source = "Program {\n    ConsoleOut { text: {{ 1 / 0 }} }\n}\n";
    let compiled = hola_compiler::compile_source_named_with(
        source,
        "case.hola",
        &hola_compiler::FunctionRegistry::unchecked(),
    )
    .unwrap();

    let unit = &compiled.programs[0].unit;
    assert_eq!(unit.source_name(0), Some("case.hola"));
    assert_eq!(
        unit.debug_info().unwrap().spans().len(),
        unit.instructions_len(),
        "every instruction should have an explicit span"
    );

    let positions = (0..unit.instructions_len())
        .filter_map(|ip| unit.span_at_with_file(ip))
        .map(|(file, span)| unit.source_position(file, span).unwrap())
        .collect::<Vec<_>>();

    assert!(
        positions
            .iter()
            .any(|(line, column)| *line == 2 && *column >= 24),
        "expected an instruction on line 2 at or after the expression, got {positions:?}"
    );
}

#[test]
fn bigint_and_decimal_literals_go_through_the_constant_pool() {
    let source = r#"Program { ConsoleOut { text: {{ str(99999999999999999999 + 12.50) }} } }"#;
    let compiled = hola_compiler::compile_source(source).unwrap();
    let unit = &compiled.programs[0].unit;

    let mut found = Vec::new();

    for ip in 0..unit.instructions_len() {
        if let Some((inst, _)) = unit.instruction_at(ip).unwrap() {
            if let Kind::Constant { hash, .. } = inst.kind {
                found.push(unit.constant(&hash).expect("a constant").clone());
            }
        }
    }

    assert!(
        found
            .iter()
            .any(|value| matches!(value, hola_bytecode::const_value::ConstValue::BigInt(_))),
        "expected a BigInt constant, got {found:?}"
    );
    assert!(
        found
            .iter()
            .any(|value| matches!(value, hola_bytecode::const_value::ConstValue::Decimal(_))),
        "expected a Decimal constant, got {found:?}"
    );
}

#[test]
fn a_pattern_literal_over_four_kib_is_a_compile_error() {
    let pattern = "a".repeat(4097);
    let source = format!(
        "Program {{ ConsoleOut {{ text: {{{{ str(matches(\"a\", \"{pattern}\")) }}}} }} }}"
    );

    let error = hola_compiler::compile_source(&source).expect_err("the pattern is too long");
    assert_eq!(error.message, "pattern_too_long");
}
