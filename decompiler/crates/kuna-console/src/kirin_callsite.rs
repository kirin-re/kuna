//! (kirin) Call sites on the token map: each token of a call expression
//! names the call instruction and the prototype the call is decompiled
//! against (`call`: address, prototype), which a caller edits and sends back
//! as upstream's `callproto <address> <declaration>` directive to override
//! the call's prototype (Ghidra's "Override Signature", Binary Ninja's
//! "Override Call Type").

use std::collections::BTreeMap;

use kuna_decomp::context::OpId;
use kuna_decomp::funcdata::Funcdata;
use kuna_decomp::kuna_srcmap::CodeToken;

use crate::engine::ConsoleProgram;

/// A call instruction (in the program's output units) and its prototype.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallAt {
    pub address: u64,
    pub prototype: String,
}

/// Per token, the call it is part of.
pub(crate) fn tokens(
    prog: &ConsoleProgram,
    fd: &Funcdata,
    tokens: &[CodeToken],
) -> Vec<Option<CallAt>> {
    let ops: BTreeMap<u64, OpId> = fd
        .obank()
        .iter_alive()
        .filter(|&op| fd.get_call_specs_index(op).is_some())
        .filter_map(|op| Some((u64::from(fd.obank().get(op)?.get_time()), op)))
        .collect();
    if ops.is_empty() {
        return Vec::new();
    }
    let mut calls: BTreeMap<u64, Option<CallAt>> = BTreeMap::new();
    tokens
        .iter()
        .map(|t| {
            let time = t.opref?;
            let op = *ops.get(&time)?;
            calls
                .entry(time)
                .or_insert_with(|| {
                    let prototype =
                        kuna_decomp::printc::kirin_callsite::prototype(fd, prog.arch(), op)?;
                    let address = fd.obank().get(op)?.get_addr().get_offset();
                    Some(CallAt {
                        address: prog.output_code_offset(address),
                        prototype,
                    })
                })
                .clone()
        })
        .collect()
}
