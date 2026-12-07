//! (kirin) Rust v0 names in Mach-O. The platform's underscore turns `_R…`
//! into `__R…` there, a spelling [`super::skip`] did not admit, so those
//! names stayed mangled (`__RNvNtCs…_4core9panicking9panic_fmt`) while ELF's
//! were demangled. `rustc_demangle` reads both spellings.

/// A well-formed v0 name with Mach-O's underscore. C reserves names that
/// begin with two underscores, so one that also parses as v0 is Rust's.
pub(super) fn is_v0(raw: &str) -> bool {
    raw.starts_with("__R") && rustc_demangle::try_demangle(raw).is_ok()
}

#[cfg(test)]
mod tests {
    use super::super::{demangle_name, demangle_raw};

    #[test]
    fn mach_o_v0_names_read_as_elf_ones_do() {
        for (macho, name) in [
            ("__RNvNtCsaHfKWZq67oM_4core9panicking9panic_fmt", "core::panicking::panic_fmt"),
            ("__RNvCs6dWlJzLIJ2Z_7___rustc17rust_begin_unwind", "__rustc::rust_begin_unwind"),
        ] {
            assert_eq!(demangle_name(macho).as_deref(), Some(name), "{macho}");
            assert_eq!(demangle_name(&macho[1..]).as_deref(), Some(name), "{macho}");
            assert_eq!(demangle_raw(macho), demangle_raw(&macho[1..]), "{macho}");
        }
    }

    #[test]
    fn other_double_underscore_names_stay() {
        for raw in ["__Runtime", "__RC4_set_key", "__R"] {
            assert_eq!(demangle_name(raw), None, "{raw}");
        }
    }
}
