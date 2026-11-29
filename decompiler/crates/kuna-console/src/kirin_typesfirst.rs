//! (kirin) `--types-first`: the caller's `typedef` directives are the program's
//! types, and debug info only fills in what they leave out.
//!
//! Without it, `typedef` is program-scoped and lands after the analysis commit,
//! but the load-time DWARF pass has already interned its own definition under
//! the same name by then, so a caller's correction is refused ("Cannot redefine
//! a completed record") and the prototypes, globals and locals the pass built
//! keep pointing at the old layout. With it, the declarations are parsed into
//! the fresh architecture's type factory just before the load-time passes run.
//! The DWARF builder reuses a complete aggregate (or a same-width enum) that
//! already holds a name, so everything it builds names the caller's type.
//!
//! The CLI hands the directives over before the bootstrap ([`stage`]); the
//! bootstrap parses them ([`apply`]); [`outcome`] gives each one's result to the
//! program-scoped pass, which reports it in place of parsing it again.
//!
//! A caller that builds types itself (`kuna serve`, which installs exact record
//! layouts) stages an installer instead ([`stage_installer`]); it runs at the
//! same point, after any staged declarations.

use std::cell::RefCell;

use kuna_decomp::architecture::Architecture;

use crate::assertions::{Body, Directive};
use crate::grammar::DataOrg;

#[derive(Default)]
struct State {
    staged: Vec<String>,
    /// Each parsed declaration and its result, in directive order.
    parsed: Vec<(String, Result<(), String>)>,
}

/// Builds types into a fresh architecture before its load-time passes.
pub type Installer = Box<dyn FnOnce(&Architecture)>;

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static INSTALLER: RefCell<Option<Installer>> = const { RefCell::new(None) };
}

/// Stage `install` for the next bootstrap on this thread. [`stage`] leaves it
/// in place, so it may be staged before the CLI's loader runs.
pub fn stage_installer(install: Installer) {
    INSTALLER.with(|slot| *slot.borrow_mut() = Some(install));
}

fn declaration(decl: &str) -> String {
    let decl = decl.trim();
    if decl.ends_with(';') { decl.to_string() } else { format!("{decl};") }
}

/// Stage the `typedef` directives of `directives` for the next bootstrap on
/// this thread (none when `on` is false, which clears an earlier stage).
pub fn stage(directives: &[Directive], on: bool) {
    let staged = if on {
        directives
            .iter()
            .filter_map(|d| match &d.body {
                Body::Typedef { decl } => Some(declaration(decl)),
                _ => None,
            })
            .collect()
    } else {
        Vec::new()
    };
    STATE.with(|s| *s.borrow_mut() = State { staged, parsed: Vec::new() });
}

/// Parse the staged declarations into `arch`'s types (the bootstrap calls this
/// right before the load-time analysis passes).
pub fn apply(arch: &Architecture) {
    let staged = STATE.with(|s| std::mem::take(&mut s.borrow_mut().staged));
    let installer = INSTALLER.with(|slot| slot.borrow_mut().take());
    if staged.is_empty() {
        if let Some(install) = installer {
            let _load = arch.load_scope();
            install(arch);
        }
        return;
    }
    let _load = arch.load_scope();
    let (addr_size, word_size) = arch.data_org();
    let models: Vec<String> = arch.proto_model_names().map(str::to_string).collect();
    let parsed = staged
        .into_iter()
        .map(|text| {
            let result = crate::grammar::parse_c(&text, arch.types(), DataOrg { addr_size, word_size }, &models, |_, _| Ok(()))
                .map_err(|e| e.explain().to_string());
            (text, result)
        })
        .collect();
    STATE.with(|s| s.borrow_mut().parsed = parsed);
    if let Some(install) = installer {
        install(arch);
    }
}

/// The result of `decl` if it was parsed before the analysis passes.
pub fn outcome(decl: &str) -> Option<Result<(), String>> {
    let text = declaration(decl);
    STATE.with(|s| s.borrow().parsed.iter().find(|(t, _)| *t == text).map(|(_, r)| r.clone()))
}
