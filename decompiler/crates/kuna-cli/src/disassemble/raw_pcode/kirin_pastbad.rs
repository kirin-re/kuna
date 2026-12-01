//! (kirin) `raw-pcode --past-undecodable`: a straight-line walk that goes on
//! past code units that do not lift instead of stopping at the first one.
//!
//! A caller following control flow over a linear listing (Kirin) needs the
//! instructions after bytes that are not code, such as a jump table placed
//! between two functions. Without this it runs the engine again from every
//! address its flow reaches past such bytes, paying the load each time.
//! Each unit that does not lift is recorded and skipped, and the walk goes on
//! at the next CODE unit, so what follows may be misaligned: rows are still
//! exactly what the engine lifts at their own addresses, never guessed, and
//! the caller decides which addresses its flow reaches. Lifts that would run
//! past the window still end the walk. `--follow` ignores the flag.

use std::cell::{Cell, RefCell};

use crate::jsonfmt::Json;

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    /// The addresses skipped in this query, with why each did not lift.
    static SKIPPED: RefCell<Vec<(u64, String)>> = const { RefCell::new(Vec::new()) };
}

const FLAG: &str = "--past-undecodable";

/// `argv` without the flag, which upstream's parser does not know; records
/// whether it was given.
pub(super) fn take(argv: &[String]) -> Vec<String> {
    ENABLED.set(argv.iter().any(|arg| arg == FLAG));
    argv.iter().filter(|arg| *arg != FLAG).cloned().collect()
}

/// Where the walk goes on after the unit at `addr` failed to lift with
/// `message`, or `None` to stop there as upstream does: without the flag, or
/// when the lift ran past the window. `address` is `addr` as displayed;
/// `unit` the CODE unit size in bytes. The skip is written to `text` (the
/// text listing) as well as kept for the JSON document.
pub(super) fn skip(
    addr: u64,
    address: u64,
    unit: u64,
    message: &str,
    text: &mut String,
) -> Option<u64> {
    if !ENABLED.get() || !message.starts_with("cannot lift instruction") {
        return None;
    }
    text.push_str(&format!("# skipped 0x{address:x}: {message}\n"));
    SKIPPED.with_borrow_mut(|skipped| skipped.push((address, message.to_owned())));
    addr.checked_add(unit.max(1))
}

/// The JSON document's `skipped` member when the flag was given: each
/// address that did not lift, with its message, in address order.
pub(super) fn json() -> Option<(String, Json)> {
    if !ENABLED.get() {
        return None;
    }
    let rows = SKIPPED.with_borrow(|skipped| {
        skipped
            .iter()
            .map(|(address, message)| {
                Json::Object(vec![
                    ("address".into(), Json::Number(address.to_string())),
                    ("address_hex".into(), Json::Str(format!("0x{address:x}"))),
                    ("message".into(), Json::Str(message.clone())),
                ])
            })
            .collect()
    });
    Some(("skipped".into(), Json::Array(rows)))
}
