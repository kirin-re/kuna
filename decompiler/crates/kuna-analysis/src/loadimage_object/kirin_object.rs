//! (kirin) The external symbols of a relocatable object, kept for Kirin's engine.
//!
//! The layout places every external symbol that a relocation references at a
//! synthetic address past the sections. Kirin shows those addresses, so the
//! load image keeps them by symbol index.

use super::ObjectLoadImage;
use crate::loader::reloc_object::RelocLayout;

/// External symbols of a relocatable object and the range their slots take.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectExterns {
    /// `(symbol index, address)` of each placed symbol, sorted by address.
    ///
    /// COMMON symbols are included, at the addresses their storage was given.
    pub symbols: Vec<(usize, u64)>,

    /// Half-open address range of the external symbol slots, if any were placed.
    pub range: Option<(u64, u64)>,
}

/// Returns the external symbols `layout` placed.
pub(super) fn externs(layout: &RelocLayout) -> ObjectExterns {
    let mut symbols: Vec<_> = layout
        .extern_addr
        .iter()
        .map(|(index, &address)| (index.0, address))
        .collect();
    symbols.sort_unstable_by_key(|&(index, address)| (address, index));
    ObjectExterns {
        symbols,
        range: layout.extern_range,
    }
}

impl ObjectLoadImage {
    /// (kirin) The external symbols a relocatable object was laid out with.
    /// Empty for a linked image.
    pub fn kirin_externs(&self) -> &ObjectExterns {
        &self.kirin_externs
    }
}
