//! (kirin) Compiles `specs/` into `$OUT_DIR/specs` and writes `$OUT_DIR/specs.rs`,
//! the table `src/lib.rs` includes: `ID`, a content hash, and `FILES`, each file
//! as (`/`-joined path, bytes). SLEIGH sources are compiled, not embedded.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const SOURCES: &[&str] = &["slaspec", "sinc"];

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

// Every file under `dir`, as paths relative to `root`.
fn collect(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
    {
        let path = entry.expect("directory entry").path();
        let hidden = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            collect(root, &path, out);
        } else {
            out.push(
                path.strip_prefix(root)
                    .expect("path under the root")
                    .to_path_buf(),
            );
        }
    }
}

fn extension(path: &Path) -> &str {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
}

fn compile(source: &Path, output: &Path) {
    let argv = vec![
        "slacomp".to_string(),
        source.display().to_string(),
        output.display().to_string(),
    ];
    let status = kuna_slacomp::slacompmain::main(argv);
    assert!(
        status == std::process::ExitCode::SUCCESS,
        "slacomp failed on {}",
        source.display()
    );
}

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    // Not canonicalized: on Windows that gives a `\\?\` path, in which the `./` of a spec's
    // `@include` does not resolve.
    let root = manifest.join("../../../specs");
    assert!(root.is_dir(), "the repository's specs/ directory is missing at {}", root.display());
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("specs");
    println!("cargo:rerun-if-changed={}", root.display());

    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    for file in &files {
        if let Some(parent) = out.join(file).parent() {
            fs::create_dir_all(parent).expect("create the output tree");
        }
        if !SOURCES.contains(&extension(file)) {
            fs::copy(root.join(file), out.join(file)).expect("copy a spec file");
        }
    }

    // Each spec compiles on its own, so they are spread over the available cores.
    let specs: Vec<&PathBuf> = files
        .iter()
        .filter(|file| extension(file) == "slaspec")
        .collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for chunk in specs.chunks(specs.len().div_ceil(threads).max(1)) {
            let (root, out) = (&root, &out);
            scope.spawn(move || {
                for spec in chunk {
                    compile(&root.join(spec), &out.join(spec).with_extension("sla"));
                }
            });
        }
    });

    let mut embedded = Vec::new();
    collect(&out, &out, &mut embedded);
    embedded.sort();
    let mut hash = FNV_OFFSET;
    let mut table = String::new();
    for rel in &embedded {
        let path = out.join(rel);
        let bytes = fs::read(&path).expect("read an embedded file");
        let rel = rel
            .iter()
            .map(|c| c.to_str().expect("UTF-8 path"))
            .collect::<Vec<_>>()
            .join("/");
        hash = fnv(hash, rel.as_bytes());
        hash = fnv(hash, &(bytes.len() as u64).to_le_bytes());
        hash = fnv(hash, &bytes);
        writeln!(
            table,
            "    ({rel:?}, include_bytes!({:?})),",
            path.to_str().expect("UTF-8 path")
        )
        .unwrap();
    }
    let generated = format!(
        "/// Content hash of the embedded tree.\npub const ID: &str = \"{hash:016x}\";\n\
         /// Each embedded file as (`/`-joined path under the spec root, bytes).\n\
         pub static FILES: &[(&str, &[u8])] = &[\n{table}];\n"
    );
    fs::write(out.with_file_name("specs.rs"), generated).expect("write the table");
}
