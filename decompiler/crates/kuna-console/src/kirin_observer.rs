//! (kirin) An observer of program loads and decompiles, through which an
//! embedding program (Kirin's engine) adds analysis of its own without
//! patching this crate further.
//!
//! The observer is installed per thread, since a program and its decompiles
//! stay on the thread that loaded it. With none installed, every hook does
//! nothing and output is upstream's.

use std::cell::RefCell;
use std::rc::Rc;

use kuna_decomp::architecture::Architecture;
use kuna_decomp::database::DynamicSymbolSpec;
use kuna_decomp::funcdata::Funcdata;
use kuna_decomp::kuna_srcmap::CodeToken;

use crate::engine::ConsoleProgram;

/// Hooks called at fixed points of a program load and of each decompile.
pub trait Observer {
    /// Runs on the fresh architecture just before the load-time analysis
    /// passes, which is where caller types must be installed for debug info
    /// to adopt them.
    fn before_analyses(&self, _arch: &Architecture) {}

    /// Returns dynamic Symbols that seed the first pass of each decompile.
    fn dynamic_symbols(&self, _prog: &ConsoleProgram) -> Vec<DynamicSymbolSpec> {
        Vec::new()
    }

    /// Runs on each function that decompiled, before it is printed.
    fn decompiled(&self, _prog: &ConsoleProgram, _fd: &mut Funcdata) {}

    /// Runs on the verified token map of each function decompiled with tokens.
    /// Token addresses are in the program's output units.
    fn tokens(&self, _prog: &ConsoleProgram, _fd: &mut Funcdata, _tokens: &[CodeToken]) {}
}

thread_local! {
    static OBSERVER: RefCell<Option<Rc<dyn Observer>>> = const { RefCell::new(None) };
}

/// Installs `observer` for this thread, or removes it with `None`.
pub fn install(observer: Option<Rc<dyn Observer>>) {
    OBSERVER.with_borrow_mut(|slot| *slot = observer);
}

fn current() -> Option<Rc<dyn Observer>> {
    OBSERVER.with_borrow(Clone::clone)
}

pub(crate) fn before_analyses(arch: &Architecture) {
    if let Some(observer) = current() {
        observer.before_analyses(arch);
    }
}

pub(crate) fn dynamic_symbols(prog: &ConsoleProgram) -> Vec<DynamicSymbolSpec> {
    current().map_or_else(Vec::new, |observer| observer.dynamic_symbols(prog))
}

pub(crate) fn decompiled(prog: &ConsoleProgram, fd: &mut Funcdata) {
    if let Some(observer) = current() {
        observer.decompiled(prog, fd);
    }
}

pub(crate) fn tokens(prog: &ConsoleProgram, fd: &mut Funcdata, tokens: &[CodeToken]) {
    if let Some(observer) = current() {
        observer.tokens(prog, fd, tokens);
    }
}
