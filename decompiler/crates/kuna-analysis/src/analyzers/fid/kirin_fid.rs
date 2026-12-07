//! (kirin) Function ID for an embedding program: fingerprints with what the
//! extent they hash ends in, and the name a match takes. A child of `fid`, so
//! the pass and Kirin's engine share one definition of both.

use std::rc::Rc;

use kuna_base::address::Address;
use kuna_decomp::architecture::Architecture;

use super::kuna_fidapply::LoadedFid;
use super::hash::{FidHashQuad, FidHasher, InsnFingerprint, NoRelocations};
use super::{build, extent, hash, kuna_fidstrict, pick_ghidra_name, pick_unique_name};
use crate::listing::Listing;

/// A function's FID hashes and how the extent they cover ends.
#[derive(Clone, Copy, Debug)]
pub struct Fingerprint {
    pub hashes: FidHashQuad,
    /// If true, the last code unit of the extent is a return or another
    /// terminal flow, which sets `FLAG_HAS_TERMINATOR` in a database record.
    pub terminated: bool,
}

/// Fingerprints a discovered function in an object image, as
/// [`super::fingerprint_function`] does.
///
/// # Errors
///
/// Returns why the function cannot be hashed, such as `too_short`.
pub fn fingerprint_function(listing: &Listing, arch: &Architecture, entry: u64) -> Result<Fingerprint, &'static str> {
    fingerprint(listing, arch, entry, extent::ExtentCoverage::Object(listing.exec_ranges()))
}

/// Fingerprints a function in a raw image, as [`super::fingerprint_raw_function`] does.
///
/// # Errors
///
/// Returns why the function cannot be hashed, such as `extent_outside_image`.
pub fn fingerprint_raw_function(listing: &Listing, arch: &Architecture, entry: u64) -> Result<Fingerprint, &'static str> {
    let mapped_range = listing
        .exec_ranges()
        .iter()
        .copied()
        .find(|&(lo, hi)| lo <= entry && entry < hi)
        .ok_or("extent_outside_image")?;
    if !listing.is_instruction_start(entry) {
        return Err("extent_decode_failed");
    }
    fingerprint(listing, arch, entry, extent::ExtentCoverage::Raw(mapped_range))
}

fn fingerprint(
    listing: &Listing,
    arch: &Architecture,
    entry: u64,
    coverage: extent::ExtentCoverage<'_>,
) -> Result<Fingerprint, &'static str> {
    let space = arch.manage().get_default_code_space().ok_or("no_code_space")?;
    let translate = arch.translate().as_sleigh().ok_or("unsupported_translator")?;
    let scope = arch.translate().decode_context_scope().ok_or("unsupported_translator")?;
    if arch.input_arm_isa_override {
        let _ = scope.protect_variable(b"TMode");
    }
    let end = listing.next_function_after(entry).map(|f| f.entry);
    let switches = std::cell::OnceCell::new();
    let extent = extent::decode_extent(
        arch, translate, &mut |vma| extent::Step::decode(translate, vma, space), entry,
        extent::ExtentBound::Next(end), coverage,
        &|vma| listing.function_at(vma).is_some(), space, &switches,
    )?;
    if extent.insns.len() < hash::SHORT_HASH_CODE_UNIT_LENGTH as usize {
        return Err("too_short");
    }
    let loaded = arch.translate().loader_rc().borrow().shared_bytes();
    let mut fps: Vec<InsnFingerprint> = Vec::with_capacity(extent.insns.len());
    for insn in &extent.insns {
        let addr = Address::new(Rc::clone(space), insn.addr);
        let mask = translate.instruction_mask(&addr).map_err(|_| "mask_failed")?;
        let mut fingerprint = build::fingerprint_from_mask(insn.addr, insn.len, insn.is_call, mask);
        super::mark_addresses(&mut fingerprint, loaded.as_deref(), space.get_addr_size());
        fps.push(fingerprint);
    }
    let hashes = FidHasher::new(super::skippers(arch)).hash(&fps, &NoRelocations).ok_or("too_short")?;
    Ok(Fingerprint { hashes, terminated: extent.insns.last().is_some_and(|insn| insn.is_terminal) })
}

/// The name a database gives a fingerprint.
pub struct Selected<'a> {
    pub name: &'a str,
    /// If true, strict mode (`analysis_fid_strict`) found too little evidence
    /// for the name, and the FID pass reports it as a veto in place of a rename.
    pub vetoed: bool,
}

/// Returns the name `database` gives `hashes`, by the rules of its format.
///
/// A Kuna database names a fingerprint only when every record of its full
/// hash agrees. A Ghidra database also scores records as Ghidra does.
pub fn select<'a>(arch: &Architecture, database: &'a LoadedFid, hashes: &FidHashQuad) -> Option<Selected<'a>> {
    let records = database.find_by_full_hash(hashes.full_hash);
    let (name, strict_evidence) = match database {
        LoadedFid::Ghidra(_) => pick_ghidra_name(records, hashes),
        _ => pick_unique_name(records)
            .map(|name| (name, !arch.analysis_fid_strict || kuna_fidstrict::supports_rename(records, hashes))),
    }?;
    Some(Selected { name, vetoed: arch.analysis_fid_strict && !strict_evidence })
}
