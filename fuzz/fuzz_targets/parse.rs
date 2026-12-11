#![no_main]

use libfuzzer_sys::fuzz_target;
use hola_parser::parser::Parser;

fuzz_target!(|data: &[u8]| {
    if let Ok(source) = std::str::from_utf8(data) {
        let _ = Parser::new(source).parse();
    }
});
