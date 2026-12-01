//! (kirin) Forcing a union field, as Ghidra's "Force Union Field" does.
//!
//! Where code reads or writes a union, the cast pass picks one of its fields
//! for each data-flow edge (an op and one of its slots) and the printer shows
//! that field. A facet names an edge and the field to read there: the op's
//! data-flow hash (its slot encoded in it) and the address it is anchored at,
//! as Ghidra stores it. The next decompile maps a `UnionFacetSymbol` over the
//! edge (`map unionfacet`), whose locked resolution the cast pass keeps.
//!
//! The Symbols are seeded before the first decompile pass, with the splits.
//!
//! `--tokens` reports, for each field token of a union whose edge the hash
//! finds again, the facet that forces a field there (`facet`: address, hash,
//! union and its fields' names), so a caller can offer each field.

use std::cell::RefCell;

use kuna_decomp::context::OpId;
use kuna_decomp::database::{symbol_category, DynamicSymbolSpec};
use kuna_decomp::dtype::{type_metatype, Datatype};
use kuna_decomp::dynamic::DynamicHash;
use kuna_decomp::funcdata::Funcdata;
use kuna_decomp::kuna_srcmap::CodeToken;
use kuna_decomp::varnode::varnode_flags;

use crate::engine::ConsoleProgram;

/// One forced field: where the edge's hash is anchored (in the program's
/// output units), the hash, the union's name and the field's index in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facet {
    pub address: u64,
    pub hash: u64,
    pub union: String,
    pub field: i32,
}

/// The facet of one union field token: the edge, and every field of the union
/// by name, in index order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetAt {
    pub address: u64,
    pub hash: u64,
    pub union: String,
    pub fields: Vec<String>,
}

thread_local! {
    static STAGED: RefCell<Vec<Facet>> = const { RefCell::new(Vec::new()) };
    static APPLIED: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
}

/// The facets the next decompile applies to the function it decompiles.
pub fn stage(facets: Vec<Facet>) {
    APPLIED.with_borrow_mut(|applied| applied.clear());
    STAGED.set(facets);
}

/// Whether each staged facet's field is the one the last decompile read at
/// its edge, in the order staged; empty when none were staged.
pub fn outcomes() -> Vec<bool> {
    APPLIED.with_borrow(|applied| applied.clone())
}

fn union_type(prog: &ConsoleProgram, name: &str) -> Option<std::rc::Rc<Datatype>> {
    prog.arch()
        .types()
        .find_by_name(name)
        .ok()
        .flatten()
        .filter(|t| t.get_metatype() == type_metatype::TYPE_UNION)
}

fn anchor(prog: &ConsoleProgram, address: u64) -> Option<kuna_base::address::Address> {
    let space = prog.arch().manage().get_default_code_space().cloned()?;
    let offset = prog.input_code_offset(address).ok()?;
    Some(kuna_base::address::Address::new(space, offset))
}

/// The Symbols the first decompile pass is seeded with.
pub(crate) fn seeds(prog: &ConsoleProgram) -> Vec<DynamicSymbolSpec> {
    let staged = STAGED.with_borrow(|staged| staged.clone());
    staged
        .iter()
        .filter_map(|facet| {
            let dtype = union_type(prog, &facet.union)?;
            if facet.field < -1 || facet.field >= dtype.num_depend() {
                return None;
            }
            let addr = anchor(prog, facet.address)?;
            Some(DynamicSymbolSpec {
                // As `map unionfacet` names them.
                name: format!("unionfacet{}_{:x}", facet.field + 1, addr.get_offset()),
                dtype,
                flags: varnode_flags::namelock | varnode_flags::typelock,
                addr,
                hash: facet.hash,
                category: symbol_category::UNION_FACET,
                dispflags: 0,
                equate_value: None,
                union_facet: Some((facet.field, false)),
            })
        })
        .collect()
}

/// Record which staged facets hold in the final `fd`.
pub(crate) fn record(prog: &ConsoleProgram, fd: &mut Funcdata) {
    let staged = STAGED.with_borrow(|staged| staged.clone());
    if staged.is_empty() {
        return;
    }
    let applied = staged
        .iter()
        .map(|facet| {
            let (Some(dtype), Some(at)) =
                (union_type(prog, &facet.union), anchor(prog, facet.address))
            else {
                return false;
            };
            let holds = |fd: &Funcdata, time: u32, slot: i32| {
                fd.kirin_union_edges(time).iter().any(|&(id, s, field)| {
                    id == dtype.get_id() && s == slot && field == facet.field
                })
            };
            // A pointer's field is read on the PTRSUB the cast pass inserted.
            let ptrsubs = fd.kirin_noted_ptrsubs(facet.hash);
            if !ptrsubs.is_empty() {
                return ptrsubs.iter().any(|&time| holds(fd, time, -1));
            }
            let Some(op) = DynamicHash::new().find_op(fd, &at, facet.hash) else {
                return false;
            };
            let slot = DynamicHash::get_slot_from_hash(facet.hash);
            fd.obank()
                .get(op)
                .is_some_and(|o| holds(fd, o.get_time(), slot))
        })
        .collect();
    APPLIED.set(applied);
}

/// Per token, the facet that forces a field of the union it prints a field of.
pub(crate) fn tokens(
    prog: &ConsoleProgram,
    fd: &mut Funcdata,
    tokens: &[CodeToken],
) -> Vec<Option<FacetAt>> {
    let wanted: std::collections::BTreeSet<u64> = tokens.iter().filter_map(|t| t.opref).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let ops: std::collections::BTreeMap<u64, OpId> = fd
        .obank()
        .iter_alive()
        .filter_map(|op| Some((u64::from(fd.obank().get(op)?.get_time()), op)))
        .filter(|(time, _)| wanted.contains(time))
        .collect();
    let mut found: std::collections::BTreeMap<(u64, String), Option<FacetAt>> = Default::default();
    tokens
        .iter()
        .map(|t| {
            if t.kind != kuna_decomp::prettyprint::TokenKind::Field {
                return None;
            }
            let (time, union) = (t.opref?, t.type_text.clone()?);
            if let Some(facet) = found.get(&(time, union.clone())) {
                return facet.clone();
            }
            let facet = (|| {
                let dtype = union_type(prog, &union)?;
                let op = *ops.get(&time)?;
                let mut slots: Vec<i32> = fd
                    .kirin_union_edges(time as u32)
                    .into_iter()
                    .filter(|&(id, _, _)| id == dtype.get_id())
                    .map(|(_, slot, _)| slot)
                    .collect();
                slots.sort_unstable();
                slots.dedup();
                let [slot] = slots[..] else { return None };
                // A field the cast pass placed on a PTRSUB it inserted is
                // forced at the edge as it was before.
                let (hash, at) = match fd.kirin_ptrsub_edge(time as u32) {
                    Some(noted) if slot == -1 => noted.hash?,
                    _ => kuna_decomp::unionresolve::kirin_unionfacet::edge_hash(fd, op, slot)?,
                };
                let fields = (0..dtype.num_depend())
                    .map(|i| {
                        dtype
                            .get_field(i)
                            .map_or_else(String::new, |f| f.name.clone())
                    })
                    .collect();
                Some(FacetAt {
                    address: prog.output_code_offset(at.get_offset()),
                    hash,
                    union: union.clone(),
                    fields,
                })
            })();
            found.insert((time, union), facet.clone());
            facet
        })
        .collect()
}
