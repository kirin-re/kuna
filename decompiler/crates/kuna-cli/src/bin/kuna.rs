//! (kirin) The `kuna` executable. The CLI itself is the `kuna_cli` library, whose
//! root is `src/main.rs`.

fn main() -> std::process::ExitCode {
    kuna_cli::main()
}
