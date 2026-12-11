//! Parser throughput on the shapes a document actually has.
//!
//! Run with `cargo bench -p hola_parser`; compare a saved baseline with
//! `--baseline <name>` (`docs/hola/hardening.md`).

use criterion::{criterion_group, criterion_main, Criterion};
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
    let small = program(100);
    let large = program(5_000);

    criterion.bench_function("parse_100_commands", |b| {
        b.iter(|| Parser::new(&small).parse().expect("valid source"))
    });
    criterion.bench_function("parse_5000_commands", |b| {
        b.iter(|| Parser::new(&large).parse().expect("valid source"))
    });
}

criterion_group!(benches_group, benches);
criterion_main!(benches_group);
