#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use hola_compiler::compile_root;
use hola_parser::parser::Parser;
use hola_vm::{Budget, Vm};

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(ast) = Parser::new(source).parse() else {
        return;
    };
    let Ok(compiled) = compile_root(&ast) else {
        return;
    };

    if let Some(program) = compiled.programs.into_iter().next() {
        let entry = program.entry().to_owned();
        let unit = Arc::new(program.unit);

        // Bounded: a fuzzer must not hang on an accidental infinite loop.
        let mut vm = Vm::without_runtime(unit).with_budget(Budget::new(10_000));
        let _ = vm.execute([entry.as_str()], []);
    }
});
