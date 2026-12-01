//! (kirin) Printing a constant as the names an equate gives it, as Ghidra's
//! `PrintC::pushEquate` prints an `EquateSymbol`'s name.
//!
//! An equate a caller names (`format <addr> equate:<names> <value>`, see
//! `kuna-console`'s `kirin_equate`) has no display format and a name: one
//! identifier, several joined by `|` for flags, optionally after `~` for
//! their complement (`~EXEC`, `READ|WRITE`). The caller chose the names for
//! the constant's value, so they are printed as they are, each its own token
//! in the constant's colour, with `|` and `~` as operators.

use super::{op_key, tokens, vn_key, PrintC};
use crate::context::{OpId, VarnodeId};
use crate::funcdata::Funcdata;
use crate::printlanguage::{Atom, SyntaxHighlight, TagType};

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

impl PrintC {
    /// Print the constant `vn`, read by `op`, as its equate's names; `false`
    /// when it has none.
    pub(super) fn kirin_push_equate(&mut self, fd: &Funcdata, vn: VarnodeId, op: OpId) -> bool {
        if fd.vn_high_display_format(vn) != 0 {
            return false;
        }
        let (Some(sym), Some(scope)) = (fd.vn_high_equate_symbol(vn), fd.get_scope_local()) else {
            return false;
        };
        let name = scope.database().symbol(sym).get_name().to_string();
        let Some((complement, names)) = parse(&name) else {
            return false;
        };
        if complement {
            self.push_op(&tokens::BITWISE_NOT, Some(op_key(op)));
        }
        for _ in 1..names.len() {
            self.push_op(&tokens::BITWISE_OR, Some(op_key(op)));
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

/// Whether `atom` is a constant [`PrintC::kirin_push_constant`] pushed, which
/// a markup emitter tags as a variable in the constant's colour.
pub(super) fn is_constant(atom: &Atom) -> bool {
    matches!(atom.tag, TagType::Syntax)
        && atom.highlight == SyntaxHighlight::const_color
        && matches!(atom.data, crate::printlanguage::AtomData::Vn(_))
}
