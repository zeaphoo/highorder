#![no_main]

use libfuzzer_sys::fuzz_target;
use hola_compiler::compile_root;
use hola_parser::parser::Parser;

fuzz_target!(|data: &[u8]| {
    if let Ok(source) = std::str::from_utf8(data) {
        if let Ok(ast) = Parser::new(source).parse() {
            // The unchecked registry is deliberate: the parser already
            // accepted the source, and this target is about lowering, not
            // host names.
            let _ = compile_root(&ast);
        }
    }
});
