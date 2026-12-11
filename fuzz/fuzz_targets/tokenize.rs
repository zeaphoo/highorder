#![no_main]

use libfuzzer_sys::fuzz_target;
use hola_parser::tokenizer::Tokenizer;

fuzz_target!(|data: &[u8]| {
    if let Ok(source) = std::str::from_utf8(data) {
        let _ = Tokenizer::new(source).count();
    }
});
