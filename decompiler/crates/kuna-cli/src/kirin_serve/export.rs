//! (kirin) `signature-records` and `write-signatures`: signature files from a
//! loaded program's named functions, the reverse of [`super::identify`].
//!
//! `signature-records` builds the Listing `identify` builds, seeded with the
//! caller's starts, and answers for each named function its function-ID
//! fingerprint (`fid::fingerprint_function`, the quad the matcher looks up,
//! so a database built here names the same functions back) and its FLIRT
//! pattern. A linked image has no relocations to say which bytes vary, so a
//! pattern leaves variable every operand byte that encodes an address, as
//! IDA's idb2pat does: branch and call targets outside the function, and
//! scalars that land in mapped memory outside it, directly or relative to the
//! instruction's end. `write-signatures` turns the records of
//! one or more of these answers (32-bit ARM asks one server per instruction
//! set) into a `.fid` (`FidDb::serialize`, the program's language) and a
//! `.sig` (`kuna_flirtsig::build_sig`, as `kuna flirt make --sig` writes).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use kuna_analysis::fid::db::{FidDb, FidRecord, FLAG_HAS_TERMINATOR};
use kuna_analysis::flirt::kuna_flirtpat::{FuncPattern, Target};
use kuna_analysis::listing::{Listing, ListingDetail, WalkPlan};
use kuna_base::address::Address;
use kuna_console::engine::ConsoleProgram;
use kuna_sleigh::sleigh::OpObject;
use object::{Object, ObjectSection};
use serde::{Deserialize, Serialize};

use super::Fields;

/// A named function to export.
#[derive(Deserialize)]
pub(super) struct Named {
    pub address: u64,
    pub name: String,
}

/// One function's fingerprint and pattern, as `signature-records` answers
/// and `write-signatures` reads them.
#[derive(Serialize, Deserialize)]
pub(super) struct Record {
    pub address: u64,
    pub name: String,
    /// The function-ID quad; absent for a function too short to hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fid: Option<Quad>,
    /// The FLIRT pattern, two hex digits a byte and `..` a variable one;
    /// absent for a function whose leading bytes are mostly variable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Quad {
    pub full_hash: u64,
    pub specific_hash: u64,
    pub code_unit_size: i16,
    pub specific_addl: u8,
    pub terminated: bool,
}

pub(super) fn records(
    prog: &ConsoleProgram,
    binary: &str,
    functions: &[Named],
    lanes: Option<usize>,
) -> Result<Fields, String> {
    let started = std::time::Instant::now();
    let bytes = std::fs::read(binary).map_err(|e| format!("{binary}: {e}"))?;
    let raw = kuna_analysis::loadimage_object::parse_object(&bytes).map_err(|e| format!("{binary}: {e}"))?;
    let view = kuna_analysis::loader::kuna_relocrebase::rebased_view(&raw, &bytes);
    let (file, _) = kuna_analysis::loader::kuna_relocrebase::select(raw, &bytes, &view);
    let arch = prog.arch();
    let mut starts: Vec<u64> = functions.iter().map(|f| f.address).collect();
    starts.sort_unstable();
    starts.dedup();
    if let Some(lanes) = lanes {
        // The request runs in its own forked process.
        unsafe { std::env::set_var(kuna_analysis::listing::kuna_pdecode::DECODE_JOBS_ENV, lanes.to_string()) };
    }
    let plan = WalkPlan::from_env(arch);
    let listing = Listing::build_with_meta_planned_without_image(
        &file,
        arch,
        arch.translate(),
        &starts,
        &[],
        &[],
        ListingDetail::PARTITION_ONLY,
        &plan,
    );
    let image = kuna_analysis::flirt::Image::new(&file);
    let mapped: Vec<(u64, u64)> = file
        .sections()
        .filter(|s| s.address() != 0 && s.size() != 0)
        .map(|s| (s.address(), s.address().saturating_add(s.size())))
        .collect();
    let translate = arch.translate().as_sleigh().ok_or("the program's decoder is not Sleigh")?;
    let space = Rc::clone(arch.manage().get_default_code_space().ok_or("no code space")?);

    let mut out = Vec::with_capacity(functions.len());
    for function in functions {
        let extent = kuna_analysis::fid::extent::calculate_extent(&listing, function.address);
        let fid = kuna_analysis::fid::fingerprint_function(&listing, arch, function.address).ok().map(|quad| Quad {
            full_hash: quad.full_hash,
            specific_hash: quad.specific_hash,
            code_unit_size: quad.code_unit_size,
            specific_addl: quad.specific_addl_size,
            terminated: extent.last().is_some_and(|insn| insn.flow.is_terminal),
        });
        // The pattern covers the contiguous code from the start.
        let mut end = function.address;
        for insn in &extent {
            if insn.addr != end {
                break;
            }
            end = insn.addr + u64::from(insn.len);
        }
        let code = image.from(function.address);
        let length = ((end - function.address) as usize).min(code.len());
        let mut pattern: Vec<Option<u8>> = code[..length].iter().copied().map(Some).collect();
        let inside = |target: u64| (function.address..end).contains(&target);
        let in_mapped = |value: u64| mapped.iter().any(|&(start, stop)| (start..stop).contains(&value));
        for insn in extent.iter().take_while(|insn| insn.addr < end) {
            let Ok(mask) = translate.instruction_mask(&Address::new(Rc::clone(&space), insn.addr)) else {
                continue;
            };
            let next = insn.addr + u64::from(insn.len);
            // A memory operand (`[rdi]`) resolves to an address object too:
            // only a branch or call leaving the function encodes one, while
            // a data address shows as a scalar below.
            let transfer = insn.flow.is_call || insn.flow.is_jump;
            let leaves = transfer && insn.flows.iter().any(|&t| !inside(t));
            for operand in &mask.operands {
                let varies = operand.objects.iter().any(|object| match *object {
                    OpObject::Address => leaves,
                    OpObject::Scalar { signed, is_address, .. } => {
                        let absolute = signed as u64;
                        let relative = next.wrapping_add_signed(signed);
                        (is_address && (leaves || !transfer))
                            || (signed.unsigned_abs() >= 0x100
                                && ((in_mapped(absolute) && !inside(absolute))
                                    || (in_mapped(relative) && !inside(relative))))
                    }
                    OpObject::Register { .. } => false,
                });
                if !varies {
                    continue;
                }
                let offset = (insn.addr - function.address) as usize;
                for (i, byte) in operand.value_mask.iter().enumerate() {
                    if *byte != 0 {
                        if let Some(slot) = pattern.get_mut(offset + i) {
                            *slot = None;
                        }
                    }
                }
            }
        }
        let fixed = pattern.iter().take(kuna_analysis::flirt::kuna_flirtpat::PATTERN_LEN).flatten().count();
        let pattern = (fixed >= kuna_analysis::flirt::kuna_flirtpat::MIN_FIXED).then(|| {
            pattern.iter().map(|b| b.map_or_else(|| "..".to_owned(), |b| format!("{b:02X}"))).collect::<String>()
        });
        out.push(Record { address: function.address, name: function.name.clone(), fid, pattern });
    }
    Ok(vec![
        ("ok", "true".into()),
        ("records", serde_json::to_string(&out).unwrap()),
        ("seconds", format!("{}", started.elapsed().as_secs_f64())),
    ])
}

pub(super) struct Write<'a> {
    pub records: &'a [Record],
    pub flirt: Option<&'a PathBuf>,
    pub fid: Option<&'a PathBuf>,
    pub library: &'a str,
}

pub(super) fn write(prog: &ConsoleProgram, binary: &str, request: Write<'_>) -> Result<Fields, String> {
    let mut fields: Fields = vec![("ok", "true".into())];
    if let Some(path) = request.fid {
        // One record a name and hash, as `kuna fid build` deduplicates.
        let mut seen = BTreeSet::new();
        let records: Vec<FidRecord> = request
            .records
            .iter()
            .filter_map(|r| Some((r, r.fid.as_ref()?)))
            .filter(|(r, q)| seen.insert((q.full_hash, q.specific_hash, r.name.clone())))
            .map(|(r, q)| FidRecord {
                full_hash: q.full_hash,
                specific_hash: q.specific_hash,
                code_unit_size: q.code_unit_size,
                specific_addl: q.specific_addl,
                flags: if q.terminated { FLAG_HAS_TERMINATOR } else { 0 },
                name: r.name.clone(),
            })
            .collect();
        // The language id without its compiler spec, which the header
        // keeps apart (matching ignores both the variant and the spec).
        let archid = &prog.arch().archid;
        let parts: Vec<&str> = archid.split(':').collect();
        let (lang, cspec) = match parts.as_slice() {
            [a, b, c, d, cspec, ..] => (format!("{a}:{b}:{c}:{d}"), (*cspec).to_owned()),
            _ => (archid.clone(), "default".to_owned()),
        };
        let count = records.len();
        let db = FidDb::from_records(lang, cspec, records);
        std::fs::write(path, db.serialize()).map_err(|e| format!("{}: {e}", path.display()))?;
        fields.push(("fid_records", count.to_string()));
    }
    if let Some(path) = request.flirt {
        let bytes = std::fs::read(binary).map_err(|e| format!("{binary}: {e}"))?;
        let file = object::File::parse(&*bytes).map_err(|e| format!("{binary}: {e}"))?;
        let target =
            Target { architecture: file.architecture(), format: file.format(), little_endian: file.is_little_endian() };
        let mut patterns: Vec<FuncPattern> = request
            .records
            .iter()
            .filter_map(|r| {
                let text = r.pattern.as_ref()?;
                let bytes = text
                    .as_bytes()
                    .chunks(2)
                    .map(|pair| match pair {
                        b".." => Some(None),
                        _ => u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok().map(Some),
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(FuncPattern { bytes, publics: vec![r.name.clone()], refs: Vec::new() })
            })
            .collect();
        patterns.sort();
        patterns.dedup();
        let built = kuna_analysis::flirt::kuna_flirtsig::build_sig(&patterns, &BTreeSet::new(), target, request.library)?;
        std::fs::write(path, &built.bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        let collisions: Vec<&Vec<String>> = built.collisions.iter().map(|c| &c.names).collect();
        fields.push(("flirt_modules", built.modules.to_string()));
        fields.push(("collisions", serde_json::to_string(&collisions).unwrap()));
    }
    Ok(fields)
}
