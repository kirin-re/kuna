//! (kirin) Splitting a merged local at one of its values, as Ghidra's "Split
//! Out As New Variable" does.
//!
//! The merge pass joins values that share storage into one variable when
//! their lives do not overlap. Each value keeps the merge group it was given,
//! so a variable whose values carry more than one group was merged by choice,
//! not by necessity. A split names one value: the varnode's data-flow hash
//! and the address the hash is anchored at, as Ghidra stores it. The next
//! decompile maps an unnamed Symbol over that value, isolated without a type
//! lock, so the merge pass leaves the value and the values it must stay with
//! as a variable of their own, numbered by the naming pass and typed as
//! inference types it.
//!
//! The Symbols are seeded before the first decompile pass, so the `name` and
//! `type` directives of the same request already read the split output and
//! can name the new variable. A split is anchored by data flow, not by a
//! printed name, so splits do not depend on each other's order and a split
//! of a variable another split made is just another split.
//!
//! `--tokens` reports, for each variable token whose variable holds values of
//! more than one merge group, the split that would separate its value
//! (`split`: address, hash and size).

use std::cell::RefCell;

use kuna_decomp::context::VarnodeId;
use kuna_decomp::database::{symbol_category, symbol_dispflags, DynamicSymbolSpec};
use kuna_decomp::dtype::type_metatype::TYPE_UNKNOWN;
use kuna_decomp::dynamic::DynamicHash;
use kuna_decomp::funcdata::Funcdata;
use kuna_decomp::kuna_srcmap::CodeToken;

use crate::engine::ConsoleProgram;

/// One value of a variable: where its data-flow hash is anchored (in the
/// program's output units), the hash, and the value's size in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub address: u64,
    pub hash: u64,
    pub size: i32,
}

thread_local! {
    static STAGED: RefCell<Vec<Split>> = const { RefCell::new(Vec::new()) };
    static APPLIED: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
}

/// The splits the next decompile applies to the function it decompiles.
pub fn stage(splits: Vec<Split>) {
    APPLIED.with_borrow_mut(|applied| applied.clear());
    kuna_decomp::kirin_splitsymbol::stage(splits.iter().map(|split| split.hash).collect());
    STAGED.set(splits);
}

/// Whether each staged split separated its value in the last decompile, in
/// the order staged; empty when none were staged. A split whose value is not
/// found, or that the merge pass joins to other values anyway, is `false`.
pub fn outcomes() -> Vec<bool> {
    APPLIED.with_borrow(|applied| applied.clone())
}

/// The Symbols the first decompile pass is seeded with.
pub(crate) fn seeds(prog: &ConsoleProgram) -> Vec<DynamicSymbolSpec> {
    let staged = STAGED.with_borrow(|staged| staged.clone());
    if staged.is_empty() {
        return Vec::new();
    }
    let Some(space) = prog.arch().manage().get_default_code_space().cloned() else {
        return Vec::new();
    };
    staged
        .iter()
        .filter_map(|split| {
            let offset = prog.input_code_offset(split.address).ok()?;
            let dtype = prog
                .arch()
                .types()
                .get_base(split.size, TYPE_UNKNOWN)
                .ok()?;
            Some(DynamicSymbolSpec {
                name: String::new(),
                dtype,
                flags: 0,
                addr: kuna_base::address::Address::new(space.clone(), offset),
                hash: split.hash,
                category: symbol_category::NO_CATEGORY,
                dispflags: symbol_dispflags::ISOLATE,
                equate_value: None,
                union_facet: None,
            })
        })
        .collect()
}

/// Record which staged splits separated their value in the final `fd`.
pub(crate) fn record(prog: &ConsoleProgram, fd: &mut Funcdata) {
    let staged = STAGED.with_borrow(|staged| staged.clone());
    if staged.is_empty() {
        return;
    }
    let space = prog.arch().manage().get_default_code_space().cloned();
    let applied = staged
        .iter()
        .map(|split| {
            let (Some(space), Ok(offset)) = (space.clone(), prog.input_code_offset(split.address))
            else {
                return false;
            };
            let at = kuna_base::address::Address::new(space, offset);
            let found = DynamicHash::new().find_varnode(fd, &at, split.hash);
            let Some(vn) = found else { return false };
            let Some(high) = fd.vbank().get(vn).and_then(|v| v.get_high()) else {
                return false;
            };
            // Applied when its variable holds no value of another merge group.
            let Some(h) = fd.high_bank().get(high) else {
                return false;
            };
            let group = fd.vbank().get(vn).map(|v| v.get_merge_group());
            (0..h.num_instances())
                .filter_map(|i| fd.vbank().get(h.get_instance(i)))
                .all(|v| v.is_constant() || Some(v.get_merge_group()) == group)
        })
        .collect();
    APPLIED.set(applied);
}

/// Per token, the split that separates the value it prints, when its
/// variable holds values of more than one merge group.
pub(crate) fn tokens(
    prog: &ConsoleProgram,
    fd: &mut Funcdata,
    tokens: &[CodeToken],
) -> Vec<Option<Split>> {
    let maxduplicates = kuna_decomp::kuna_dynamichashmax::MAX_DUPLICATES;
    let wanted: std::collections::BTreeSet<u64> = tokens.iter().filter_map(|t| t.varref).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut by_index = std::collections::BTreeMap::new();
    for id in fd.vbank().iter_loc() {
        if let Some(v) = fd.vbank().get(id) {
            if !v.is_constant() && wanted.contains(&(v.get_create_index() as u64)) {
                by_index.insert(v.get_create_index() as u64, id);
            }
        }
    }
    let mut splits = std::collections::BTreeMap::new();
    // Each group's split, found once for all its tokens.
    let mut anchors = std::collections::BTreeMap::new();
    for (&index, &vn) in &by_index {
        let Some(high) = fd.vbank().get(vn).and_then(|v| v.get_high()) else {
            continue;
        };
        let Some(h) = fd.high_bank().get(high) else {
            continue;
        };
        let group = fd.vbank().get(vn).map(|v| v.get_merge_group());
        let merged = (0..h.num_instances())
            .filter_map(|i| fd.vbank().get(h.get_instance(i)))
            .any(|v| !v.is_constant() && Some(v.get_merge_group()) != group);
        if !merged {
            continue;
        }
        // Every value of the group splits out the same variable, so anchor
        // the split at the group's earliest value whose hash leads back to it:
        // a later one, such as a call's output, may not exist yet when the
        // next decompile maps the Symbol, and the merge would go on without it.
        if let Some(split) = anchors.get(&(high, group)) {
            if let Some(split) = split {
                splits.insert(index, *split);
            }
            continue;
        }
        let mut members: Vec<(u32, VarnodeId)> = (0..h.num_instances())
            .map(|i| h.get_instance(i))
            .filter_map(|id| fd.vbank().get(id).map(|v| (v, id)))
            .filter(|(v, _)| !v.is_constant() && Some(v.get_merge_group()) == group)
            .map(|(v, id)| (v.get_create_index(), id))
            .collect();
        members.sort();
        let mut anchor = None;
        for (_, member) in members {
            let Ok((hash, at)) =
                kuna_decomp::dynamic::dynamic_unique_hash(member, maxduplicates, fd)
            else {
                continue;
            };
            if hash != 0
                && at.get_space().is_some()
                && DynamicHash::new().find_varnode(fd, &at, hash) == Some(member)
            {
                let size = fd.vbank().get(member).map_or(0, |v| v.get_size());
                anchor = Some((hash, at, size));
                break;
            }
        }
        let split = anchor.map(|(hash, at, size)| Split {
            address: prog.output_code_offset(at.get_offset()),
            hash,
            size,
        });
        anchors.insert((high, group), split);
        if let Some(split) = split {
            splits.insert(index, split);
        }
    }
    tokens
        .iter()
        .map(|t| t.varref.and_then(|r| splits.get(&r).copied()))
        .collect()
}
