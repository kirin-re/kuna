//! (kirin) Reports the reference walk's rows as each function is walked.
//!
//! The walk ([`super::xrefs`]) settles some rows only once every function has
//! been walked, and ARM frame recovery can discard bodies it walked earlier, so
//! the rows reported here are provisional. The index the walk returns is the
//! complete answer.

use std::cell::RefCell;

use super::xrefs::Xref;

/// Receives the entry of each walked function and the rows its walk filed.
pub type Observer = Box<dyn FnMut(u64, &[Xref])>;

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

/// Runs `walk` with `observer` called after each function the walk finishes.
pub fn observed<T>(observer: Observer, walk: impl FnOnce() -> T) -> T {
    OBSERVER.with_borrow_mut(|installed| *installed = Some(observer));
    let walked = walk();
    OBSERVER.with_borrow_mut(|installed| *installed = None);
    walked
}

/// Reports the rows filed while walking the function at `entry`.
pub(super) fn walked(entry: u64, rows: &[Xref]) {
    OBSERVER.with_borrow_mut(|observer| {
        if let Some(observer) = observer {
            observer(entry, rows);
        }
    });
}
