//! (kirin) Accessors Kirin's engine needs on a loaded program. A child of
//! `engine`, so it can read the program's private fields without adding methods
//! to `engine.rs`.

use super::ConsoleProgram;

impl ConsoleProgram {
    /// (kirin) Drops the discovery entries of a memory-map load, so the program
    /// is a view of the map, as `Bootstrap::raw_view` is of a raw image.
    /// Upstream's memory map always needs one entry.
    pub fn kirin_drop_entries(&mut self) {
        self.pending_synthetic_entries.clear();
        self.pending_entry_names.clear();
    }

    /// (kirin) The `(section index, vma, size)` of each section a relocatable
    /// object was laid out with, or none for a linked image.
    pub fn kirin_object_sections(&self) -> impl Iterator<Item = (usize, u64, u64)> + '_ {
        self.object_sections.iter().map(|section| (section.index, section.vma, section.size))
    }

    /// (kirin) The external symbols a relocatable object was laid out with.
    /// Empty for a linked image.
    pub fn kirin_object_externs(
        &self,
    ) -> &kuna_analysis::loadimage_object::kirin_object::ObjectExterns {
        &self.kirin_object_externs
    }
}
