//! Benchmarks for the machine itself.
//!
//! rune has `benches/` (criterion, plus a comparison against rhai); HOLA starts
//! with a baseline for the paths its document model actually uses:
//!
//! - `arith`: a tight integer loop (the interpreter's dispatch cost),
//! - `object`: writing and reading an object field (HOLA's bread and butter),
//! - `index`: reading a list by index,
//! - `call`: entering and returning from a call frame,
//! - `iter`: one `IterNext` loop over a list,
//! - `string`: concatenating strings.
//!
//! Each benchmark builds its unit once and then runs a fresh machine per
//! iteration, which is what a host does per program.
//!
//! Run with `cargo bench -p hola_vm`.

use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};

use hola_bytecode::inst::{Address, Inst, InstArithmeticOp, InstOp, InstValue, Kind, Output};
use hola_bytecode::unit::{Call, Unit, UnitFn};
use hola_bytecode::value::Value;
use hola_core::Hash;
use hola_vm::Vm;

/// A minimal assembler, so the benchmarks do not depend on the test helpers.
struct Asm {
    unit: Unit,
}

impl Asm {
    fn new() -> Self {
        Self { unit: Unit::new() }
    }

    fn ip(&self) -> usize {
        self.unit.instructions_len()
    }

    fn emit(&mut self, kind: Kind) -> usize {
        let ip = self.ip();
        self.unit.push_instruction(Inst::new(kind));
        ip
    }

    fn store_int(&mut self, value: i64, out: usize) {
        self.emit(Kind::Store {
            value: InstValue::Signed(value),
            out: Output::keep(Address::new(out)),
        });
    }

    fn function(&mut self, name: &str, args: usize) -> Hash {
        let hash = Hash::type_hash([name]);
        self.unit.insert_function(
            hash,
            UnitFn::Offset {
                offset: self.ip(),
                call: Call::Immediate,
                args,
                captures: None,
            },
        );
        hash
    }

    fn entry(&mut self, hash: Hash) {
        self.unit.insert_entry(hash, hash);
    }
}

fn run(unit: &Arc<Unit>) -> Value {
    let mut vm = Vm::without_runtime(Arc::clone(unit));
    vm.execute(["main"], []).expect("program should run")
}

/// `sum = 0; for i in 0..iterations { sum += i }`
fn arithmetic_unit(iterations: i64) -> Arc<Unit> {
    let mut asm = Asm::new();
    let main = asm.function("main", 0);

    let loop_start = asm.ip();

    asm.emit(Kind::Allocate { size: 4 });
    asm.store_int(0, 0); // sum
    asm.store_int(0, 1); // i

    let body = asm.ip();
    asm.store_int(iterations, 2);
    asm.emit(Kind::Op {
        op: InstOp::Lt,
        a: Address::new(1),
        b: Address::new(2),
        out: Output::keep(Address::new(3)),
    });
    let exit_jump = asm.ip();
    asm.emit(Kind::JumpIfNot {
        cond: Address::new(3),
        jump: usize::MAX,
    });

    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::ZERO,
        b: Address::new(1),
        out: Output::keep(Address::ZERO),
    });
    asm.store_int(1, 3);
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::new(1),
        b: Address::new(3),
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::Jump { jump: body });

    let end = asm.ip();
    asm.unit.replace_instruction(
        exit_jump,
        Inst::new(Kind::JumpIfNot {
            cond: Address::new(3),
            jump: end,
        }),
    );
    asm.emit(Kind::Return {
        addr: Address::ZERO,
    });

    let _ = loop_start;
    asm.entry(main);
    Arc::new(asm.unit)
}

/// `object = {}; for i in 0..iterations { object["n"] = i; sum += object["n"] }`
fn object_unit(iterations: i64) -> Arc<Unit> {
    let mut asm = Asm::new();
    let main = asm.function("main", 0);

    let key = asm.unit.insert_object_keys(vec!["n".to_owned()]);
    let empty = asm.unit.insert_object_keys(vec![]);

    asm.emit(Kind::Allocate { size: 6 });
    asm.emit(Kind::Object {
        addr: Address::ZERO,
        slot: empty,
        out: Output::keep(Address::ZERO),
    });
    asm.store_int(0, 1); // sum
    asm.store_int(0, 2); // i
    asm.store_int(iterations, 3);

    let body = asm.ip();
    asm.emit(Kind::Op {
        op: InstOp::Lt,
        a: Address::new(2),
        b: Address::new(3),
        out: Output::keep(Address::new(4)),
    });
    let exit_jump = asm.ip();
    asm.emit(Kind::JumpIfNot {
        cond: Address::new(4),
        jump: usize::MAX,
    });

    // object["n"] = i
    asm.store_int(0, 5);
    asm.emit(Kind::ObjectIndexSet {
        target: Address::ZERO,
        slot: key,
        index: 0,
        value: Address::new(2),
    });
    let _ = 5;

    // sum += object["n"]
    asm.emit(Kind::ObjectIndexGetAt {
        addr: Address::ZERO,
        slot: key,
        index: 0,
        out: Output::keep(Address::new(5)),
    });
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::new(1),
        b: Address::new(5),
        out: Output::keep(Address::new(1)),
    });

    asm.store_int(1, 5);
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::new(2),
        b: Address::new(5),
        out: Output::keep(Address::new(2)),
    });
    asm.emit(Kind::Jump { jump: body });

    let end = asm.ip();
    asm.unit.replace_instruction(
        exit_jump,
        Inst::new(Kind::JumpIfNot {
            cond: Address::new(4),
            jump: end,
        }),
    );
    asm.emit(Kind::Return {
        addr: Address::new(1),
    });

    asm.entry(main);
    Arc::new(asm.unit)
}

/// `list = [0, 1, .., 99]; for i in 0..iterations { sum += list[i % 100] }`
fn list_index_unit(iterations: i64) -> Arc<Unit> {
    let mut asm = Asm::new();
    let main = asm.function("main", 0);

    const LEN: usize = 100;

    asm.emit(Kind::Allocate { size: LEN + 6 });

    for index in 0..LEN {
        asm.store_int(index as i64, index);
    }

    asm.emit(Kind::Vec {
        addr: Address::ZERO,
        count: LEN,
        out: Output::keep(Address::new(LEN)),
    });

    asm.store_int(0, LEN + 1); // sum
    asm.store_int(0, LEN + 2); // i
    asm.store_int(iterations, LEN + 3);
    asm.store_int(LEN as i64, LEN + 4); // modulus

    let body = asm.ip();
    asm.emit(Kind::Op {
        op: InstOp::Lt,
        a: Address::new(LEN + 2),
        b: Address::new(LEN + 3),
        out: Output::keep(Address::new(LEN + 5)),
    });
    let exit_jump = asm.ip();
    asm.emit(Kind::JumpIfNot {
        cond: Address::new(LEN + 5),
        jump: usize::MAX,
    });

    // i % 100
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Rem,
        a: Address::new(LEN + 2),
        b: Address::new(LEN + 4),
        out: Output::keep(Address::new(LEN + 5)),
    });
    asm.emit(Kind::IndexGet {
        target: Address::new(LEN),
        index: Address::new(LEN + 5),
        out: Output::keep(Address::new(LEN + 5)),
    });
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::new(LEN + 1),
        b: Address::new(LEN + 5),
        out: Output::keep(Address::new(LEN + 1)),
    });

    asm.store_int(1, LEN + 5);
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::new(LEN + 2),
        b: Address::new(LEN + 5),
        out: Output::keep(Address::new(LEN + 2)),
    });
    asm.emit(Kind::Jump { jump: body });

    let end = asm.ip();
    asm.unit.replace_instruction(
        exit_jump,
        Inst::new(Kind::JumpIfNot {
            cond: Address::new(LEN + 5),
            jump: end,
        }),
    );
    asm.emit(Kind::Return {
        addr: Address::new(LEN + 1),
    });

    asm.entry(main);
    Arc::new(asm.unit)
}

/// `for i in 0..iterations { sum += add_one(i) }`
fn call_unit(iterations: i64) -> Arc<Unit> {
    let mut asm = Asm::new();
    let main = asm.function("main", 0);

    asm.emit(Kind::Allocate { size: 5 });
    asm.store_int(0, 0); // sum
    asm.store_int(0, 1); // i
    asm.store_int(iterations, 2);

    let body = asm.ip();
    asm.emit(Kind::Op {
        op: InstOp::Lt,
        a: Address::new(1),
        b: Address::new(2),
        out: Output::keep(Address::new(3)),
    });
    let exit_jump = asm.ip();
    asm.emit(Kind::JumpIfNot {
        cond: Address::new(3),
        jump: usize::MAX,
    });

    let add_one = Hash::type_hash(["add_one"]);
    asm.emit(Kind::Call {
        hash: add_one,
        addr: Address::new(1),
        args: 1,
        out: Output::keep(Address::new(4)),
    });
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::ZERO,
        b: Address::new(4),
        out: Output::keep(Address::ZERO),
    });

    asm.store_int(1, 3);
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::new(1),
        b: Address::new(3),
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::Jump { jump: body });

    let end = asm.ip();
    asm.unit.replace_instruction(
        exit_jump,
        Inst::new(Kind::JumpIfNot {
            cond: Address::new(3),
            jump: end,
        }),
    );
    asm.emit(Kind::Return {
        addr: Address::ZERO,
    });

    let add_one = asm.function("add_one", 1);
    asm.emit(Kind::Allocate { size: 2 });
    asm.store_int(1, 1);
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::ZERO,
        b: Address::new(1),
        out: Output::keep(Address::ZERO),
    });
    asm.emit(Kind::Return {
        addr: Address::ZERO,
    });
    let _ = add_one;

    asm.entry(main);
    Arc::new(asm.unit)
}

/// `list = [..]; for value in list { sum += value }`
fn iter_unit() -> Arc<Unit> {
    let mut asm = Asm::new();
    let main = asm.function("main", 0);

    const LEN: usize = 100;

    asm.emit(Kind::Allocate { size: LEN + 6 });

    for index in 0..LEN {
        asm.store_int(index as i64, index);
    }

    asm.emit(Kind::Vec {
        addr: Address::ZERO,
        count: LEN,
        out: Output::keep(Address::new(LEN)),
    });

    // The iterator for the list.
    asm.emit(Kind::CallAssociated {
        hash: hola_core::Protocol::INTO_ITER.hash,
        addr: Address::new(LEN),
        args: 1,
        out: Output::keep(Address::new(LEN + 1)),
    });

    asm.store_int(0, LEN + 2); // sum

    let body = asm.ip();
    asm.emit(Kind::CallAssociated {
        hash: hola_core::Protocol::NEXT.hash,
        addr: Address::new(LEN + 1),
        args: 1,
        out: Output::keep(Address::new(LEN + 3)),
    });
    let iter_next = asm.ip();
    asm.emit(Kind::IterNext {
        addr: Address::new(LEN + 3),
        jump: usize::MAX,
        out: Output::keep(Address::new(LEN + 4)),
    });
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::new(LEN + 2),
        b: Address::new(LEN + 4),
        out: Output::keep(Address::new(LEN + 2)),
    });
    asm.emit(Kind::Jump { jump: body });

    let end = asm.ip();
    asm.unit.replace_instruction(
        iter_next,
        Inst::new(Kind::IterNext {
            addr: Address::new(LEN + 3),
            jump: end,
            out: Output::keep(Address::new(LEN + 4)),
        }),
    );
    asm.emit(Kind::Return {
        addr: Address::new(LEN + 2),
    });

    asm.entry(main);
    Arc::new(asm.unit)
}

/// `for i in 0..iterations { s = "a" + "b" }`
fn string_unit(iterations: i64) -> Arc<Unit> {
    let mut asm = Asm::new();
    let main = asm.function("main", 0);

    let a = asm.unit.insert_string("a");
    let b = asm.unit.insert_string("b");

    asm.emit(Kind::Allocate { size: 5 });
    asm.store_int(0, 0); // i
    asm.store_int(iterations, 1);

    let body = asm.ip();
    asm.emit(Kind::Op {
        op: InstOp::Lt,
        a: Address::new(0),
        b: Address::new(1),
        out: Output::keep(Address::new(2)),
    });
    let exit_jump = asm.ip();
    asm.emit(Kind::JumpIfNot {
        cond: Address::new(2),
        jump: usize::MAX,
    });

    asm.emit(Kind::String {
        slot: a,
        out: Output::keep(Address::new(3)),
    });
    asm.emit(Kind::String {
        slot: b,
        out: Output::keep(Address::new(4)),
    });
    asm.emit(Kind::StringConcat {
        addr: Address::new(3),
        len: 2,
        size_hint: 2,
        out: Output::keep(Address::new(3)),
    });

    asm.store_int(1, 2);
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::ZERO,
        b: Address::new(2),
        out: Output::keep(Address::ZERO),
    });
    asm.emit(Kind::Jump { jump: body });

    let end = asm.ip();
    asm.unit.replace_instruction(
        exit_jump,
        Inst::new(Kind::JumpIfNot {
            cond: Address::new(2),
            jump: end,
        }),
    );
    asm.emit(Kind::Return {
        addr: Address::ZERO,
    });

    asm.entry(main);
    Arc::new(asm.unit)
}

fn benchmarks(c: &mut Criterion) {
    let arithmetic = arithmetic_unit(10_000);
    c.bench_function("arith/sum-10k", |b| b.iter(|| run(&arithmetic)));

    let object = object_unit(10_000);
    c.bench_function("object/read-write-10k", |b| b.iter(|| run(&object)));

    let index = list_index_unit(10_000);
    c.bench_function("index/list-10k", |b| b.iter(|| run(&index)));

    let calls = call_unit(10_000);
    c.bench_function("call/frame-10k", |b| b.iter(|| run(&calls)));

    let iter = iter_unit();
    c.bench_function("iter/list-100", |b| b.iter(|| run(&iter)));

    let string = string_unit(10_000);
    c.bench_function("string/concat-10k", |b| b.iter(|| run(&string)));

    // A machine per run, to show what setup costs relative to execution.
    let unit = arithmetic_unit(1);
    c.bench_function("vm/new+run-empty", |b| b.iter(|| run(&unit)));
}

criterion_group!(benches, benchmarks);
criterion_main!(benches);
