//! (kirin) `kuna serve --decode`: `raw-pcode` and `disassemble` runs on a
//! program loaded once, answered exactly as separate runs answer them.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::common::{self, run_kuna};

struct Decoder {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Decoder {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kuna"))
            .args(["serve", "--decode"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn kuna serve --decode");
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output, next: 1 }
    }

    /// The run's exit status, output and diagnostics, as the server reports them.
    fn run(&mut self, argv: &[&str]) -> (i32, String, String) {
        let id = self.next;
        self.next += 1;
        let request = serde_json::json!({ "op": "run", "id": id, "argv": argv });
        writeln!(self.input, "{request}").unwrap();
        self.input.flush().unwrap();
        let header: serde_json::Value = loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "the server exited");
            if let Some(answer) = line.strip_prefix("kirin-serve ") {
                break serde_json::from_str(answer).unwrap();
            }
        };
        assert_eq!(header["id"], id);
        assert_eq!(header["ok"], true, "{header}");
        let read = |output: &mut BufReader<ChildStdout>, n: u64| {
            let mut bytes = vec![0; n as usize];
            output.read_exact(&mut bytes).unwrap();
            String::from_utf8(bytes).unwrap()
        };
        let (out, err) = (header["stdout"].as_u64().unwrap(), header["stderr"].as_u64().unwrap());
        let stdout = read(&mut self.output, out);
        let stderr = read(&mut self.output, err);
        if out + err > 0 {
            assert_eq!(read(&mut self.output, 1), "\n");
        }
        (header["status"].as_i64().unwrap() as i32, stdout, stderr)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn function(binary: &str, name: &str) -> u64 {
    let (stdout, stderr, code) = run_kuna(&["functions", binary, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    doc["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == name)
        .and_then(|f| f["address"].as_u64())
        .unwrap()
}

#[test]
fn runs_answer_as_separate_runs_do() {
    let fixture = common::fixture("dwarfstructs_x86_64");
    let walk = function(&fixture, "walk_list");
    // Kirin's decoding flags, and upstream's defaults.
    let fast = ["--mode", "fast", "--option", "listing", "off", "--option", "fast_funcdisc", "off"];
    let window = |start: u64, length: u64| format!("0x{start:x}-0x{:x}", start + length);
    let at = window(walk, 256);
    let inside = window(walk + 5, 64);
    let unmapped = window(0x7fff_0000_0000, 16);
    let runs: Vec<Vec<&str>> = vec![
        // A window at a named function, then inside one (the full load).
        [&["raw-pcode", &fixture, &at, "--json"][..], &fast].concat(),
        [&["raw-pcode", &fixture, &inside, "--json", "--past-undecodable"][..], &fast].concat(),
        vec!["raw-pcode", &fixture, &inside, "--json"],
        vec!["raw-pcode", &fixture, &at],
        // The same run again reads the same: nothing is left behind.
        [&["raw-pcode", &fixture, &at, "--json"][..], &fast].concat(),
        [&["disassemble", &fixture, &at, "--as", "code", "--json"][..], &fast].concat(),
        // Failures are the command's own.
        [&["raw-pcode", &fixture, &unmapped, "--json"][..], &fast].concat(),
        vec!["raw-pcode", "/nonexistent/binary", &at],
    ];
    let mut decoder = Decoder::start();
    for argv in &runs {
        let (stdout, stderr, code) = run_kuna(argv);
        assert_eq!(decoder.run(argv), (code, stdout, stderr), "{argv:?}");
    }
}

#[test]
fn other_commands_are_refused() {
    let mut decoder = Decoder::start();
    writeln!(decoder.input, "{}", serde_json::json!({ "op": "run", "id": 7, "argv": ["decompile", "x"] })).unwrap();
    decoder.input.flush().unwrap();
    let mut line = String::new();
    while !line.starts_with("kirin-serve ") {
        line.clear();
        assert!(decoder.output.read_line(&mut line).unwrap() > 0);
    }
    let answer: serde_json::Value = serde_json::from_str(&line["kirin-serve ".len()..]).unwrap();
    assert_eq!((answer["id"].as_u64(), answer["ok"].as_bool()), (Some(7), Some(false)), "{answer}");
}
