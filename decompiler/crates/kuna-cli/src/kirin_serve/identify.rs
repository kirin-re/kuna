//! (kirin) `identify`: library function names at the caller's function starts.
//!
//! The engine's FLIRT and function-ID passes run only over the Listing its own
//! discovery built, and only when the program is loaded with `--option listing
//! on`. A caller with its own function starts (raw images, functions found
//! after load) gets nothing from them. This request builds the same Listing
//! (`Listing::build_with_meta_planned_without_image`, the load-time passes'
//! builder) seeded with the caller's starts instead, then runs the passes' own
//! matchers over it: `flirt::match_all` with reference sites, and the
//! function-ID fingerprint (`fid::fingerprint_function`) looked up in each
//! database, a name taken only when its bucket holds one name. Neither matcher
//! is changed; only the starts differ, so extents clip at the caller's next
//! start as the engine's clip at its own. FLIRT's names are demangled as the
//! engine demangles a program's own symbols (`demangle::demangle_name`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use kuna_analysis::fid::db::FidDatabase;
use kuna_analysis::listing::{Listing, ListingDetail, WalkPlan};
use kuna_console::engine::ConsoleProgram;
use serde::Deserialize;
use serde_json::{Value, json};

use super::Fields;

/// One function start the caller knows.
#[derive(Deserialize)]
pub(super) struct Start {
    pub address: u64,
    /// Its name when it has a real one; matching never renames it, and FLIRT
    /// reference checks read it.
    #[serde(default)]
    pub name: Option<String>,
}

pub(super) struct Query<'a> {
    pub functions: &'a [Start],
    pub flirt: &'a [PathBuf],
    pub fid: &'a [PathBuf],
    /// Decode lanes for the Listing walk (1 is serial).
    pub lanes: Option<usize>,
}

pub(super) fn identify(prog: &ConsoleProgram, binary: &str, query: Query<'_>) -> Result<Fields, String> {
    let started = std::time::Instant::now();
    let bytes = std::fs::read(binary).map_err(|e| format!("{binary}: {e}"))?;
    let raw = kuna_analysis::loadimage_object::parse_object(&bytes).map_err(|e| format!("{binary}: {e}"))?;
    // A relocatable object in the loaded image's addresses, as the load-time
    // passes see it.
    let view = kuna_analysis::loader::kuna_relocrebase::rebased_view(&raw, &bytes);
    let (file, _) = kuna_analysis::loader::kuna_relocrebase::select(raw, &bytes, &view);
    let arch = prog.arch();

    let mut starts: Vec<u64> = query.functions.iter().map(|f| f.address).collect();
    starts.sort_unstable();
    starts.dedup();
    #[expect(clippy::disallowed_types, reason = "flirt::match_all takes the known names as a HashMap")]
    let known: std::collections::HashMap<u64, String> =
        query.functions.iter().filter_map(|f| Some((f.address, f.name.clone()?))).collect();

    // The request runs in its own forked process, so its environment is its own.
    if let Some(lanes) = query.lanes {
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
    let listed = started.elapsed().as_secs_f64();

    let mut names: Vec<Value> = Vec::new();
    let mut signatures: Vec<Value> = Vec::new();
    if !query.flirt.is_empty() {
        let ft = match file.format() {
            object::BinaryFormat::Elf => Some(18),
            object::BinaryFormat::Pe => Some(11),
            object::BinaryFormat::Coff => Some(10),
            object::BinaryFormat::MachO => Some(25),
            _ => None,
        };
        let mut sigs = Vec::new();
        let mut sig_paths = Vec::new();
        for path in query.flirt {
            let status = match std::fs::read(path) {
                Err(e) => json!({ "status": "unreadable", "reason": e.to_string() }),
                Ok(data) if !kuna_analysis::flirt::applies_to(&data, ft) => {
                    json!({ "status": "excluded", "reason": "a startup signature, or not for this file type" })
                }
                Ok(data) => match flirt_sig::Signature::parse(&data) {
                    Ok(sig) => {
                        sigs.push(sig);
                        sig_paths.push(path);
                        json!({ "status": "loaded" })
                    }
                    Err(e) => json!({ "status": "invalid", "reason": e.to_string() }),
                },
            };
            let mut status = status;
            status["path"] = json!(path);
            signatures.push(status);
        }
        let endian = if object::Object::is_little_endian(&file) {
            flirt_sig::Endian::Little
        } else {
            flirt_sig::Endian::Big
        };
        let matchers: Vec<_> = sigs.iter().map(|s| flirt_sig::Matcher::new(s, endian)).collect();
        let image = kuna_analysis::flirt::Image::new(&file);
        let found = kuna_analysis::flirt::match_all(&matchers, &image, &listing, &starts, known.clone(), true);
        // The matcher answers names only; the file is the first loaded one
        // that declares the name.
        let mut declared: BTreeMap<&[u8], usize> = BTreeMap::new();
        for (index, sig) in sigs.iter().enumerate() {
            for module in &sig.modules {
                for public in &module.publics {
                    declared.entry(public.name.as_slice()).or_insert(index);
                }
            }
        }
        for (address, name) in found {
            let mut entry = json!({ "address": address, "by": "flirt" });
            if let Some(&index) = declared.get(name.as_bytes()) {
                entry["file"] = json!(sig_paths[index]);
                let library = sigs[index].header.library_name.trim();
                if !library.is_empty() {
                    entry["library"] = json!(library);
                }
            }
            // FLIRT keeps the library's mangled symbol; the program's own
            // symbols are named by the demangler the engine names them with.
            entry["name"] = json!(kuna_analysis::demangle::demangle_name(&name).unwrap_or(name));
            names.push(entry);
        }
    }

    let mut databases: Vec<Value> = Vec::new();
    if !query.fid.is_empty() {
        let loaded: Vec<_> = query
            .fid
            .iter()
            .filter_map(|path| {
                let (report, db) = kuna_analysis::fid::kuna_fidapply::open(path, arch);
                let db = db.map(|db| (path, db));
                databases.push(json!({
                    "path": report.path,
                    "status": report.status.as_str(),
                    "reason": report.reason,
                    "records": report.records,
                }));
                db
            })
            .collect();
        if !loaded.is_empty() {
            let unnamed: Vec<u64> = starts.iter().copied().filter(|a| !known.contains_key(a)).collect();
            // Fingerprinting asks the decoder for every instruction's operand
            // mask (most of the request on a large program), one thread at a
            // time: copies of this process share the work.
            let fingerprint = |entries: &[u64]| -> Vec<Value> {
                let mut found = Vec::new();
                for &entry in entries {
                    let Ok(quad) = kuna_analysis::fid::fingerprint_function(&listing, arch, entry) else {
                        continue;
                    };
                    // As the pass: a name only when the bucket holds one name.
                    // Each database answers on its own; the caller arbitrates.
                    for (path, db) in &loaded {
                        let records = db.find_by_full_hash(quad.full_hash);
                        let Some(first) = records.first() else { continue };
                        if records.iter().all(|r| r.name == first.name) {
                            found.push(json!({ "address": entry, "name": first.name, "by": "fid", "file": path }));
                        }
                    }
                }
                found
            };
            names.extend(shared(&unnamed, query.lanes.unwrap_or(1), fingerprint));
        }
    }

    let by_kind: BTreeMap<&str, usize> = names.iter().fold(BTreeMap::new(), |mut m, n| {
        *m.entry(n["by"].as_str().unwrap_or_default()).or_default() += 1;
        m
    });
    Ok(vec![
        ("ok", "true".into()),
        ("names", serde_json::to_string(&names).unwrap()),
        ("signatures", serde_json::to_string(&signatures).unwrap()),
        ("fid_databases", serde_json::to_string(&databases).unwrap()),
        ("instructions", listing.num_instructions().to_string()),
        ("listing_seconds", format!("{listed}")),
        ("seconds", format!("{}", started.elapsed().as_secs_f64())),
        ("matched", serde_json::to_string(&by_kind).unwrap()),
    ])
}

/// `work` over `items`, divided among `workers` forked copies of this
/// process (Unix), each answering on a pipe. A share whose copy fails is
/// done here.
#[cfg(unix)]
fn shared(items: &[u64], workers: usize, work: impl Fn(&[u64]) -> Vec<Value>) -> Vec<Value> {
    let workers = workers.clamp(1, 16).min(items.len().div_ceil(256).max(1));
    if workers == 1 {
        return work(items);
    }
    let shares: Vec<Vec<u64>> =
        (0..workers).map(|w| items.iter().copied().skip(w).step_by(workers).collect()).collect();
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let mut running = Vec::new();
    for share in &shares {
        let mut fds = [0 as libc::c_int; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            running.push(None);
            continue;
        }
        match unsafe { libc::fork() } {
            0 => {
                unsafe {
                    libc::close(fds[0]);
                    #[cfg(target_os = "linux")]
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                }
                let answer = serde_json::to_vec(&work(share)).unwrap_or_default();
                let mut rest = answer.as_slice();
                while !rest.is_empty() {
                    let n = unsafe { libc::write(fds[1], rest.as_ptr().cast(), rest.len()) };
                    if n <= 0 {
                        break;
                    }
                    rest = &rest[n as usize..];
                }
                unsafe { libc::_exit(0) }
            }
            -1 => {
                unsafe {
                    libc::close(fds[0]);
                    libc::close(fds[1]);
                }
                running.push(None);
            }
            pid => {
                unsafe { libc::close(fds[1]) };
                running.push(Some((pid, fds[0])));
            }
        }
    }
    let mut found = Vec::new();
    for (share, child) in shares.iter().zip(running) {
        let answer = child.and_then(|(pid, fd)| {
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 65536];
            loop {
                let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
                if n <= 0 {
                    break;
                }
                bytes.extend_from_slice(&chunk[..n as usize]);
            }
            let mut status = 0;
            unsafe {
                libc::close(fd);
                libc::waitpid(pid, &mut status, 0);
            }
            let exited = libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
            exited.then(|| serde_json::from_slice::<Vec<Value>>(&bytes).ok()).flatten()
        });
        found.extend(answer.unwrap_or_else(|| work(share)));
    }
    found
}

#[cfg(not(unix))]
fn shared(items: &[u64], _workers: usize, work: impl Fn(&[u64]) -> Vec<Value>) -> Vec<Value> {
    work(items)
}
