//! (kirin) `kuna serve --decode`: `raw-pcode` and `disassemble` runs on a
//! program loaded once.
//!
//! Each `run` request names a command and its arguments as the CLI takes them.
//! The server loads the program that run would load, unless it holds it
//! already ([`crate::disassemble::kirin_preload`]), then forks a child that
//! runs the command unchanged with its standard streams captured. The child
//! answers with the command's exit status and the lengths of its output and
//! diagnostics, which follow the answer line as they were written. A lift
//! can leave decoding context behind, and the child's copy is discarded with
//! it, so every answer is the one a fresh process gives.

use std::io::{Read, Seek, Write};
use std::os::fd::AsRawFd;

use super::Fields;

/// The commands a request may run.
pub(super) const COMMANDS: [&str; 2] = ["raw-pcode", "disassemble"];

/// Loads the program `command` with `argv` would load, unless it is loaded.
pub(super) fn prepare(command: &str, argv: &[String]) -> Result<(), String> {
    crate::disassemble::kirin_preload::prepare(command, argv)
}

/// Runs `command` as `main` runs it, in the request's child: its status, and
/// its output then its diagnostics as the payload.
pub(super) fn run(command: &str, argv: &[String]) -> (Fields, Vec<u8>) {
    let captured = (|| -> std::io::Result<(i32, Vec<u8>, Vec<u8>)> {
        let mut out = tempfile::tempfile()?;
        let mut err = tempfile::tempfile()?;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        unsafe {
            libc::dup2(out.as_raw_fd(), 1);
            libc::dup2(err.as_raw_fd(), 2);
        }
        let status = std::panic::catch_unwind(|| invoke(command, argv)).unwrap_or(101);
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        let read = |file: &mut std::fs::File| -> std::io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            file.rewind()?;
            file.read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        Ok((status, read(&mut out)?, read(&mut err)?))
    })();
    match captured {
        Ok((status, mut stdout, stderr)) => {
            let fields = vec![
                ("ok", "true".into()),
                ("status", status.to_string()),
                ("stdout", stdout.len().to_string()),
                ("stderr", stderr.len().to_string()),
                ("peak", peak().to_string()),
            ];
            stdout.extend_from_slice(&stderr);
            if stdout.is_empty() {
                // The payload's newline still follows, so the answer ends with one.
                return (fields, Vec::new());
            }
            (fields, stdout)
        }
        Err(error) => (super::failure(&format!("could not capture the run: {error}")), Vec::new()),
    }
}

/// `main`'s dispatch for `command`, after the argument preprocessing it does.
fn invoke(command: &str, argv: &[String]) -> i32 {
    let mut rest = argv.to_vec();
    if let Err(e) = crate::args::take_global_image(&mut rest).and_then(|()| crate::args::lower_deobfuscate(&mut rest)) {
        eprintln!("error: {e}");
        return 2;
    }
    let follow_limit = match crate::followimages::take_limit(&mut rest) {
        Ok(limit) => limit,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let _staged = match crate::armember::resolve(command, &mut rest) {
        Ok(crate::armember::Resolved::Run(staged)) => staged,
        Ok(crate::armember::Resolved::Done(code)) => return code,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    crate::loadtime::export_image_selection(&rest);
    crate::followimages::apply(command, &mut rest, follow_limit);
    crate::runtime_hints::note_for_invocation(command, &rest);
    match command {
        "raw-pcode" => crate::disassemble::raw_pcode::run(&rest),
        _ => crate::disassemble::run(&rest),
    }
}

/// This process's peak resident memory in bytes. A forked child's counts
/// the pages it shares with the server, so it overstates what the request
/// alone needed.
fn peak() -> u64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        return 0;
    }
    let peak = usage.ru_maxrss.max(0) as u64;
    // Bytes on macOS, KiB elsewhere.
    if cfg!(target_os = "macos") { peak } else { peak * 1024 }
}
