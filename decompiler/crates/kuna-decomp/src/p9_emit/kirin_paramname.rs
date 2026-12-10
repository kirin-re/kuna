//! (kirin) The names a prototype prints for its parameters.
//!
//! A reported parameter row keeps its storage name (`param_1`) while the code can
//! print another (`a0`). Matching a parameter token against the name its prototype
//! prints lets every use of the parameter find its row.

use crate::decompile_drive::VarInfo;
use crate::prettyprint::{EmitToken, TokenKind};

/// The parameter names of the prototype in `raw`, in argument order.
pub fn printed(raw: &[EmitToken]) -> Vec<&str> {
    raw.iter()
        .filter(|t| t.kind == TokenKind::Variable && t.in_proto && !t.in_return_type)
        .map(|t| t.text.as_str())
        .collect()
}

/// `true` when the code prints row `variable` as `text`: its own name, or for a
/// parameter the name its prototype prints.
pub fn spells(variable: &VarInfo, printed: &[&str], text: &str) -> bool {
    variable.name == text
        || variable
            .arg_index
            .filter(|_| variable.is_param)
            .and_then(|index| printed.get(index))
            .is_some_and(|&name| name == text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prettyprint::SyntaxHighlight;

    fn token(text: &str, in_proto: bool, in_return_type: bool) -> EmitToken {
        EmitToken {
            line: 0,
            col: 0,
            text: text.into(),
            kind: TokenKind::Variable,
            color: SyntaxHighlight::ParamColor,
            opref: None,
            varref: None,
            at: None,
            type_name: None,
            in_var_decl: false,
            in_return_type,
            in_proto,
            field_ident: None,
        }
    }

    fn row(name: &str, arg_index: Option<usize>) -> VarInfo {
        VarInfo {
            name: name.into(),
            type_name: "int".into(),
            stack_offset: None,
            size: 4,
            is_param: arg_index.is_some(),
            arg_index,
            line_numbers: Vec::new(),
            addresses: Vec::new(),
            split_piece: false,
        }
    }

    #[test]
    fn parameter_rows_answer_to_the_name_their_prototype_prints() {
        let raw = [
            token("ret", true, true),
            token("a0", true, false),
            token("a1", true, false),
            token("a0", false, false),
        ];
        let printed = printed(&raw);
        assert_eq!(printed, ["a0", "a1"]);
        assert!(spells(&row("param_1", Some(0)), &printed, "a0"));
        assert!(spells(&row("param_2", Some(1)), &printed, "a1"));
        assert!(!spells(&row("param_2", Some(1)), &printed, "a0"));
        assert!(spells(&row("v1", None), &printed, "v1"));
        assert!(!spells(&row("v1", None), &printed, "a0"));
    }
}
