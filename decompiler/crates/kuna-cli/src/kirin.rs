//! (kirin) The library interface Kirin's engine (`kirin-engine`) loads and
//! decompiles programs through.
//!
//! Each item wraps a crate-private part of this CLI, so a program loads and
//! decompiles exactly as `kuna functions` and `kuna decompile` would with the
//! same flags. Everything Kirin builds on top (its protocol, token extras,
//! signatures) lives in Kirin's repository.

use std::cell::{Cell, RefCell};

use kuna_base::error::KunaResult;
use kuna_console::assertions::Directive;
use kuna_console::engine::{ArmIsa, Bootstrap, ConsoleProgram, EntrySelector, FunctionEntry, LoadMap};
use kuna_console::project::FuncResult;

use crate::decompile_all::{self, Args, DriverDefaults};
use kuna_analysis::kuna_imageview::{ImageView, ObjectView};
use kuna_analysis::listing::{kirin_xrefwalk, xrefs};

pub use kuna_analysis::listing::kirin_xrefwalk::{Body as WalkedBody, Requests as WalkRequests};
pub use kuna_analysis::listing::xrefs::{Xref, XrefKind};

pub use crate::armember::kirin_members::{list as archive_members, ArchiveMember};
pub use crate::disassemble::raw_pcode::kirin_code::{CodeImage, Lifted, Stop, Walked, Window};

/// The driver defaults a load takes, which decide the discovery it runs.
#[derive(Clone, Copy, Debug)]
pub enum Purpose {
    /// The function inventory, as `kuna functions` loads it.
    Functions,
    /// Inventory and bodies, as `kuna decompile` loads it.
    Decompile,
}

/// A headerless image described as regions of memory, loaded in place of the
/// binary file.
#[derive(Clone)]
pub struct MemoryMap {
    pub map: LoadMap,
    /// The SLEIGH language id.
    pub target: String,
    pub isa: Option<ArmIsa>,
    /// If true, the map's entries only start the load and are dropped again,
    /// so nothing is discovered. Upstream needs at least one entry.
    pub view: bool,
}

/// The parsed load flags of one program.
pub struct Load {
    args: Args,
    // The flags after archive member selection, which a code image parses as its own.
    argv: Vec<String>,
    memory_map: Option<MemoryMap>,
    // An archive member staged to a file; dropping it deletes the file.
    _member: Option<tempfile::TempDir>,
}

thread_local! {
    static STAGED_MAP: RefCell<Option<MemoryMap>> = const { RefCell::new(None) };
    static TOKENS: Cell<bool> = const { Cell::new(false) };
}

impl Load {
    /// Parses `argv` as `kuna decompile-all` load flags: the binary, then flags
    /// such as `--option`, `--target`, `--isa`, `--member` and `--define-function`.
    ///
    /// # Errors
    ///
    /// Returns the parser's message for a flag it refuses, or the archive
    /// error when `--member` names no member.
    pub fn parse(argv: &[String]) -> Result<Self, String> {
        let mut argv = argv.to_vec();
        let member = match crate::armember::resolve("decompile-all", &mut argv)? {
            crate::armember::Resolved::Run(staged) => staged,
            crate::armember::Resolved::Done(_) => return Err("the flags list an archive instead of loading a program".into()),
        };
        let args = decompile_all::parse_args(&argv, "decompile-all")?;
        Ok(Load { args, argv, memory_map: None, _member: member })
    }

    /// Loads `map` in place of the binary. The binary must still name a file.
    pub fn with_memory_map(mut self, map: MemoryMap) -> Self {
        self.memory_map = Some(map);
        self
    }

    pub fn binary(&self) -> &str {
        &self.args.binary
    }

    /// Appends assertion directives, which the program applies when it loads.
    pub fn add_directives(&mut self, directives: Vec<Directive>) {
        self.args.assertions.extend(directives);
    }

    /// Returns the bytes of the loaded image, after the loader's repairs.
    ///
    /// # Errors
    ///
    /// Returns the loader's message if the file cannot be read.
    pub fn image_bytes(&self) -> Result<Vec<u8>, String> {
        crate::image::image_bytes_and_repairs(&self.args.binary, self.args.slice_pref()).map(|(bytes, _)| bytes)
    }

    /// Loads the program.
    ///
    /// # Errors
    ///
    /// Returns the loader's message.
    pub fn program(&self, purpose: Purpose) -> Result<ConsoleProgram, String> {
        let defaults = match purpose {
            Purpose::Functions => DriverDefaults::Functions,
            Purpose::Decompile => DriverDefaults::Decompile,
        };
        self.staged(|| decompile_all::load_program(&self.args, defaults))
    }

    /// Loads the program for lifting code windows, as `kuna raw-pcode` loads it.
    ///
    /// # Errors
    ///
    /// Returns an error for a flag `raw-pcode` does not take, or the loader's message.
    pub fn code_image(self) -> Result<CodeImage, String> {
        // `raw-pcode` takes a target operand after the binary, which a code image ignores.
        let mut argv = self.argv.clone();
        argv.insert(1, "0".into());
        let image = self.staged(|| CodeImage::load(&argv))?;
        Ok(image.keeping(self))
    }

    // Runs `load` with this load's memory map staged for `decompile_all::load_program`.
    fn staged<T>(&self, load: impl FnOnce() -> T) -> T {
        STAGED_MAP.with_borrow_mut(|staged| *staged = self.memory_map.clone());
        let loaded = load();
        STAGED_MAP.with_borrow_mut(|staged| *staged = None);
        loaded
    }

    /// Loads the program for its inventory, as `kuna functions` does.
    ///
    /// # Returns
    ///
    /// Returns the program, its functions in address order, and the error
    /// `kuna functions` reports when discovery found no executable entry.
    ///
    /// # Errors
    ///
    /// Returns the loader's message.
    pub fn functions(&self) -> Result<(ConsoleProgram, Vec<FunctionEntry>, Option<String>), String> {
        let prog = self.program(Purpose::Functions)?;
        let entries = prog.function_entries_canonical();
        let error = (!prog.any_executable_entry(&entries))
            .then(|| decompile_all::zero_discovery_error(&self.args.binary))
            .flatten();
        Ok((prog, entries, error))
    }

    /// Loads the program for the whole-program reference walk, as `kuna xrefs`
    /// loads it.
    ///
    /// # Errors
    ///
    /// Returns the loader's message, or the parser's for an image that is
    /// neither a memory map nor an object file.
    pub fn reference_walk(&self) -> Result<ReferenceWalk, String> {
        let prog = self.staged(|| decompile_all::load_program(&self.args, DriverDefaults::Query))?;
        let object = match prog.image_view() {
            Some(_) => None,
            None => Some(crate::image::image_bytes_and_fileset(&self.args.binary, self.args.slice_pref())?.0),
        };
        Ok(ReferenceWalk { prog, object })
    }

    /// Decompiles the function at `address` of `prog`, which this load built
    /// with [`Purpose::Decompile`], as `kuna decompile` does.
    ///
    /// Assertion directives already set on `prog` apply. If `tokens` is true,
    /// each result carries its verified token map.
    ///
    /// # Errors
    ///
    /// Returns an error if no function starts at `address`.
    pub fn decompile(&mut self, prog: &mut ConsoleProgram, address: u64, tokens: bool) -> Result<Vec<FuncResult>, String> {
        self.args.addrs = vec![EntrySelector::Numeric(address)];
        let targets = decompile_all::resolve_targets(prog, &self.args)?;
        if targets.is_empty() {
            return Err(format!("no function at 0x{address:x}"));
        }
        TOKENS.set(tokens);
        let funcs = decompile_all::decompile_entries(prog, &self.args, targets, false, true);
        TOKENS.set(false);
        Ok(funcs)
    }
}

/// A program loaded for the whole-program reference walk of `kuna xrefs`.
pub struct ReferenceWalk {
    prog: ConsoleProgram,
    // The object file the walk reads, or `None` for a memory map, which the
    // program itself views.
    object: Option<Vec<u8>>,
}

impl ReferenceWalk {
    /// Walks every function reachable from the program's entries and returns
    /// every reference row, as `kuna xrefs` indexes them.
    ///
    /// `observer` receives each function's provisional rows, decoded
    /// instructions and jump tables as the walk finishes it ([`kirin_xrefwalk`]).
    /// Before each function the walk takes up the entries asked for in `requests`.
    /// Accesses to the `[start, end)` ranges in `declared`, such as peripheral
    /// registers outside the image, are references as accesses to the image are.
    ///
    /// # Errors
    ///
    /// Returns the parser's message if the object file no longer parses.
    pub fn run(
        self,
        observer: kirin_xrefwalk::Observer,
        requests: WalkRequests,
        declared: Vec<(u64, u64)>,
    ) -> Result<Vec<Xref>, String> {
        let arch = self.prog.arch();
        let entries: Vec<u64> =
            self.prog.function_entries_canonical().iter().map(|entry| entry.addr.get_offset()).collect();
        let patterns = arch.analysis_funcstart_patterns;
        let walk = |view: &dyn ImageView| {
            let seeds = xrefs::discovery_seeds_in(view, &entries, patterns);
            kirin_xrefwalk::observed(observer, requests, declared, || {
                xrefs::build_in(view, arch, arch.translate(), &seeds)
            })
        };
        let index = match &self.object {
            Some(bytes) => {
                let file = kuna_analysis::loadimage_object::parse_object(bytes).map_err(|e| e.to_string())?;
                walk(&ObjectView::new(&file))
            }
            None => walk(&self.prog.image_view().expect("a program without an object file is a memory map")),
        };
        Ok(index.refs_into(0..u64::MAX).cloned().collect())
    }
}

/// Unpacks a compiled spec tree (the `kirin-specs` crate) into the per-user
/// cache, as a release `kuna` unpacks the tree it embeds.
///
/// Returns the tree's root, which `KUNA_SPECS` should name.
///
/// # Errors
///
/// Returns why each cache location refused the tree.
pub fn unpack_specs(id: &str, files: &[(&str, &[u8])]) -> Result<std::path::PathBuf, String> {
    crate::embedded_specs::unpack_into_cache(id, files)
}

/// Parses assertion directives written as `kuna decompile --assert` takes them.
///
/// # Errors
///
/// Returns the first directive that does not parse, with the parser's message.
pub fn parse_directives(texts: &[String]) -> Result<Vec<Directive>, String> {
    let mut out = Vec::new();
    for text in texts {
        out.extend(crate::assertdecl::parse_flag(text).map_err(|e| format!("{text}: {e}"))?);
    }
    Ok(out)
}

/// Returns the `data` directives `--svd` declares for the registers of an SVD file.
///
/// # Errors
///
/// Returns the reader's message if the file does not parse.
pub fn svd_directives(path: &str) -> Result<Vec<Directive>, String> {
    crate::kuna_svd::load(path)
}

// Called by `decompile_all::load_program`: the staged memory map, loaded in
// place of the binary.
pub(crate) fn staged_memory_map(binary: &str, spec_roots: &[String]) -> Option<KunaResult<ConsoleProgram>> {
    let staged = STAGED_MAP.with_borrow_mut(Option::take)?;
    Some(Bootstrap::new(spec_roots).target(&staged.target).arm_isa(staged.isa).memory_map(binary, &staged.map).map(
        |mut prog| {
            if staged.view {
                prog.kirin_drop_entries();
            }
            prog
        },
    ))
}

// Called by `decompile_all::decompile_entries`.
pub(crate) fn tokens_wanted() -> bool {
    TOKENS.get()
}
