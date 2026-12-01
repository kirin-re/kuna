//! (kirin) The prototype a call instruction is decompiled against, as a C
//! declaration a caller can edit and send back as a `callproto` directive
//! (Ghidra's "Override Signature", Binary Ninja's "Override Call Type").
//!
//! A child of `printc`, whose C type speller it uses, so the types read as
//! the decompiled code spells them.

use super::RealTypeCtx;
use crate::architecture::Architecture;
use crate::context::OpId;
use crate::dtype::Datatype;
use crate::fspec::ProtoParameter;
use crate::funcdata::Funcdata;
use std::rc::Rc;

/// `<front><name><back>`, with a space between a type and a plain name
/// (`int a`, `char *s`, `int (*t)[4]`).
fn declare(rt: &RealTypeCtx, ty: &Rc<Datatype>, name: &str) -> String {
    let (front, back) = rt.speller().declarator(rt, ty);
    let space = if name.is_empty() || front.ends_with(['*', '(', ' ']) {
        ""
    } else {
        " "
    };
    format!("{front}{space}{name}{back}")
}

/// The C prototype of the call `op` makes, named after its callee (`call`
/// for an indirect call with none): its locked prototype, else the
/// arguments and result the call has. `None` when `op` makes no call.
pub fn prototype(fd: &Funcdata, arch: &Architecture, op: OpId) -> Option<String> {
    let index = fd.get_call_specs_index(op)?;
    let call = fd.get_call_specs(index);
    let proto = call.proto();
    let rt = RealTypeCtx::for_function(fd, arch, crate::kuna_lang::OutLang::C);
    let name = match call.get_name() {
        "" => "call",
        name => name,
    };
    // A prototype that is not locked says less than the call: its arguments
    // and result are the call's own, as the code prints them.
    let pcode = fd.obank().get(op)?;
    let output = if proto.is_output_locked() {
        proto.get_output_type().cloned()
    } else {
        pcode
            .get_out()
            .and_then(|out| fd.vbank().get(out))
            .map(|out| out.get_type().clone())
    };
    let output = match output {
        Some(ty) => declare(&rt, &ty, name),
        None => format!("void {name}"),
    };
    let mut params: Vec<String> = if proto.is_input_locked() {
        (0..proto.num_params())
            .filter_map(|i| proto.get_param(i))
            .map(|param| match param.get_type() {
                Some(ty) => declare(&rt, ty, param.get_name()),
                None => "undefined".into(),
            })
            .collect()
    } else {
        (1..pcode.num_input())
            .filter_map(|slot| pcode.get_in(slot))
            .map(|vn| declare(&rt, &fd.vn_type_read_facing(vn, op), ""))
            .collect()
    };
    if proto.is_dotdotdot() {
        params.push("...".into());
    }
    if params.is_empty() {
        params.push("void".into());
    }
    Some(format!("{output}({})", params.join(", ")))
}
