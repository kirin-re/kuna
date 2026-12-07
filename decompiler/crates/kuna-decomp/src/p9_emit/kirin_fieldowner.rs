//! (kirin) The structure a field token belongs to, for the token map.
//!
//! C++ `PrintC` passes the parent type to every field `Atom` and
//! `EmitMarkup::tagField` writes its name and id. The port keeps the Atom's
//! type slot as a bare marker (`AtomData::Ct`, never read), so this table gives
//! the marker a meaning while a markup document is printed: [`Owners::mark`]
//! records the parent and returns its 1-based index, [`Owners::markup`] reads it
//! back into the token's [`MarkupRef`]. Plain-text renders record nothing and
//! the marker stays `0`, so their output cannot move.

use std::cell::RefCell;

use crate::dtype::Datatype;
use crate::prettyprint::MarkupRef;

#[derive(Debug, Default)]
pub struct Owners {
    on: bool,
    types: RefCell<Vec<(String, u64)>>,
}

impl Owners {
    /// Start (or stop) recording for a markup document; either way the table
    /// from the previous document is dropped.
    pub fn record(&mut self, on: bool) {
        self.on = on;
        self.types.get_mut().clear();
    }

    /// The marker for a field of `parent`: `0` when not recording.
    pub fn mark(&self, parent: &Datatype) -> usize {
        if !self.on {
            return 0;
        }
        let entry = (parent.get_display_name().to_string(), parent.get_id());
        let mut types = self.types.borrow_mut();
        let index = types.iter().position(|t| *t == entry).unwrap_or_else(|| {
            types.push(entry);
            types.len() - 1
        });
        index + 1
    }

    /// Fill `markup` with the parent `marker` names, as `tagField` writes it.
    pub fn markup(&self, marker: usize, markup: &mut MarkupRef) {
        let Some(index) = marker.checked_sub(1) else { return };
        if let Some((name, id)) = self.types.borrow().get(index) {
            markup.type_name = Some(name.clone());
            markup.type_id = Some(*id);
        }
    }
}
