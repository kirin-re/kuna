//! (kirin) `kuna demangle`: names demangled as the engine names a program's
//! own symbols.
//!
//! Kirin reads a container's imports and exports itself, so their names are
//! the linker's (`__ZNSt3__14coutE`), while the engine's function names are
//! demangled (`std::__1::cout`). This gives Kirin the engine's spelling for
//! any name without loading a program: one name per line on stdin, and on
//! stdout a JSON array holding, in the same order, each name demangled by
//! `demangle::demangle_name` (C++ Itanium and MSVC, Rust legacy and v0,
//! Swift; name-only, as the engine names functions), or `null` where the
//! name is not mangled or does not demangle.

use std::io::{BufRead, Write};

/// Each of `names` demangled, or `None`.
pub(crate) fn demangle_all<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<Option<String>> {
    names
        .into_iter()
        .map(kuna_analysis::demangle::demangle_name)
        .collect()
}

pub(crate) fn run(argv: &[String]) -> i32 {
    if argv.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("kuna demangle < NAMES   # one name per line; prints a JSON array, null where a name is not mangled");
        return 0;
    }
    if let Some(arg) = argv.first() {
        eprintln!("kuna demangle: unexpected argument {arg}; names are read from stdin");
        return 2;
    }
    let names: Vec<String> = match std::io::stdin().lock().lines().collect() {
        Ok(names) => names,
        Err(error) => {
            eprintln!("kuna demangle: reading names: {error}");
            return 1;
        }
    };
    let demangled = demangle_all(names.iter().map(|name| name.trim_end_matches('\r')));
    let mut out = std::io::stdout().lock();
    let written = serde_json::to_writer(&mut out, &demangled)
        .map_err(std::io::Error::from)
        .and_then(|()| writeln!(out));
    match written {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("kuna demangle: writing: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::demangle_all;

    #[test]
    fn names_are_demangled_in_order_or_left_null() {
        assert_eq!(
            demangle_all([
                "__ZNSt3__14coutE",
                "_ZNSt3__14coutE",
                "printf",
                "_printf",
                "",
                "_RNvNtCs1234_4core9panicking9panic_fmt",
                "?foo@Bar@@QEAAXXZ",
            ]),
            [
                Some("std::__1::cout".to_owned()),
                Some("std::__1::cout".to_owned()),
                None,
                None,
                None,
                Some("core::panicking::panic_fmt".to_owned()),
                Some("Bar::foo".to_owned()),
            ]
        );
    }
}
