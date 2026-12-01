//! (kirin) Naming a constant: a `format` directive whose format word is
//! `equate:<names>` binds the constant to an equate Symbol named `<names>`
//! with no display format, which the printer shows as those names
//! (`kuna_decomp::printc::kirin_equate`): one identifier, several joined by
//! `|`, optionally after `~` (`READ|WRITE`, `~EXEC`). A caller such as Kirin
//! chooses the names, for instance an enum's members for the constant's value.
//! The format word `char:ascii` likewise names the Symbol, and the printer
//! spells the constant as an ASCII character literal that is valid source in
//! the output language (`printc::kirin_equate::char_literal`).
//! A child of `kuna_constformat`, whose directive and lookup it shares.

use kuna_decomp::database::SymbolId;
use kuna_decomp::printc::kirin_equate::parse;
use kuna_decomp::varmap::ScopeLocal;

const PREFIX: &str = "equate:";

/// The names a format word gives, when it is an equate's.
pub fn names(word: &str) -> Option<&str> {
    word.strip_prefix(PREFIX)
        .filter(|names| parse(names).is_some())
}

/// Whether the format word is one of the fork's (`equate:`, `char:`).
pub fn kirin_word(word: &str) -> bool {
    names(word).is_some() || encoding(word).is_some()
}

/// Whether the format word asks for a character literal.
fn encoding(word: &str) -> Option<&str> {
    (word == kuna_decomp::printc::kirin_equate::CHAR).then_some(word)
}

/// The Symbol name a fork word gives: the equate's names, or the word itself
/// for a character literal.
fn symbol_name(word: &str) -> Option<&str> {
    names(word).or_else(|| encoding(word))
}

/// Refuse `char:ascii` for a constant the output language has no valid
/// character literal for (not ASCII; wider than a byte in Rust).
pub(super) fn check(
    fd: &kuna_decomp::funcdata::Funcdata,
    arch: &kuna_decomp::architecture::Architecture,
    chosen: &[kuna_decomp::context::VarnodeId],
    word: &str,
) -> Result<(), String> {
    use kuna_decomp::kuna_lang::OutLang;
    use kuna_decomp::printc::kirin_equate::char_literal;
    if encoding(word).is_none() {
        return Ok(());
    }
    let language = OutLang::from_print_name(arch.print().get_name()).unwrap_or(OutLang::C);
    let form = language.profile().forms.char_lit;
    for v in chosen.iter().filter_map(|&vn| fd.vbank().get(vn)) {
        if char_literal(form, v.get_offset(), v.get_size()).is_none() {
            return Err(format!(
                "{:#x} has no character literal in {}",
                v.get_offset(),
                language.print_name()
            ));
        }
    }
    Ok(())
}

/// Name the equate Symbol `sym` as the format word asks, when it is one of
/// the fork's.
pub(super) fn name(scope: &mut ScopeLocal, sym: SymbolId, word: &str) -> Result<(), String> {
    match symbol_name(word) {
        Some(names) => scope
            .rename_symbol(sym, names)
            .map_err(|e| e.explain().to_string()),
        None => Ok(()),
    }
}

/// Whether `sym` is named as the format word asks (any Symbol is, for a word
/// that is not an equate's).
pub(super) fn named(scope: &ScopeLocal, sym: SymbolId, word: &str) -> bool {
    symbol_name(word).is_none_or(|names| scope.database().symbol(sym).get_name() == names)
}

/// A constant a token prints: the instruction that reads it (in the
/// program's output units), its value and its size in bytes, which a
/// `format` directive names it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Constant {
    pub address: u64,
    pub value: u64,
    pub size: i32,
}

/// Per token, the constant it prints (a number, or an equate's names).
pub(crate) fn tokens(
    prog: &crate::engine::ConsoleProgram,
    fd: &kuna_decomp::funcdata::Funcdata,
    tokens: &[kuna_decomp::kuna_srcmap::CodeToken],
) -> Vec<Option<Constant>> {
    if !tokens
        .iter()
        .any(|t| t.varref.is_some() && t.opref.is_some())
    {
        return Vec::new();
    }
    let ops: std::collections::BTreeMap<u64, kuna_decomp::context::OpId> = fd
        .obank()
        .iter_alive()
        .filter_map(|op| Some((u64::from(fd.obank().get(op)?.get_time()), op)))
        .collect();
    tokens
        .iter()
        .map(|t| {
            if t.kind != kuna_decomp::prettyprint::TokenKind::Value {
                return None;
            }
            let op = fd.obank().get(*ops.get(&t.opref?)?)?;
            let varref = t.varref?;
            let vn = (0..op.num_input())
                .filter_map(|slot| fd.vbank().get(op.get_in(slot)?))
                .find(|v| v.is_constant() && u64::from(v.get_create_index()) == varref)?;
            Some(Constant {
                address: prog.output_code_offset(op.get_addr().get_offset()),
                value: vn.get_offset(),
                size: vn.get_size(),
            })
        })
        .collect()
}
