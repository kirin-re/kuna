//! (kirin) A display format on an array index `kuna_castarith` prints.
//!
//! `kuna_castarith` turns `INT_ADD(p, #0xc)` into `PTRADD(p, #3, #4)` inside
//! `ActionSetCasts`, after the last `ActionDynamicSymbols`, with a new constant
//! for the index. A `format` (Display As) on the printed index anchored its
//! equate to that new constant's data-flow hash, which the next decompile never
//! finds: `ActionDynamicSymbols` runs while the byte offset is still there. So
//! the rewrite remembers, for each index it makes, the hash of the offset it
//! replaced; a format anchors there ([`origin`]), and the equate the next
//! decompile binds to the offset moves to the index as it is made
//! ([`replaced`]). The format applies to the index as printed.

use std::collections::BTreeMap;

use kuna_base::address::Address;
use kuna_base::types::int4;

use crate::context::{OpId, VarnodeId};
use crate::funcdata::Funcdata;

/// The byte offset each index constant replaced: its data-flow hash and the
/// address the hash is anchored at.
#[derive(Debug, Default)]
pub struct Origins(BTreeMap<VarnodeId, (u64, Address)>);

/// `op`'s constant byte offset (the input beside its pointer at `ptr_slot`)
/// is about to be replaced by the constant `index`.
pub(crate) fn replaced(data: &mut Funcdata, op: OpId, ptr_slot: int4, index: VarnodeId) {
    let Some(offset) = data
        .obank()
        .get(op)
        .and_then(|o| o.get_in(1 - ptr_slot))
        .filter(|&vn| data.vbank().get(vn).is_some_and(|v| v.is_constant()))
    else {
        return;
    };
    if let Some(symbol) = data.vn_high_equate_symbol(offset) {
        if let Some(v) = data.vbank_mut().get_mut(index) {
            v.set_kuna_symbol_entry(symbol);
        }
    }
    let duplicates = crate::kuna_dynamichashmax::MAX_DUPLICATES;
    match crate::dynamic::dynamic_unique_hash(offset, duplicates, data) {
        Ok((hash, at)) if hash != 0 => {
            data.kirin_index_origins.0.insert(index, (hash, at));
        }
        _ => {}
    }
}

/// The hash and address a dynamic Symbol on `vn` anchors at, when `vn` is an
/// index `kuna_castarith` made.
pub(crate) fn origin(data: &Funcdata, vn: VarnodeId) -> Option<(u64, Address)> {
    data.kirin_index_origins.0.get(&vn).cloned()
}
