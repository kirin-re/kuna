//! (kirin) Printing a constant as the names an equate gives it, as Ghidra's
//! `PrintC::pushEquate` prints an `EquateSymbol`'s name.
//!
//! An equate a caller names (`format <addr> equate:<names> <value>`, see
//! `kuna-console`'s `kirin_equate`) has no display format and a name: one
//! identifier, several joined by `|` for flags, optionally after `~` for
//! their complement (`~EXEC`, `READ|WRITE`). The caller chose the names for
//! the constant's value, so they are printed as they are, each its own token
//! in the constant's colour, with `|` and `~` as operators.
//!
//! An equate named [`CHAR`] instead prints the constant as an ASCII
//! character literal that is valid source in the output language
//! ([`char_literal`]), where upstream's `char` format prints C's `L'…'` for
//! anything wider than a byte, and Rust's `b'…'` at any width. Rust and Go share this printer: the operators
//! are mapped to their spelling (`!`, `^` for `~`) as upstream's own enum
//! printing does.

use super::{op_key, tokens, vn_key, PrintC};
use crate::context::{OpId, VarnodeId};
use crate::funcdata::Funcdata;
use crate::kuna_lang::CharForm;
use crate::printlanguage::{Atom, SyntaxHighlight, TagType};

/// The name of an equate that prints its constant as a character literal
/// (`format <addr> char:ascii <value>`); not an identifier, so never names.
pub const CHAR: &str = "char:ascii";

/// The names of an equate name: `(complement, names)`, or `None` when it is
/// not one (empty, or a name that is not an identifier).
pub fn parse(name: &str) -> Option<(bool, Vec<&str>)> {
    let (complement, rest) = match name.strip_prefix('~') {
        Some(rest) => (true, rest),
        None => (false, name),
    };
    let names: Vec<&str> = rest.split('|').collect();
    let identifier = |n: &&str| {
        n.chars()
            .next()
            .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
            && n.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
    };
    names.iter().all(identifier).then_some((complement, names))
}

/// The constant `value` of `size` bytes as an ASCII character literal that
/// is valid source in the language whose literals take `form`: C's `'A'`
/// (an `int`) and Go's `'A'` (an untyped constant) at any width, Rust's
/// `b'A'` (a `u8`) only at one byte. The value must be printable ASCII or
/// NUL, tab, line feed or carriage return, so no signed `char` or encoding
/// enters; `None` otherwise.
pub fn char_literal(form: CharForm, value: u64, size: i32) -> Option<String> {
    let byte = u8::try_from(value)
        .ok()
        .filter(|b| (0x20..0x7f).contains(b) || matches!(b, 0 | 9 | 10 | 13))?;
    let prefix = match form {
        CharForm::CQuoted | CharForm::GoRune => "",
        CharForm::RustByte if size == 1 => "b",
        CharForm::RustByte => return None,
    };
    let body = match byte {
        // Go has no `\0`.
        0 if form == CharForm::GoRune => "\\x00".to_string(),
        0 => "\\0".to_string(),
        9 => "\\t".to_string(),
        10 => "\\n".to_string(),
        13 => "\\r".to_string(),
        b'\\' => "\\\\".to_string(),
        b'\'' => "\\'".to_string(),
        b => char::from(b).to_string(),
    };
    Some(format!("{prefix}'{body}'"))
}

impl PrintC {
    /// Print the constant `vn`, read by `op`, as its equate's names or
    /// character literal; `false` when it has neither.
    pub(super) fn kirin_push_equate(&mut self, fd: &Funcdata, vn: VarnodeId, op: OpId) -> bool {
        if fd.vn_high_display_format(vn) != 0 {
            return false;
        }
        let (Some(sym), Some(scope)) = (fd.vn_high_equate_symbol(vn), fd.get_scope_local()) else {
            return false;
        };
        let name = scope.database().symbol(sym).get_name().to_string();
        if name == CHAR {
            let Some(v) = fd.vbank().get(vn) else {
                return false;
            };
            let form = self.lang().forms.char_lit;
            let Some(text) = char_literal(form, v.get_offset(), v.get_size()) else {
                return false;
            };
            let atom = Atom::with_op_vn(
                text,
                TagType::Syntax,
                SyntaxHighlight::const_color,
                op_key(op),
                vn_key(vn),
            );
            self.push_atom(&atom);
            return true;
        }
        let Some((complement, names)) = parse(&name) else {
            return false;
        };
        // In the output language's spelling (Rust `!`, Go `^`).
        if complement {
            let not = self.lang_token(&tokens::BITWISE_NOT);
            self.push_op(not, Some(op_key(op)));
        }
        let or = self.lang_token(&tokens::BITWISE_OR);
        for _ in 1..names.len() {
            self.push_op(or, Some(op_key(op)));
        }
        for name in names {
            self.push_atom(&Atom::with_op_vn(
                name,
                TagType::VarToken,
                SyntaxHighlight::const_color,
                op_key(op),
                vn_key(vn),
            ));
        }
        true
    }
}

impl PrintC {
    /// [`push_constant_ir_fmt_sign_flags`](PrintC::push_constant_ir_fmt_sign_flags)
    /// for the integer constant `vn`, whose atom also carries `vn`, so the
    /// token map can name the constant as Ghidra's markup does
    /// (`push_integer`'s `Atom(.., vartoken, const_color, op, vn)`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn kirin_push_constant(
        &mut self,
        vn: VarnodeId,
        val: kuna_base::types::uintb,
        sz: kuna_base::types::int4,
        op: OpId,
        lit: &super::IntegerLiteral,
    ) {
        let tok = self.integer_token(
            val,
            sz,
            lit.display_fmt,
            lit.sign,
            lit.force_unsigned,
            lit.force_sized,
            lit.size_suffix,
        );
        self.push_atom(&Atom::with_op_vn(
            tok,
            TagType::Syntax,
            SyntaxHighlight::const_color,
            op_key(op),
            vn_key(vn),
        ));
    }
}

impl PrintC {
    /// A constant Go converts to another integer type, `raw` at `size`
    /// bytes, which it prints as `literal` itself: printed as its equate's
    /// names or in its display format like any constant, else as `literal`,
    /// and carrying `vn` either way.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn kirin_push_converted(
        &mut self,
        fd: &Funcdata,
        vn: VarnodeId,
        op: OpId,
        raw: kuna_base::types::uintb,
        size: kuna_base::types::int4,
        signed: bool,
        literal: String,
    ) {
        if self.kirin_push_equate(fd, vn, op) {
            return;
        }
        let format = fd.vn_high_display_format(vn);
        let text = if format != 0 {
            self.integer_token(raw, size, format, signed, false, false, "")
        } else {
            literal
        };
        self.push_atom(&Atom::with_op_vn(
            text,
            TagType::Syntax,
            SyntaxHighlight::const_color,
            op_key(op),
            vn_key(vn),
        ));
    }
}

/// Whether `atom` is a constant [`PrintC::kirin_push_constant`] pushed, which
/// a markup emitter tags as a variable in the constant's colour.
pub(super) fn is_constant(atom: &Atom) -> bool {
    matches!(atom.tag, TagType::Syntax)
        && atom.highlight == SyntaxHighlight::const_color
        && matches!(atom.data, crate::printlanguage::AtomData::Vn(_))
}
