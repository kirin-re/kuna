//! (kirin) Reports what the reference walk decodes as each function is walked.
//!
//! For each body the observer gets the rows the walk filed, the instructions it
//! decoded and the jump tables it read. The walk ([`super::xrefs`]) settles some
//! rows only once every function has been walked, and ARM frame recovery can
//! discard bodies it walked earlier, so what is reported here is provisional.
//! The index the walk returns is the complete answer for the rows.
//!
//! Another thread can ask for entries to be walked next through [`Requests`].
//!
//! The walk also counts memory that the image does not map but the caller
//! declares, such as the peripheral registers of an SVD file, as mapped, so an
//! access to it is a reference.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use super::xrefs::Xref;

/// Instruction the walk decoded.
#[derive(Clone, Copy, Debug)]
pub struct Decoded {
    pub address: u64,
    pub length: u32,
    /// Decode-mode context the instruction was decoded in, such as ARM `TMode`.
    pub mode: Option<u32>,
}

/// Jump table the walk read at a computed jump.
#[derive(Clone, Debug)]
pub struct Table {
    /// Address of the computed jump.
    pub dispatch: u64,
    pub cases: Vec<u64>,
}

/// What the walk decoded since the previous report.
pub struct Body<'a> {
    /// Entry of the walked function, or `None` for the report after the walk ends.
    pub entry: Option<u64>,
    pub rows: &'a [Xref],
    pub decoded: &'a [Decoded],
    /// Tables read since the previous report, which may belong to earlier bodies.
    pub tables: &'a [Table],
}

/// Receives each report of the walk.
pub type Observer = Box<dyn FnMut(Body<'_>)>;

/// Entries that the walk takes up before the rest of its queue, shared with the thread
/// that asks for them.
///
/// The walk moves a requested entry to the front of its queue only while the entry waits
/// there, so a request never adds an entry or walks one twice.
pub type Requests = Arc<Mutex<Vec<u64>>>;

#[derive(Default)]
struct Pending {
    decoded: Vec<Decoded>,
    tables: Vec<Table>,
}

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    static REQUESTS: RefCell<Option<Requests>> = const { RefCell::new(None) };
    static DECLARED: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Runs `walk` with `observer` called after each function the walk finishes, and
/// once more after the walk ends with what was read after the last function.
///
/// Before each function the walk takes up the entries asked for in `requests`.
/// The `[start, end)` ranges in `declared` count as mapped memory.
pub fn observed<T>(
    observer: Observer,
    requests: Requests,
    declared: Vec<(u64, u64)>,
    walk: impl FnOnce() -> T,
) -> T {
    OBSERVER.with_borrow_mut(|installed| *installed = Some(observer));
    PENDING.with_borrow_mut(|pending| *pending = Some(Pending::default()));
    REQUESTS.with_borrow_mut(|installed| *installed = Some(requests));
    DECLARED.with_borrow_mut(|installed| *installed = declared);
    let walked = walk();
    report(None, &[]);
    DECLARED.with_borrow_mut(Vec::clear);
    REQUESTS.with_borrow_mut(|installed| *installed = None);
    PENDING.with_borrow_mut(|pending| *pending = None);
    OBSERVER.with_borrow_mut(|installed| *installed = None);
    walked
}

/// Returns the memory ranges the caller declared mapped, as `[start, end)` pairs.
pub(super) fn declared() -> Vec<(u64, u64)> {
    DECLARED.with_borrow(Clone::clone)
}

/// Moves each requested entry that waits in `queue` to its front.
pub(super) fn prioritize(queue: &mut VecDeque<u64>) {
    let requested = REQUESTS.with_borrow(|requests| {
        requests.as_ref().map(|requests| std::mem::take(&mut *requests.lock().unwrap()))
    });
    for entry in requested.into_iter().flatten() {
        if let Some(at) = queue.iter().position(|&queued| queued == entry) {
            queue.remove(at);
            queue.push_front(entry);
        }
    }
}

/// Records an instruction the walk decoded.
pub(super) fn decoded(address: u64, length: u32, mode: Option<u32>) {
    PENDING.with_borrow_mut(|pending| {
        if let Some(pending) = pending {
            pending.decoded.push(Decoded { address, length, mode });
        }
    });
}

/// Records the cases of a jump table the walk read.
pub(super) fn table(dispatch: u64, cases: &[u64]) {
    PENDING.with_borrow_mut(|pending| {
        if let Some(pending) = pending.as_mut().filter(|_| !cases.is_empty()) {
            pending.tables.push(Table { dispatch, cases: cases.to_vec() });
        }
    });
}

/// Reports the rows filed while walking the function at `entry`, with what was
/// decoded since the previous report.
pub(super) fn walked(entry: u64, rows: &[Xref]) {
    report(Some(entry), rows);
}

fn report(entry: Option<u64>, rows: &[Xref]) {
    let Some(pending) = PENDING.with_borrow_mut(|pending| pending.as_mut().map(std::mem::take)) else {
        return;
    };
    OBSERVER.with_borrow_mut(|observer| {
        if let Some(observer) = observer {
            observer(Body { entry, rows, decoded: &pending.decoded, tables: &pending.tables });
        }
    });
}
