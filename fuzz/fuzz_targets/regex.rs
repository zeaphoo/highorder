#![no_main]

use libfuzzer_sys::fuzz_target;
use hola_bytecode::regex;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    // Split on a NUL so one input exercises both a pattern and an input.
    let (pattern, input) = text.split_once('\0').unwrap_or((text, ""));
    let _ = regex::validate(pattern);
    let _ = regex::is_match(pattern, input);
});
