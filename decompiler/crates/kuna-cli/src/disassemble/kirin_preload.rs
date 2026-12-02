//! (kirin) A program loaded once for `kuna serve --decode`.
//!
//! `raw-pcode` and `disassemble` load their program on every run, and for a
//! caller reading a program window by window (Kirin's background decoding)
//! that load is most of each run. The decode server loads the program a
//! request needs once, in the server ([`prepare`]), and runs each request's
//! unchanged command in a forked child. There [`take`] hands `load_target`
//! the copy the child holds in place of loading it again, only when it is the
//! program `load_target` would load itself: the same binary, options, target,
//! ISA and declared functions, chosen as it chooses between the windowed load
//! and the full one. Anything else loads as it always does, so every answer is
//! the command's own.

// The decode server runs requests only where it can fork (Unix).
#![cfg_attr(not(unix), allow(dead_code))]

use std::cell::RefCell;

use super::*;

thread_local! {
    /// The loaded programs and what each load depends on, most recently
    /// asked for last: a caller may alternate between a few (32-bit ARM
    /// asks for each instruction set).
    static LOADED: RefCell<Vec<(String, ConsoleProgram)>> = const { RefCell::new(Vec::new()) };
}

/// Programs kept loaded at once.
const KEPT: usize = 4;

/// What a load with `options` of `args`' program depends on; `None` for the
/// raw-image loader, which this does not serve.
fn key(args: &DisArgs, options: &[(String, String)]) -> Option<String> {
    if args.raw_base.is_some() {
        return None;
    }
    Some(format!(
        "{:?}",
        (
            &args.binary,
            options,
            &args.func_decls,
            &args.slice,
            &args.target,
            &args.sleighpath,
            args.isa,
            args.json,
        )
    ))
}

/// The windowed and the full load's keys, as `load_target` would choose.
fn keys(args: &DisArgs) -> Option<(String, String)> {
    let options = mode_options_for_binary(args.mode.as_deref(), &args.binary, args.options.clone()).ok()?;
    let windowed = windowed_options(&options, &args.options);
    Some((key(args, &windowed)?, key(args, &options)?))
}

/// The arguments `command` parses, as `main` would pass them: `None` when its
/// preprocessing would change them (an image or archive member selection).
fn parsed(command: &str, argv: &[String]) -> Option<DisArgs> {
    if argv.iter().any(|arg| arg.starts_with("--image") || arg.starts_with("--member") || arg.starts_with("--follow-images")) {
        return None;
    }
    let argv: Vec<String> = argv.iter().filter(|arg| *arg != "--past-undecodable").cloned().collect();
    parse_args_for(&argv, command).ok()
}

/// Loads the program a `command` run with `argv` would load, unless it is
/// loaded already: as `load_target` chooses, the windowed load, and the full
/// one too when the windowed load's answer would not be final. Run in the
/// server, before forking the request's child.
pub(crate) fn prepare(command: &str, argv: &[String]) -> Result<(), String> {
    let Some(args) = parsed(command, argv) else { return Ok(()) };
    let Some((windowed, full)) = keys(&args) else { return Ok(()) };
    let options = mode_options_for_binary(args.mode.as_deref(), &args.binary, args.options.clone())?;
    // `disassemble` asks for its view; `raw-pcode` lifts code.
    let want = if command == "raw-pcode" { ViewRequest::Code } else { args.view.unwrap_or(ViewRequest::Auto) };
    if window_is_caller_bounded(&args) {
        hold(&windowed, || load_program(&load_args(&args, windowed_options(&options, &args.options)), DriverDefaults::Inventory))?;
        let fin = LOADED.with_borrow(|loaded| {
            let (_, prog) = loaded.iter().find(|(key, _)| *key == windowed)?;
            let region = resolve_region(prog, &args).ok()?;
            Some(windowed_answer_is_final(&region, section_flags_at(prog, region.start), want))
        });
        if fin == Some(true) {
            return Ok(());
        }
    }
    hold(&full, || load_program(&load_args(&args, options.clone()), DriverDefaults::Inventory))
}

/// Keeps the program `key` names loaded, loading it with `load` if needed.
fn hold(key: &str, load: impl FnOnce() -> Result<ConsoleProgram, String>) -> Result<(), String> {
    let held = LOADED.with_borrow_mut(|loaded| {
        let index = loaded.iter().position(|(k, _)| k == key)?;
        let entry = loaded.remove(index);
        loaded.push(entry);
        Some(())
    });
    if held.is_some() {
        return Ok(());
    }
    let prog = load()?;
    LOADED.with_borrow_mut(|loaded| {
        if loaded.len() >= KEPT {
            loaded.remove(0);
        }
        loaded.push((key.to_owned(), prog));
    });
    Ok(())
}

/// The loaded program and `args`' region in it, when it is the program
/// `load_target` would end with; taken, since a child serves one request.
pub(super) fn take(args: &DisArgs, want: ViewRequest, bounded: bool) -> Option<Result<(ConsoleProgram, Region), String>> {
    // A command run on its own holds nothing, and does nothing more here.
    if LOADED.with_borrow(Vec::is_empty) {
        return None;
    }
    let (windowed, full) = keys(args)?;
    LOADED.with_borrow_mut(|loaded| {
        let windowed_at = loaded.iter().position(|(key, _)| *key == windowed).filter(|_| bounded);
        if let Some(index) = windowed_at {
            let prog = &loaded[index].1;
            if let Ok(region) = resolve_region(prog, args) {
                let section = section_flags_at(prog, region.start);
                if windowed_answer_is_final(&region, section, want) {
                    let (_, prog) = loaded.swap_remove(index);
                    return Some(Ok((prog, region)));
                }
            }
        }
        let index = loaded.iter().position(|(key, _)| *key == full)?;
        let (_, prog) = loaded.swap_remove(index);
        Some(resolve_region(&prog, args).map(|region| (prog, region)))
    })
}
