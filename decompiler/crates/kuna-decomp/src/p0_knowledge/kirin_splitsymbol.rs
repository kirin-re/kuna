//! (kirin) The Symbols that split a value out of a merged variable
//! (`kuna_console::kirin_split`): isolated, with neither name nor type
//! locked, so the naming pass numbers the new variable and inference types
//! it. The scope keeps them when an analysis restarts, as it keeps the
//! asserted identities a lock marks. They are told apart by the data-flow
//! hash of the value they split, staged for the decompile that applies them,
//! so no other unlocked Symbol is kept.

use std::cell::RefCell;

use super::database::{Database, EntryRef, ScopeId, SymbolId};

thread_local! {
    static STAGED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// The hashes of the values the next decompiles split out.
pub fn stage(hashes: Vec<u64>) {
    STAGED.set(hashes);
}

impl Database {
    /// Is `sid` in `scope` a split's Symbol: isolated, unlocked, and mapped
    /// over a staged value?
    pub fn is_kirin_split(&self, scope: ScopeId, sid: SymbolId) -> bool {
        let symbol = self.symbol(sid);
        if !symbol.is_isolated() || symbol.is_name_locked() || symbol.is_type_locked() {
            return false;
        }
        STAGED.with_borrow(|staged| {
            !staged.is_empty()
                && symbol.mapentry.iter().any(|eref| {
                    matches!(eref, EntryRef::Dynamic(_))
                        && staged.contains(&self.entry(scope, *eref).hash)
                })
        })
    }
}
