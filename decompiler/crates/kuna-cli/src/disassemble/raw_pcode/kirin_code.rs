//! (kirin) A program loaded once for lifting many code windows, each lifted as
//! `kuna raw-pcode` lifts its window. A child of `raw_pcode`, so it reuses the
//! command's own loader, window resolution and lift.

use super::*;

/// A program loaded for lifting code windows.
pub struct CodeImage {
    args: DisArgs,
    prog: ConsoleProgram,
    // The load this image came from, which owns a staged archive member.
    _load: Option<crate::kirin::Load>,
}

impl CodeImage {
    // Loads the program `raw-pcode` loads for a window its caller bounds
    // (`kirin::Load::code_image`). The target operand of `argv` is unused: each
    // window names its own.
    pub(crate) fn load(argv: &[String]) -> Result<Self, String> {
        let args = parse_args_for(argv, "raw-pcode")?;
        let options = mode_options_for_binary(args.mode.as_deref(), &args.binary, args.options.clone())?;
        let mut prog = if args.raw_base.is_some() {
            load_program(&load_args(&args, options), DriverDefaults::RawView)?
        } else {
            // `load_target` falls back to the whole-image discovery walk only to
            // name the window's start. The lift is the same either way.
            load_program(&load_args(&args, windowed_options(&options, &args.options)), DriverDefaults::Inventory)?
        };
        kuna_decomp::kuna_mipsunaligned::paint(prog.arch_mut());
        Ok(CodeImage { args, prog, _load: None })
    }

    pub(crate) fn keeping(mut self, load: crate::kirin::Load) -> Self {
        self._load = Some(load);
        self
    }

    pub fn program(&self) -> &ConsoleProgram {
        &self.prog
    }

    /// Resolves the window that starts at the input address `start` and calls
    /// `walk` on it, with Thumb decoding on for an odd ARM code pointer.
    ///
    /// The window ends after `count` instructions or `bytes` bytes, whichever
    /// comes first, and never runs past mapped memory.
    ///
    /// # Errors
    ///
    /// Returns an error if `start` is not mapped or conflicts with `--isa`.
    pub fn window<R>(
        &self,
        start: u64,
        count: Option<usize>,
        bytes: Option<u64>,
        walk: impl FnOnce(&ConsoleProgram, &Window) -> R,
    ) -> Result<R, String> {
        let mut args = DisArgs { spec: format!("0x{start:x}"), by_address: true, count, bytes, ..self.args.clone() };
        let thumb = if args.raw_base.is_some() { None } else { thumb_pointer(&self.prog, &args)? };
        if let Some(vma) = thumb {
            args.spec = format!("0x{vma:x}");
        }
        let region = resolve_region(&self.prog, &args)?;
        require_mapped(&args, &self.prog, &region)?;
        let window = Window { region, count };
        match thumb {
            Some(vma) => self.prog.with_thumb_pointer(vma, || walk(&self.prog, &window)).map_err(|e| e.to_string()),
            None => Ok(walk(&self.prog, &window)),
        }
    }
}

/// A resolved code window. Offsets are the engine's byte offsets; addresses are
/// in the program's input units, which differ for a raw image of wide words.
pub struct Window {
    region: Region,
    count: Option<usize>,
}

impl Window {
    /// Converts a byte offset to an address in the program's units.
    pub fn address(&self, offset: u64) -> u64 {
        self.region.address(offset)
    }

    /// Lifts the window as `raw-pcode` walks it, calling `row` with each instruction.
    ///
    /// `row` runs right after its instruction lifts, so the translator still
    /// holds that lift's state, such as its context commits. A code unit that
    /// does not decode ends the walk, unless `skip` takes it: then the walk goes
    /// on at the next code unit. `skip` gets the unit's byte offset and why it
    /// did not lift.
    pub fn walk(
        &self,
        prog: &ConsoleProgram,
        skip: impl FnMut(u64, &str) -> bool,
        mut row: impl FnMut(Lifted),
    ) -> Walked {
        walk(prog, &self.region, self.count, skip, |lift| {
            row(Lifted {
                offset: lift.addr,
                size: lift.size,
                bytes: lift.bytes,
                mnemonic: lift.mnemonic,
                operands: lift.operands,
                pieces: lift.pieces,
                ops: lift.ops,
            })
        })
    }

    /// Lists the window as `disassemble --as code` does, with a delay slot as an
    /// instruction of its own. Row addresses are byte offsets.
    pub fn disassemble(&self, prog: &ConsoleProgram) -> Vec<disasm::Row> {
        disasm::walk(prog, &self.region.window(), self.count, false).rows
    }
}

/// Why a walk over a window stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// An instruction did not lift.
    DecodeError,
    /// The walk listed as many instructions as the window allows.
    InstructionLimit,
    /// Mapped memory ended before the window did.
    MappedEnd,
    /// The window ended.
    RangeEnd,
}

impl Stop {
    /// Returns the name `raw-pcode --json` gives the reason.
    pub(super) fn name(self) -> &'static str {
        match self {
            Stop::DecodeError => "decode_error",
            Stop::InstructionLimit => "instruction_limit",
            Stop::MappedEnd => "mapped_end",
            Stop::RangeEnd => "range_end",
        }
    }
}

/// How a walk over a window ended.
pub struct Walked {
    /// Instructions listed, not counting skipped code units.
    pub listed: usize,
    /// Byte offset the walk stopped at.
    pub end: u64,
    /// Why the instruction at `end` did not lift, if the walk stopped there.
    pub error: Option<String>,
    pub stop: Stop,
    /// If true, the window holds more code than the walk listed: it stopped at a
    /// failed lift or at the cap of a window the caller did not bound.
    pub truncated: bool,
    /// Notes on the window, such as code lifted from a data section.
    pub notes: Vec<String>,
}

/// Lifts forward from the start of `region` until the window, the count, the
/// derived cap or a failed lift ends it. This is the walk of `raw-pcode`.
pub(super) fn walk(
    prog: &ConsoleProgram,
    region: &Region,
    count: Option<usize>,
    mut skip: impl FnMut(u64, &str) -> bool,
    mut row: impl FnMut(Lift),
) -> Walked {
    let mut notes = data_notes(prog, region);
    let limit = count.unwrap_or(if region.derived { DERIVED_INSTRUCTION_CAP } else { usize::MAX });
    let stop = region.stop();
    let (mut addr, mut listed) = (region.start, 0usize);
    let mut error = None;
    while listed < limit && stop.is_none_or(|end| addr < end) {
        match lift(prog, region, addr, stop) {
            Ok(lifted) => {
                addr = lifted.end();
                listed += 1;
                row(lifted);
            }
            Err(message) if undecodable(prog, region, addr) && skip(addr, &message) => {
                addr += region.word_size.max(1);
            }
            Err(message) => {
                error = Some(message);
                break;
            }
        }
    }
    let reason = if error.is_some() {
        Stop::DecodeError
    } else if listed == limit && stop.is_none_or(|end| addr < end) {
        Stop::InstructionLimit
    } else if cut_short_by_image(region, count, listed, addr) {
        notes.push(image_bound_note(prog, region));
        Stop::MappedEnd
    } else {
        Stop::RangeEnd
    };
    let truncated = match reason {
        Stop::DecodeError => true,
        Stop::InstructionLimit => count.is_none(),
        Stop::MappedEnd | Stop::RangeEnd => false,
    };
    Walked { listed, end: addr, error, stop: reason, truncated, notes }
}

// Checks that the code unit at `addr` does not decode, as opposed to a lift that
// failed for another reason, such as an instruction crossing the window's end.
fn undecodable(prog: &ConsoleProgram, region: &Region, addr: u64) -> bool {
    (region.word_size > 1 && !addr.is_multiple_of(region.word_size)) || prog.raw_pcode_at(addr).is_err()
}

/// One lifted instruction.
pub struct Lifted {
    pub offset: u64,
    pub size: u64,
    pub bytes: Vec<u8>,
    pub mnemonic: String,
    pub operands: String,
    pub pieces: Vec<kuna_console::engine::OperandPiece>,
    pub ops: Vec<RawPcodeOp>,
}
