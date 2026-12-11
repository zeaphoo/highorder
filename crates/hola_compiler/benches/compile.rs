//! Compiler throughput on parsed documents.
//!
//! Parsing is benchmarked separately in `hola_parser/benches/parse.rs`; this
//! target measures lowering only, with the AST built once per benchmark.

use criterion::{criterion_group, criterion_main, Criterion};
use hola_compiler::{compile_checked, FunctionRegistry};
use hola_parser::parser::Parser;

fn program(commands: usize) -> String {
    let mut source = String::from("Program {\n");
    for _ in 0..commands {
        source.push_str("    ConsoleOut { text: \"hello\" }\n");
    }
    source.push_str("}\n");
    source
}

fn benches(criterion: &mut Criterion) {
    let registry = FunctionRegistry::unchecked();
    let small = Parser::new(&program(100)).parse().expect("valid source");
    let large = Parser::new(&program(1_000)).parse().expect("valid source");

    criterion.bench_function("compile_100_commands", |b| {
        b.iter(|| compile_checked(&small, &registry).expect("valid lowering"))
    });
    criterion.bench_function("compile_1000_commands", |b| {
        b.iter(|| compile_checked(&large, &registry).expect("valid lowering"))
    });
}

criterion_group!(benches_group, benches);
criterion_main!(benches_group);
