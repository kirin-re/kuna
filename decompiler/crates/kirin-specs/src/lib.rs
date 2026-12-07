//! (kirin) The compiled SLEIGH tree as embedded bytes.
//!
//! `build.rs` compiles every `.slaspec` under the repository's `specs/` and
//! embeds the result with the other spec files, as `kuna-cli`'s `embed-specs`
//! feature embeds a tree `make specs` compiled.

include!(concat!(env!("OUT_DIR"), "/specs.rs"));
