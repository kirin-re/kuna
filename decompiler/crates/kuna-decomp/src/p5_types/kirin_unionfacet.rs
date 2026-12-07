//! (kirin) The union resolutions a decompile settled on, for forcing a union
//! field as Ghidra's "Force Union Field" does. A child of `unionresolve`, so
//! it reads `ResolveEdge`'s parts.
//!
//! A pointer to a union resolves on the edge that reads it, and the cast pass
//! then inserts a `PTRSUB(p, #0)` there that carries the field. That op does
//! not exist when the next decompile maps a facet, and the edge it feeds
//! reads it instead of the pointer, so neither hashes as it did when facets
//! are mapped. Each insertion therefore notes the edge's hash from before it
//! (`note_ptrsub`), which is the hash a facet anchors at.

use std::cell::RefCell;
use std::collections::BTreeMap;

use kuna_base::address::Address;
use kuna_base::types::{int4, uint8, uintm};

use super::ResolveEdge;
use crate::context::OpId;
use crate::dynamic::DynamicHash;
use crate::funcdata::Funcdata;

/// An edge as the cast pass found it: its op's time, the slot, and the hash
/// that found it then, with its anchor.
#[derive(Debug, Clone)]
pub struct Noted {
    pub op_time: uintm,
    pub slot: int4,
    pub hash: Option<(uint8, Address)>,
}

thread_local! {
    /// By function entry and the inserted PTRSUB's time.
    static PTRSUBS: RefCell<BTreeMap<(u64, uintm), Noted>> = const { RefCell::new(BTreeMap::new()) };
}

impl Funcdata {
    /// The data-flow edges of PcodeOp `op_time` that hold a union resolution:
    /// the resolved type's id (a pointer's target, a partial union's base),
    /// the slot (-1 for the output) and the field the resolution chose.
    /// Address-based resolutions are left out.
    pub fn kirin_union_edges(&self, op_time: uintm) -> Vec<(uint8, int4, int4)> {
        self.union_map
            .iter()
            .filter(|(edge, _)| edge.op_time == op_time && edge.encoding < 0x2000)
            .map(|(edge, resolved)| (edge.type_id, slot(edge), resolved.get_field_num()))
            .collect()
    }

    /// The edge a `PTRSUB(p, #0)` the cast pass inserted at time `op_time`
    /// stands for, as it was before the insertion.
    pub fn kirin_ptrsub_edge(&self, op_time: uintm) -> Option<Noted> {
        let entry = self.get_address().get_offset();
        PTRSUBS.with_borrow(|noted| noted.get(&(entry, op_time)).cloned())
    }

    /// The times of the PTRSUBs inserted on edges whose hash was `hash`.
    pub fn kirin_noted_ptrsubs(&self, hash: uint8) -> Vec<uintm> {
        let entry = self.get_address().get_offset();
        PTRSUBS.with_borrow(|noted| {
            noted
                .range((entry, 0)..=(entry, uintm::MAX))
                .filter(|(_, n)| n.hash.as_ref().is_some_and(|(h, _)| *h == hash))
                .map(|(&(_, time), _)| time)
                .collect()
        })
    }
}

/// The hash that finds `slot` of `op` again, with its anchor; `None` when no
/// method's hash is unique at the op's address.
pub fn edge_hash(fd: &mut Funcdata, op: OpId, slot: int4) -> Option<(uint8, Address)> {
    for method in 4..7 {
        let mut hash = DynamicHash::new();
        hash.calc_hash_op(op, slot, method, fd);
        let (h, at) = (hash.get_hash(), hash.get_address().clone());
        if h != 0 && at.get_space().is_some() && DynamicHash::new().find_op(fd, &at, h) == Some(op)
        {
            return Some((h, at));
        }
    }
    None
}

/// Note that `ptrsub` was inserted on `slot` of `op`, whose hash before was
/// `hash` (`edge_hash`).
pub(crate) fn note_ptrsub(
    fd: &Funcdata,
    ptrsub: OpId,
    op: OpId,
    slot: int4,
    hash: Option<(uint8, Address)>,
) {
    let (Some(ptrsub), Some(op)) = (fd.obank().get(ptrsub), fd.obank().get(op)) else {
        return;
    };
    let key = (fd.get_address().get_offset(), ptrsub.get_time());
    let noted = Noted {
        op_time: op.get_time(),
        slot,
        hash,
    };
    PTRSUBS.with_borrow_mut(|all| {
        // Only the function being decompiled is kept.
        all.retain(|(entry, _), _| *entry == key.0);
        all.insert(key, noted);
    });
}

/// The slot an edge encodes: pointer access adds 0x1000 to it.
fn slot(edge: &ResolveEdge) -> int4 {
    if edge.encoding >= 0x1000 - 1 {
        edge.encoding - 0x1000
    } else {
        edge.encoding
    }
}
