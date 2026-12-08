//! What a program may call, in one place.
//!
//! A call site is checked while compiling, so `fn.nope` or a command nobody
//! implements fails where it is written rather than the first time that line
//! runs. The list must match what the host actually installs, or the check is
//! worse than none — it would reject working programs.
//!
//! Kept honest by construction: every name comes from the same const the
//! installer registers from (`hola_system::NAMES`, `hola_http::NAMES`,
//! `hola_bytecode::builtins::names`), and each of those modules has a test
//! asserting that its `install` registers exactly the names it declares.

use hola_compiler::FunctionRegistry;

/// Everything this application can install: the builtin functions, the console
/// commands, and the network command.
///
/// The compiler's check and the runtime's context both come from here, so
/// `run` and `serve` cannot drift apart, and a module which adds an object
/// updates its own `NAMES` rather than this file.
pub fn standard() -> FunctionRegistry {
    FunctionRegistry::new()
        .allow_all(hola_bytecode::builtins::names())
        .allow_all(hola_system::NAMES.iter().copied())
        .allow_all(hola_http::NAMES.iter().copied())
}

/// The standard set without the network: a host which does not link
/// `hola_http` must not accept `Fetch`.
pub fn without_http() -> FunctionRegistry {
    FunctionRegistry::new()
        .allow_all(hola_bytecode::builtins::names())
        .allow_all(hola_system::NAMES.iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standard_set_names_what_is_installed() {
        let names = standard().iter().map(ToOwned::to_owned).collect::<Vec<_>>();

        // The functions a program may call are exactly the installed ones: the
        // installers' own tests pin the other half of that claim.
        for wanted in [
            "len",
            "fn.len",
            "coalesce",
            "ConsoleOut",
            "ConsoleInput",
            "Fetch",
        ] {
            assert!(
                names.iter().any(|name| name == wanted),
                "`{wanted}` is missing"
            );
        }

        assert!(!names.iter().any(|name| name == "fn.now"));
    }

    #[test]
    fn a_host_without_the_network_does_not_declare_fetch() {
        assert!(!without_http().allows("Fetch"));
        assert!(without_http().allows("ConsoleOut"));
    }
}
