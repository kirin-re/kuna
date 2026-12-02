//! (kirin) `kuna serve`: one program kept loaded, answering decompile requests.
//!
//! `kuna serve BIN [decompile-all load flags]` loads nothing until the first
//! request, which must be `load`: it carries the program's types as exact
//! layouts ([`layouts`]) and the program-scoped directives (`prototype`, `data`,
//! `typedef`, ...). The program is then built exactly as `kuna decompile` builds
//! it (`decompile_all::load_program`), the layouts installed where
//! `--types-first` parses its declarations, before the load-time passes. Each
//! later `decompile` request names one function, its function-scoped directives
//! (`name`, `type`, `comment`, ...) and an output language, and is answered
//! with `decompile-all --json`'s document for it.
//!
//! A decompile leaves state behind in the program (a callee's prototype, types
//! it interned), so a second request in the same process could read differently
//! from the same request in a fresh `kuna decompile`. On Unix every request
//! therefore runs in a forked child, on a copy of the loaded program that is
//! thrown away with it: answers match the CLI's, several requests run at once,
//! `cancel` kills one child, and a child that crashes or exceeds its memory
//! takes only its own request with it. Elsewhere requests run in the server
//! itself, one at a time.
//!
//! The protocol is one JSON object per line on stdin and one per line on
//! stdout. Each answer line starts with [`MARK`], so other output on stdout is
//! never mistaken for one, and carries its request's `id`.

// `run` requests need fork; elsewhere they are refused.
#[cfg(unix)]
mod decode;
mod export;
mod identify;
mod layouts;

use std::io::Write;
use std::time::Instant;

use kuna_console::assertions::Directive;
use kuna_console::engine::{ConsoleProgram, EntrySelector};
use serde::Deserialize;

use crate::decompile_all::{self, Args, DriverDefaults};

/// The prefix of every answer line.
pub(crate) const MARK: &str = "kirin-serve ";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
enum Request {
    Load {
        id: u64,
        #[serde(default)]
        types: layouts::Types,
        #[serde(default)]
        assertions: Vec<String>,
        /// Bytes each request may allocate beyond the loaded program (Linux).
        memory: Option<u64>,
    },
    Decompile {
        id: u64,
        address: u64,
        /// Program-scoped directives (`prototype`, `data`) for this request
        /// only, applied to its copy of the program before it decompiles.
        #[serde(default)]
        program: Vec<String>,
        /// Function-scoped directives (`name`, `type`, `comment`, ...).
        #[serde(default)]
        assertions: Vec<String>,
        /// A print language (`rust-language`); none keeps the program's.
        language: Option<String>,
        /// Values split out of their variables (`kuna_console::kirin_split`),
        /// as `--tokens` reports them.
        #[serde(default)]
        splits: Vec<SplitAt>,
        /// Union fields forced at edges (`kuna_console::kirin_unionfacet`),
        /// as `--tokens` reports the edges.
        #[serde(default)]
        facets: Vec<FacetAt>,
    },
    /// Library function names at the caller's function starts ([`identify`]).
    Identify {
        id: u64,
        functions: Vec<identify::Start>,
        #[serde(default)]
        flirt: Vec<std::path::PathBuf>,
        #[serde(default)]
        fid: Vec<std::path::PathBuf>,
        #[serde(default)]
        lanes: Option<usize>,
    },
    /// Fingerprints and patterns of named functions ([`export`]).
    SignatureRecords {
        id: u64,
        functions: Vec<export::Named>,
        #[serde(default)]
        lanes: Option<usize>,
    },
    /// Signature files from `signature-records` answers ([`export`]).
    WriteSignatures {
        id: u64,
        records: Vec<export::Record>,
        #[serde(default)]
        flirt: Option<std::path::PathBuf>,
        #[serde(default)]
        fid: Option<std::path::PathBuf>,
        #[serde(default)]
        library: String,
    },
    /// A `raw-pcode` or `disassemble` run, answered as the command would
    /// answer it, on the program loaded once for it ([`decode`]).
    Run {
        id: u64,
        /// The command's name, then its arguments.
        argv: Vec<String>,
        /// Bytes the request may allocate beyond the loaded program (Linux).
        memory: Option<u64>,
    },
    Cancel {
        id: u64,
    },
}

type Fields = Vec<(&'static str, String)>;

fn line(id: u64, fields: &Fields) -> String {
    let mut line = format!("{MARK}{{\"id\":{id}");
    for (key, value) in fields {
        line.push_str(&format!(",\"{key}\":{value}"));
    }
    line.push_str("}\n");
    line
}

fn failure(error: &str) -> Fields {
    vec![("ok", "false".into()), ("error", serde_json::to_string(error).unwrap())]
}

fn emit(text: &str) {
    emit_bytes(text.as_bytes());
}

fn emit_bytes(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(bytes);
    let _ = out.flush();
}

fn parse_directives(texts: &[String]) -> Result<Vec<Directive>, String> {
    let mut out = Vec::new();
    for text in texts {
        out.extend(crate::assertdecl::parse_flag(text).map_err(|e| format!("{text}: {e}"))?);
    }
    Ok(out)
}

struct Session {
    args: Args,
    prog: ConsoleProgram,
    declared: crate::funcdecl::Declared,
    memory: Option<u64>,
}

pub(crate) fn run(argv: &[String]) -> i32 {
    if argv.first().is_some_and(|arg| arg == "--decode") {
        return serve(None);
    }
    let mut argv = argv.to_vec();
    // An archive member is staged to a file, as for the CLI's image commands.
    let _staged = match crate::armember::resolve("decompile-all", &mut argv) {
        Ok(crate::armember::Resolved::Run(staged)) => staged,
        Ok(crate::armember::Resolved::Done(code)) => return code,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let mut args = match decompile_all::parse_args(&argv, "decompile-all") {
        Ok(args) => args,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    args.json = true;
    serve(Some(args))
}

/// Runs `work` and turns a panic into an answer.
fn guarded(work: impl FnOnce() -> Result<Fields, String>) -> (Fields, bool) {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(Ok(fields)) => (fields, false),
        Ok(Err(error)) => (failure(&error), false),
        Err(panic) => {
            let message = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown panic".into());
            (failure(&format!("the engine panicked: {message}")), true)
        }
    }
}

fn load(
    args: &mut Option<Args>,
    types: layouts::Types,
    assertions: &[String],
    memory: Option<u64>,
) -> Result<(Session, Fields), String> {
    let mut args = args.take().ok_or("the program is already loaded")?;
    let state = parse_directives(assertions)?;
    args.assertions.extend(state);
    let installed = layouts::stage(types);
    let started = Instant::now();
    let prog = decompile_all::load_program(&args, DriverDefaults::Decompile)?;
    let seconds = started.elapsed().as_secs_f64();
    let declared = crate::funcdecl::Declared::of(&prog);
    let document = decompile_all::render_result_json(
        &args.binary,
        &[],
        &args.options,
        None,
        &prog.assertion_outcomes(),
        &Default::default(),
        &declared,
        args.omit,
    );
    let fields = vec![
        ("ok", "true".into()),
        ("seconds", format!("{seconds}")),
        ("functions", prog.function_entries_executable().len().to_string()),
        ("types", layouts::report(&installed)),
        ("document", compact(&document)?),
    ];
    Ok((Session { args, prog, declared, memory }, fields))
}

fn decompile(
    session: &mut Session,
    address: u64,
    program: &[String],
    assertions: &[String],
    language: Option<&str>,
    splits: &[SplitAt],
    facets: &[FacetAt],
) -> Result<Fields, String> {
    let program = parse_directives(program)?;
    let local = parse_directives(assertions)?;
    let Session { args, prog, declared, .. } = session;
    // This request's program facts, on its own copy (see the module docs).
    let mut outcomes = Vec::new();
    if !program.is_empty() {
        use kuna_console::assertions::Body;
        if !program.iter().all(|d| matches!(d.body, Body::Prototype { .. } | Body::Data { .. })) {
            return Err("only prototype and data directives may be sent per request".into());
        }
        prog.set_assertions(program);
        kuna_console::assertions::apply_program_scoped(prog);
        outcomes = prog.assertion_outcomes();
    }
    prog.set_assertions(local);
    args.addrs = vec![EntrySelector::Numeric(address)];
    let mut options = args.options.clone();
    if let Some(language) = language {
        prog.arch_mut().set_print_language_checked(language).map_err(|e| e.explain().to_string())?;
        options.push(("setlanguage".into(), language.to_string()));
    }
    let targets = decompile_all::resolve_targets(prog, args)?;
    if targets.is_empty() {
        return Err(format!("no function at 0x{address:x}"));
    }
    let interior = crate::interior::selections(prog, args, &targets);
    kuna_console::kirin_split::stage(splits.iter().map(SplitAt::split).collect::<Result<_, _>>()?);
    kuna_console::kirin_unionfacet::stage(facets.iter().map(FacetAt::facet).collect::<Result<_, _>>()?);
    let funcs = decompile_all::decompile_entries(prog, args, targets, false, true);
    let split_outcomes = kuna_console::kirin_split::outcomes();
    kuna_console::kirin_split::stage(Vec::new());
    let facet_outcomes = kuna_console::kirin_unionfacet::outcomes();
    kuna_console::kirin_unionfacet::stage(Vec::new());
    outcomes.extend(prog.assertion_outcomes());
    let error = funcs.iter().find_map(|f| f.error.clone());
    let document = decompile_all::render_result_json(
        &args.binary,
        &funcs,
        &options,
        error.as_deref(),
        &outcomes,
        &interior,
        declared,
        args.omit,
    );
    let mut fields = vec![("ok", "true".into()), ("document", compact(&document)?)];
    if !splits.is_empty() {
        fields.push(("splits", serde_json::to_string(&split_outcomes).unwrap()));
    }
    if !facets.is_empty() {
        fields.push(("facets", serde_json::to_string(&facet_outcomes).unwrap()));
    }
    Ok(fields)
}

/// A split as a request states it; the hash is hexadecimal text, since JSON
/// numbers lose precision past 2^53.
#[derive(Deserialize)]
struct SplitAt {
    address: u64,
    hash: String,
    size: i32,
}

impl SplitAt {
    fn split(&self) -> Result<kuna_console::kirin_split::Split, String> {
        let digits = self.hash.strip_prefix("0x").unwrap_or(&self.hash);
        let hash = u64::from_str_radix(digits, 16).map_err(|_| format!("bad split hash {}", self.hash))?;
        Ok(kuna_console::kirin_split::Split { address: self.address, hash, size: self.size })
    }
}

/// A forced union field as a request states it: the edge as `--tokens`
/// reports it, and the field's index in the union.
#[derive(Deserialize)]
struct FacetAt {
    address: u64,
    hash: String,
    union: String,
    field: i32,
}

impl FacetAt {
    fn facet(&self) -> Result<kuna_console::kirin_unionfacet::Facet, String> {
        let digits = self.hash.strip_prefix("0x").unwrap_or(&self.hash);
        let hash = u64::from_str_radix(digits, 16).map_err(|_| format!("bad facet hash {}", self.hash))?;
        Ok(kuna_console::kirin_unionfacet::Facet { address: self.address, hash, union: self.union.clone(), field: self.field })
    }
}

/// The document on one line.
fn compact(document: &str) -> Result<String, String> {
    let value: serde_json::Value =
        serde_json::from_str(document).map_err(|e| format!("engine document: {e}"))?;
    Ok(serde_json::to_string(&value).unwrap())
}

#[cfg(not(unix))]
fn serve(args: Option<Args>) -> i32 {
    use std::io::BufRead;
    let mut pending = args;
    let mut session = None;
    for text in std::io::stdin().lock().lines() {
        let Ok(text) = text else { break };
        if text.trim().is_empty() {
            continue;
        }
        let request: Request = match serde_json::from_str(&text) {
            Ok(request) => request,
            Err(e) => {
                emit(&line(0, &failure(&format!("unreadable request: {e}"))));
                continue;
            }
        };
        let (id, (fields, fatal)) = match request {
            Request::Load { id, types, assertions, memory } => (id, guarded(|| {
                let (loaded, fields) = load(&mut pending, types, &assertions, memory)?;
                session = Some(loaded);
                Ok(fields)
            })),
            Request::Decompile { id, address, program, assertions, language, splits, facets } => (id, guarded(|| {
                let session = session.as_mut().ok_or("load the program first")?;
                decompile(session, address, &program, &assertions, language.as_deref(), &splits, &facets)
            })),
            Request::Identify { id, functions, flirt, fid, lanes } => (id, guarded(|| {
                let session = session.as_ref().ok_or("load the program first")?;
                let query = identify::Query { functions: &functions, flirt: &flirt, fid: &fid, lanes };
                identify::identify(&session.prog, &session.args.binary, query)
            })),
            Request::SignatureRecords { id, functions, lanes } => (id, guarded(|| {
                let session = session.as_ref().ok_or("load the program first")?;
                export::records(&session.prog, &session.args.binary, &functions, lanes)
            })),
            Request::WriteSignatures { id, records, flirt, fid, library } => (id, guarded(|| {
                let session = session.as_ref().ok_or("load the program first")?;
                let request = export::Write { records: &records, flirt: flirt.as_ref(), fid: fid.as_ref(), library: &library };
                export::write(&session.prog, &session.args.binary, request)
            })),
            // Each run needs a fresh copy of the loaded program (`decode`).
            Request::Run { id, .. } => (id, (failure("decoding requests need fork (Unix)"), false)),
            Request::Cancel { id } => (id, (failure("requests run one at a time here"), false)),
        };
        emit(&line(id, &fields));
        if fatal {
            return 101;
        }
    }
    0
}

#[cfg(unix)]
fn serve(args: Option<Args>) -> i32 {
    unix::serve(args)
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::collections::BTreeMap;

    /// A request running in a child.
    struct Child {
        id: u64,
        /// The read end of the pipe the child answers on.
        pipe: libc::c_int,
        answer: Vec<u8>,
        cancelled: bool,
    }

    fn read_some(fd: libc::c_int, into: &mut Vec<u8>) -> isize {
        let mut chunk = [0u8; 65536];
        let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n > 0 {
            into.extend_from_slice(&chunk[..n as usize]);
        }
        n
    }

    fn write_all(fd: libc::c_int, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let n = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
            if n <= 0 {
                return;
            }
            bytes = &bytes[n as usize..];
        }
    }

    /// The data segment this process has now (`VmData`, Linux), which a child
    /// inherits and its memory limit must leave room for.
    fn data_bytes() -> Option<u64> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|l| l.starts_with("VmData:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kib * 1024)
    }

    /// Forks a child that answers `id` on a pipe with `work`'s result.
    fn spawn(
        id: u64,
        memory: Option<u64>,
        work: impl FnOnce() -> Fields,
    ) -> Result<(libc::pid_t, Child), String> {
        spawn_with_payload(id, memory, || (work(), Vec::new()))
    }

    /// [`spawn`], with bytes after the answer line (then a newline), whose
    /// length the answer states.
    fn spawn_with_payload(
        id: u64,
        memory: Option<u64>,
        work: impl FnOnce() -> (Fields, Vec<u8>),
    ) -> Result<(libc::pid_t, Child), String> {
        let mut fds = [0 as libc::c_int; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err("could not create a pipe".into());
        }
        let _ = std::io::stdout().flush();
        let limit = memory.and_then(|extra| data_bytes().map(|now| now + extra));
        match unsafe { libc::fork() } {
            -1 => {
                unsafe {
                    libc::close(fds[0]);
                    libc::close(fds[1]);
                }
                Err("could not start a request".into())
            }
            0 => {
                unsafe {
                    libc::close(fds[0]);
                    #[cfg(target_os = "linux")]
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                }
                if let Some(limit) = limit {
                    // Never above the limit the server itself runs under.
                    let mut current = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                    unsafe { libc::getrlimit(libc::RLIMIT_DATA, &mut current) };
                    let limit = (limit as libc::rlim_t).min(current.rlim_max);
                    let rlimit = libc::rlimit { rlim_cur: limit, rlim_max: limit };
                    unsafe { libc::setrlimit(libc::RLIMIT_DATA, &rlimit) };
                }
                let (fields, payload) = work();
                write_all(fds[1], line(id, &fields).as_bytes());
                if !payload.is_empty() {
                    write_all(fds[1], &payload);
                    write_all(fds[1], b"\n");
                }
                unsafe { libc::_exit(0) }
            }
            pid => {
                unsafe { libc::close(fds[1]) };
                Ok((pid, Child { id, pipe: fds[0], answer: Vec::new(), cancelled: false }))
            }
        }
    }

    pub(super) fn serve(args: Option<Args>) -> i32 {
        let mut pending = args;
        let mut session: Option<Session> = None;
        let mut input = Vec::new();
        let mut children: BTreeMap<libc::pid_t, Child> = BTreeMap::new();
        let mut closed = false;
        loop {
            // Whole lines first.
            while let Some(end) = input.iter().position(|b| *b == b'\n') {
                let text: Vec<u8> = input.drain(..=end).collect();
                let text = String::from_utf8_lossy(&text);
                if text.trim().is_empty() {
                    continue;
                }
                let request: Request = match serde_json::from_str(&text) {
                    Ok(request) => request,
                    Err(e) => {
                        emit(&line(0, &failure(&format!("unreadable request: {e}"))));
                        continue;
                    }
                };
                match request {
                    Request::Load { id, types, assertions, memory } => {
                        let (fields, fatal) = guarded(|| {
                            let (loaded, fields) = load(&mut pending, types, &assertions, memory)?;
                            session = Some(loaded);
                            Ok(fields)
                        });
                        emit(&line(id, &fields));
                        if fatal {
                            return 101;
                        }
                    }
                    Request::Decompile { id, address, program, assertions, language, splits, facets } => {
                        let Some(loaded) = session.as_mut() else {
                            emit(&line(id, &failure("load the program first")));
                            continue;
                        };
                        let memory = loaded.memory;
                        let started = spawn(id, memory, || {
                            guarded(|| {
                                decompile(loaded, address, &program, &assertions, language.as_deref(), &splits, &facets)
                            })
                            .0
                        });
                        match started {
                            Ok((pid, child)) => {
                                children.insert(pid, child);
                            }
                            Err(error) => emit(&line(id, &failure(&error))),
                        }
                    }
                    Request::Identify { id, functions, flirt, fid, lanes } => {
                        let Some(loaded) = session.as_ref() else {
                            emit(&line(id, &failure("load the program first")));
                            continue;
                        };
                        let started = spawn(id, loaded.memory, || {
                            guarded(|| {
                                let query = identify::Query { functions: &functions, flirt: &flirt, fid: &fid, lanes };
                                identify::identify(&loaded.prog, &loaded.args.binary, query)
                            })
                            .0
                        });
                        match started {
                            Ok((pid, child)) => {
                                children.insert(pid, child);
                            }
                            Err(error) => emit(&line(id, &failure(&error))),
                        }
                    }
                    Request::SignatureRecords { id, functions, lanes } => {
                        let Some(loaded) = session.as_ref() else {
                            emit(&line(id, &failure("load the program first")));
                            continue;
                        };
                        let started = spawn(id, loaded.memory, || {
                            guarded(|| export::records(&loaded.prog, &loaded.args.binary, &functions, lanes)).0
                        });
                        match started {
                            Ok((pid, child)) => {
                                children.insert(pid, child);
                            }
                            Err(error) => emit(&line(id, &failure(&error))),
                        }
                    }
                    Request::WriteSignatures { id, records, flirt, fid, library } => {
                        let Some(loaded) = session.as_ref() else {
                            emit(&line(id, &failure("load the program first")));
                            continue;
                        };
                        let started = spawn(id, loaded.memory, || {
                            guarded(|| {
                                let request = export::Write {
                                    records: &records,
                                    flirt: flirt.as_ref(),
                                    fid: fid.as_ref(),
                                    library: &library,
                                };
                                export::write(&loaded.prog, &loaded.args.binary, request)
                            })
                            .0
                        });
                        match started {
                            Ok((pid, child)) => {
                                children.insert(pid, child);
                            }
                            Err(error) => emit(&line(id, &failure(&error))),
                        }
                    }
                    Request::Run { id, argv, memory } => {
                        let Some((command, rest)) = argv.split_first() else {
                            emit(&line(id, &failure("no command")));
                            continue;
                        };
                        if !decode::COMMANDS.contains(&command.as_str()) {
                            emit(&line(id, &failure(&format!("cannot run {command}"))));
                            continue;
                        }
                        // A program that does not load here loads in the
                        // request, which reports why as the command would.
                        let _ = guarded(|| decode::prepare(command, rest).map(|()| Vec::new()));
                        let started = spawn_with_payload(id, memory, || decode::run(command, rest));
                        match started {
                            Ok((pid, child)) => {
                                children.insert(pid, child);
                            }
                            Err(error) => emit(&line(id, &failure(&error))),
                        }
                    }
                    Request::Cancel { id } => {
                        for (pid, child) in children.iter_mut() {
                            if child.id == id {
                                child.cancelled = true;
                                unsafe { libc::kill(*pid, libc::SIGKILL) };
                            }
                        }
                    }
                }
            }
            if closed && children.is_empty() {
                return 0;
            }
            // Wait for input or a child's answer.
            let mut polled: Vec<libc::pollfd> = Vec::with_capacity(children.len() + 1);
            if !closed {
                polled.push(libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 });
            }
            let pids: Vec<libc::pid_t> = children.keys().copied().collect();
            for pid in &pids {
                polled.push(libc::pollfd { fd: children[pid].pipe, events: libc::POLLIN, revents: 0 });
            }
            let ready = unsafe { libc::poll(polled.as_mut_ptr(), polled.len() as libc::nfds_t, -1) };
            if ready < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return 1;
            }
            let mut slots = polled.iter();
            if !closed {
                let stdin = slots.next().unwrap();
                if stdin.revents != 0 && read_some(0, &mut input) <= 0 {
                    // The caller is gone: finish what runs, then stop.
                    closed = true;
                    for pid in children.keys() {
                        unsafe { libc::kill(*pid, libc::SIGKILL) };
                    }
                }
            }
            for (pid, slot) in pids.iter().zip(slots) {
                if slot.revents == 0 {
                    continue;
                }
                let child = children.get_mut(pid).unwrap();
                if read_some(child.pipe, &mut child.answer) > 0 {
                    continue;
                }
                // The child closed its pipe: it has answered or died.
                let child = children.remove(pid).unwrap();
                unsafe { libc::close(child.pipe) };
                let mut status = 0;
                unsafe { libc::waitpid(*pid, &mut status, 0) };
                let answered = child.answer.ends_with(b"\n");
                if answered {
                    emit_bytes(&child.answer);
                } else if child.cancelled {
                    emit(&line(child.id, &vec![("ok", "false".into()), ("cancelled", "true".into())]));
                } else {
                    let why = if libc::WIFSIGNALED(status) {
                        let signal = libc::WTERMSIG(status);
                        if signal == libc::SIGKILL || signal == libc::SIGSEGV || signal == libc::SIGABRT {
                            format!("the engine stopped (signal {signal}); it may have run out of memory")
                        } else {
                            format!("the engine stopped (signal {signal})")
                        }
                    } else {
                        format!("the engine stopped (status {})", libc::WEXITSTATUS(status))
                    };
                    emit(&line(child.id, &failure(&why)));
                }
            }
        }
    }
}
