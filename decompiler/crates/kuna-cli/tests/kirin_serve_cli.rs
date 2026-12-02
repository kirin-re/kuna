//! (kirin) `kuna serve`: one loaded program answering decompile requests the
//! way fresh `kuna decompile` runs would, with types installed as layouts.
use crate::common;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Server {
    fn start(binary: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kuna"))
            .args(["serve", binary, "--option", "structdefs", "on", "--tokens"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn kuna serve");
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output }
    }
    fn send(&mut self, request: serde_json::Value) {
        writeln!(self.input, "{request}").unwrap();
        self.input.flush().unwrap();
    }
    fn answer(&mut self) -> serde_json::Value {
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "the server exited");
            if let Some(answer) = line.strip_prefix("kirin-serve ") {
                return serde_json::from_str(answer).unwrap();
            }
        }
    }
    fn ask(&mut self, request: serde_json::Value) -> serde_json::Value {
        self.send(request);
        self.answer()
    }
    fn code(&mut self, request: serde_json::Value) -> String {
        let answer = self.ask(request);
        assert_eq!(answer["ok"], true, "{answer}");
        answer["document"]["functions"][0]["code"].as_str().unwrap().to_string()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn address(binary: &str, name: &str) -> u64 {
    let (stdout, stderr, code) = common::run_kuna(&["functions", binary, "--json"]);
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

fn cli_code(binary: &str, function: u64, extra: &[&str]) -> String {
    let target = format!("0x{function:x}");
    let mut args = vec![
        "decompile", binary, &target, "--addr", "--json", "--option", "structdefs", "on",
        "--tokens",
    ];
    args.extend(extra);
    let (stdout, stderr, code) = common::run_kuna(&args);
    assert_eq!(code, 0, "{stderr}");
    let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    doc["functions"][0]["code"].as_str().unwrap().to_string()
}

#[test]
fn answers_read_like_fresh_runs_and_leave_nothing_behind() {
    let fixture = common::fixture("dwarfstructs_x86_64");
    let walk = address(&fixture, "walk_list");
    let mut server = Server::start(&fixture);
    let loaded = server.ask(serde_json::json!({ "op": "load", "id": 1 }));
    assert_eq!(loaded["ok"], true, "{loaded}");
    let plain = server.code(serde_json::json!({ "op": "decompile", "id": 2, "address": walk }));
    assert_eq!(plain, cli_code(&fixture, walk, &[]));
    // Program and function facts apply to their own request only.
    let renamed = server.code(serde_json::json!({
        "op": "decompile", "id": 3, "address": walk,
        "program": [format!("prototype 0x{walk:x} int walk_list(struct Node *head)")],
        "assertions": ["name head first"],
    }));
    assert!(renamed.contains("walk_list(Node *first)"), "{renamed}");
    let again = server.code(serde_json::json!({ "op": "decompile", "id": 4, "address": walk }));
    assert_eq!(again, plain);
}

#[test]
fn records_are_installed_as_exact_layouts_before_the_debug_info() {
    let fixture = common::fixture("dwarfstructs_x86_64");
    let walk = address(&fixture, "walk_list");
    let mut server = Server::start(&fixture);
    // The debug info's `struct Node { int val; struct Node *next; }`, its
    // fields renamed. The debug info adopts a record of its own size.
    let loaded = server.ask(serde_json::json!({
        "op": "load", "id": 1,
        "types": {
            "declarations": ["typedef no_such_t refused_t;"],
            "records": [{
                "name": "Node", "size": 16, "align": 8,
                "fields": [
                    { "name": "value", "ty": "int _", "offset": 0 },
                    { "name": "link", "ty": "struct Node *_", "offset": 8 },
                ],
            }],
        },
    }));
    assert_eq!(loaded["ok"], true, "{loaded}");
    let refused = loaded["types"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{loaded}");
    assert_eq!(refused[0]["name"], "typedef no_such_t refused_t;");
    let code = server.code(serde_json::json!({ "op": "decompile", "id": 2, "address": walk }));
    assert!(code.contains("->value") && code.contains("->link"), "{code}");
    assert!(!code.contains("->next"), "{code}");
}

#[test]
fn requests_run_at_once_and_one_can_be_cancelled() {
    let fixture = common::fixture("dwarfstructs_x86_64");
    let walk = address(&fixture, "walk_list");
    let mut server = Server::start(&fixture);
    assert_eq!(server.ask(serde_json::json!({ "op": "load", "id": 1 }))["ok"], true);
    for id in 10..14 {
        server.send(serde_json::json!({ "op": "decompile", "id": id, "address": walk }));
    }
    server.send(serde_json::json!({ "op": "cancel", "id": 13 }));
    let mut seen: Vec<u64> = (0..4).map(|_| server.answer()["id"].as_u64().unwrap()).collect();
    seen.sort();
    assert_eq!(seen, [10, 11, 12, 13]);
    // A cancelled request leaves the server serving.
    let after = server.ask(serde_json::json!({ "op": "decompile", "id": 20, "address": walk }));
    assert_eq!(after["ok"], true, "{after}");
    let unreadable = server.ask(serde_json::json!({ "op": "decompile", "id": 21, "address": 1, "language": "no-language" }));
    assert_eq!(unreadable["ok"], false, "{unreadable}");
}

fn repo_fixture(path: &str) -> String {
    common::repo_root().join("tests/fixtures").join(path).to_str().unwrap().to_owned()
}

fn identified(answer: &serde_json::Value) -> Vec<(u64, String, String)> {
    assert_eq!(answer["ok"], true, "{answer}");
    let mut names: Vec<_> = answer["names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            (n["address"].as_u64().unwrap(), n["name"].as_str().unwrap().to_owned(), n["by"].as_str().unwrap().to_owned())
        })
        .collect();
    names.sort();
    names
}

#[test]
fn identify_matches_signatures_at_the_callers_starts() {
    // FLIRT modules told apart by the names their call sites reach, which
    // later rounds supply.
    let callees = repo_fixture("fid/callees/prog");
    let mut server = Server::start(&callees);
    assert_eq!(server.ask(serde_json::json!({ "op": "load", "id": 1 }))["ok"], true);
    let starts: Vec<_> = [0x401000u64, 0x401020, 0x401040, 0x401060]
        .iter()
        .map(|a| serde_json::json!({ "address": a }))
        .collect();
    let sig = repo_fixture("flirt/callees.sig");
    let answer = server.ask(serde_json::json!({
        "op": "identify", "id": 2, "functions": starts, "flirt": [sig, "/nonexistent.sig"],
    }));
    assert_eq!(
        identified(&answer),
        [
            (0x401000, "scale_a".into(), "flirt".into()),
            (0x401020, "scale_b".into(), "flirt".into()),
            (0x401040, "wrap_a".into(), "flirt".into()),
            (0x401060, "wrap_b".into(), "flirt".into()),
        ]
    );
    let statuses: Vec<_> = answer["signatures"].as_array().unwrap().iter().map(|s| s["status"].clone()).collect();
    assert_eq!(statuses, ["loaded", "unreadable"]);
    assert!(answer["names"].as_array().unwrap().iter().all(|n| n["file"] == serde_json::json!(sig)), "{answer}");
    // A name the caller already gives a function is not handed out again.
    let mut known = starts.clone();
    known[0] = serde_json::json!({ "address": 0x401000u64, "name": "scale_a" });
    let answer = server.ask(serde_json::json!({ "op": "identify", "id": 3, "functions": known, "flirt": [sig] }));
    assert!(identified(&answer).iter().all(|(a, n, _)| *a != 0x401000 && n != "scale_a"), "{answer}");

    // A function-ID database names a stripped function at a start the caller
    // lists, and only there.
    let prog = repo_fixture("fid/prog");
    let db = repo_fixture("fid/lib.fid");
    let mut server = Server::start(&prog);
    assert_eq!(server.ask(serde_json::json!({ "op": "load", "id": 1 }))["ok"], true);
    let answer = server.ask(serde_json::json!({
        "op": "identify", "id": 2, "functions": [{ "address": 0x4017c0u64 }, { "address": 0x401000u64 }], "fid": [db],
    }));
    assert!(identified(&answer).contains(&(0x4017c0, "kuna_crc32".into(), "fid".into())), "{answer}");
    // Each name says which file matched it.
    let crc = answer["names"].as_array().unwrap().iter().find(|n| n["name"] == "kuna_crc32").unwrap();
    assert_eq!(crc["file"], serde_json::json!(db), "{answer}");
    assert_eq!(answer["fid_databases"][0]["status"], "loaded");
    let answer = server.ask(serde_json::json!({
        "op": "identify", "id": 3, "functions": [{ "address": 0x401000u64 }], "fid": [db],
    }));
    assert!(identified(&answer).iter().all(|(a, ..)| *a != 0x4017c0), "{answer}");
}

/// (kirin) `signature-records` and `write-signatures` turn named functions
/// into a `.sig` and a `.fid` that name the same functions back.
#[test]
fn exported_signatures_name_their_functions_back() {
    let prog = repo_fixture("fid/prog");
    let dir = tempfile::tempdir().unwrap();
    let (sig, fid) = (dir.path().join("mine.sig"), dir.path().join("mine.fid"));
    let mut server = Server::start(&prog);
    assert_eq!(server.ask(serde_json::json!({ "op": "load", "id": 1 }))["ok"], true);
    let records = server.ask(serde_json::json!({
        "op": "signature-records", "id": 2, "functions": [{ "address": 0x4017c0u64, "name": "my_crc" }],
    }));
    assert_eq!(records["ok"], true, "{records}");
    let record = &records["records"][0];
    assert!(record["fid"].is_object() && record["pattern"].is_string(), "{records}");
    let written = server.ask(serde_json::json!({
        "op": "write-signatures", "id": 3, "records": records["records"], "flirt": sig, "fid": fid, "library": "mine",
    }));
    assert_eq!(written["ok"], true, "{written}");
    assert_eq!((written["fid_records"].as_u64(), written["flirt_modules"].as_u64()), (Some(1), Some(1)), "{written}");
    let starts = serde_json::json!([{ "address": 0x4017c0u64 }, { "address": 0x401000u64 }]);
    let answer = server.ask(serde_json::json!({ "op": "identify", "id": 4, "functions": starts, "flirt": [sig] }));
    assert_eq!(identified(&answer), [(0x4017c0, "my_crc".into(), "flirt".into())]);
    assert_eq!(answer["names"][0]["library"], "mine", "{answer}");
    let answer = server.ask(serde_json::json!({ "op": "identify", "id": 5, "functions": starts, "fid": [fid] }));
    assert_eq!(identified(&answer), [(0x4017c0, "my_crc".into(), "fid".into())]);
}

/// The locals a function's code declares: the lines between its braces
/// that end in a storage comment.
fn declarations(code: &str) -> Vec<&str> {
    code.lines().take_while(|line| !line.trim().is_empty()).filter(|line| line.contains("; //")).collect()
}

#[test]
fn a_split_separates_one_value_of_a_merged_variable() {
    let prog = repo_fixture("fid/prog");
    let function = address(&prog, "sub_401870");
    let mut server = Server::start(&prog);
    server.ask(serde_json::json!({"op": "load", "id": 1}));
    let request = |splits: serde_json::Value| {
        serde_json::json!({"op": "decompile", "id": 2, "address": function, "splits": splits})
    };
    let plain = server.ask(request(serde_json::json!([])));
    let code = plain["document"]["functions"][0]["code"].as_str().unwrap().to_string();
    assert!(plain.get("splits").is_none(), "{plain}");
    // `v2` (eax | edx) holds values of two merge groups; every token of one
    // group names the same split.
    let tokens = plain["document"]["functions"][0]["tokens"].as_array().unwrap();
    let mut splits: Vec<&serde_json::Value> =
        tokens.iter().filter(|t| t["text"] == "v2").filter_map(|t| t.get("split")).collect();
    splits.dedup();
    assert!(splits.len() >= 2, "{splits:?}");
    let split = splits[0].clone();
    let answer = server.ask(request(serde_json::json!([split])));
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["splits"], serde_json::json!([true]), "{answer}");
    let after = answer["document"]["functions"][0]["code"].as_str().unwrap();
    assert_eq!(declarations(after).len(), declarations(&code).len() + 1, "{after}");
    // A `name` directive of the same request reads the split output.
    let renamed = server.ask(serde_json::json!({
        "op": "decompile", "id": 3, "address": function, "splits": [split],
        "assertions": [format!("name v{} piece", declarations(&code).len() + 1)],
    }));
    assert_eq!(renamed["splits"], serde_json::json!([true]), "{renamed}");
    assert!(renamed["document"]["functions"][0]["code"].as_str().unwrap().contains(" piece; //"), "{renamed}");
    // A split whose value is not there changes nothing and says so.
    let missing = serde_json::json!({"address": split["address"], "hash": "0x1", "size": 4});
    let answer = server.ask(request(serde_json::json!([missing])));
    assert_eq!(answer["splits"], serde_json::json!([false]), "{answer}");
    assert_eq!(answer["document"]["functions"][0]["code"].as_str().unwrap(), code);
}

#[test]
fn a_facet_forces_the_union_field_an_edge_reads() {
    let prog = repo_fixture("kirin-union-facet/facet.so");
    let function = address(&prog, "put");
    let mut server = Server::start(&prog);
    server.ask(serde_json::json!({"op": "load", "id": 1}));
    let request = |facets: serde_json::Value| {
        serde_json::json!({"op": "decompile", "id": 2, "address": function, "facets": facets})
    };
    let plain = server.ask(request(serde_json::json!([])));
    let code = plain["document"]["functions"][0]["code"].as_str().unwrap().to_string();
    assert!(code.contains("(b->v).i = x;") && plain.get("facets").is_none(), "{plain}");
    // The union's field token names the edge and every field of the union.
    let tokens = plain["document"]["functions"][0]["tokens"].as_array().unwrap();
    let facet = tokens.iter().find(|t| t["text"] == "i").and_then(|t| t.get("facet")).unwrap().clone();
    assert_eq!(facet["union"], "val", "{facet}");
    assert_eq!(facet["fields"], serde_json::json!(["i", "f", "u"]), "{facet}");
    assert!(tokens.iter().filter(|t| t["text"] == "v" || t["text"] == "tag").all(|t| t.get("facet").is_none()));
    let mut forced = facet.clone();
    forced.as_object_mut().unwrap().remove("fields");
    forced["field"] = 2.into();
    let answer = server.ask(request(serde_json::json!([forced])));
    assert_eq!(answer["facets"], serde_json::json!([true]), "{answer}");
    let after = answer["document"]["functions"][0]["code"].as_str().unwrap();
    assert!(after.contains("(b->v).u = x;"), "{after}");
    // The forced field's token names the same edge.
    let tokens = answer["document"]["functions"][0]["tokens"].as_array().unwrap();
    let again = tokens.iter().find(|t| t["text"] == "u").and_then(|t| t.get("facet")).unwrap();
    assert_eq!(again["hash"], facet["hash"], "{answer}");
    // A facet whose edge is not there changes nothing and says so.
    forced["hash"] = "0x1".into();
    let answer = server.ask(request(serde_json::json!([forced])));
    assert_eq!(answer["facets"], serde_json::json!([false]), "{answer}");
    assert_eq!(answer["document"]["functions"][0]["code"].as_str().unwrap(), code);
}

#[test]
fn an_array_index_takes_a_format() {
    // `((int *)p)[0xd]` is `p + 0x34` until `kuna_castarith` makes the index,
    // after dynamic Symbols are bound: the format must still find it.
    let prog = repo_fixture("kirin-equate/equate.so");
    let mut server = Server::start(&prog);
    server.ask(serde_json::json!({"op": "load", "id": 1}));
    let address = address(&prog, "pick");
    let mut decompile = |assertions: Vec<String>| {
        server.ask(serde_json::json!({"op": "decompile", "id": 2, "address": address, "assertions": assertions}))
    };
    let plain = decompile(Vec::new());
    let function = &plain["document"]["functions"][0];
    assert!(function["code"].as_str().unwrap().contains("((int *)p)[0xd]"), "{plain}");
    let index = function["tokens"].as_array().unwrap().iter().find(|t| t["text"] == "0xd").and_then(|t| t.get("constant")).cloned().unwrap();
    let at = format!("0x{:x}", index["address"].as_u64().unwrap());
    for (word, printed) in [("dec", "[13]"), ("bin", "[0b00001101]"), ("equate:LAST", "[LAST]")] {
        let answer = decompile(vec![format!("format {at} {word} 0xd")]);
        let document = &answer["document"];
        assert_eq!(document["assertions"][0]["status"], "applied", "{answer}");
        let code = document["functions"][0]["code"].as_str().unwrap();
        assert!(code.contains(&format!("((int *)p){printed}")), "{word}: {code}");
    }
}

#[test]
fn constants_name_their_reader_and_take_formats_and_equate_names() {
    let prog = repo_fixture("kirin-equate/equate.so");
    let mut server = Server::start(&prog);
    server.ask(serde_json::json!({"op": "load", "id": 1}));
    let decompile = |server: &mut Server, name: &str, assertions: Vec<String>| {
        let address = address(&prog, name);
        server.ask(serde_json::json!({"op": "decompile", "id": 2, "address": address, "assertions": assertions}))
    };
    let plain = decompile(&mut server, "open_it", Vec::new());
    let function = &plain["document"]["functions"][0];
    assert!(function["code"].as_str().unwrap().contains("sys(fd,100)"), "{plain}");
    // Every constant names the instruction that reads it, its value and size.
    let constant = |function: &serde_json::Value, text: &str| -> serde_json::Value {
        let tokens = function["tokens"].as_array().unwrap();
        tokens.iter().find(|t| t["text"] == text).and_then(|t| t.get("constant")).cloned().unwrap()
    };
    let hundred = constant(function, "100");
    let three = constant(function, "3");
    assert_eq!(hundred["value"], "0x64", "{hundred}");
    let at = |c: &serde_json::Value| format!("0x{:x}", c["address"].as_u64().unwrap());
    let answer = decompile(
        &mut server,
        "open_it",
        vec![
            format!("format {} bin {}", at(&hundred), hundred["value"].as_str().unwrap()),
            format!("format {} equate:READ|WRITE {}", at(&three), three["value"].as_str().unwrap()),
        ],
    );
    let function = &answer["document"]["functions"][0];
    let code = function["code"].as_str().unwrap();
    assert!(code.contains("sys(fd,0b01100100)") && code.contains("READ | WRITE"), "{code}");
    // The names are tokens of the constant, which still names its reader.
    assert_eq!(constant(function, "WRITE"), three, "{answer}");
    let answer = decompile(&mut server, "mask", Vec::new());
    let mask = constant(&answer["document"]["functions"][0], "0xfffffffb");
    let answer = decompile(&mut server, "mask", vec![format!("format {} equate:~EXEC {}", at(&mask), mask["value"].as_str().unwrap())]);
    let code = answer["document"]["functions"][0]["code"].as_str().unwrap();
    assert!(code.contains("x & ~EXEC"), "{answer}");
    // Names that are not identifiers are refused when parsed.
    let answer = decompile(&mut server, "mask", vec![format!("format {} equate:1st 0xfffffffb", at(&mask))]);
    assert!(answer["ok"] == false || answer["document"]["assertions"][0]["status"] != "applied", "{answer}");
    // Rust and Go spell the complement their own way.
    let in_language = |server: &mut Server, language: &str, assertion: String| {
        let request = serde_json::json!({"op": "decompile", "id": 3, "address": address(&prog, "mask"),
            "language": language, "assertions": [assertion]});
        server.ask(request)
    };
    let complement = format!("format {} equate:~EXEC {}", at(&mask), mask["value"].as_str().unwrap());
    let rust = in_language(&mut server, "rust-language", complement.clone());
    assert!(rust["document"]["functions"][0]["code"].as_str().unwrap().contains("& !EXEC"), "{rust}");
    let go = in_language(&mut server, "go-language", complement);
    assert!(go["document"]["functions"][0]["code"].as_str().unwrap().contains("& ^EXEC"), "{go}");
    // An ASCII character literal, where the language has a valid one: Rust's
    // `b'd'` is a `u8`, so not for this 8-byte constant.
    let char_of = |server: &mut Server, language: &str| {
        let request = serde_json::json!({"op": "decompile", "id": 4, "address": address(&prog, "open_it"),
            "language": language, "assertions": [format!("format {} char:ascii {}", at(&hundred), hundred["value"].as_str().unwrap())]});
        let answer = server.ask(request);
        let status = answer["document"]["assertions"][0]["status"].as_str().unwrap().to_owned();
        (answer["document"]["functions"][0]["code"].as_str().unwrap().to_owned(), status)
    };
    for language in ["c-language", "go-language"] {
        let (code, status) = char_of(&mut server, language);
        assert!(status == "applied" && code.contains("fd,'d')"), "{language}: {code}");
    }
    assert_eq!(char_of(&mut server, "rust-language").1, "rejected");
}

#[test]
fn calls_name_their_instruction_and_prototype_which_callproto_overrides() {
    let prog = repo_fixture("kirin-callsite/callsite.so");
    let mut server = Server::start(&prog);
    server.ask(serde_json::json!({"op": "load", "id": 1}));
    let decompile = |server: &mut Server, name: &str, assertions: Vec<String>| {
        let answer = server.ask(serde_json::json!({"op": "decompile", "id": 2,
            "address": address(&prog, name), "assertions": assertions}));
        answer["document"]["functions"][0].clone()
    };
    // Every token of a call expression names the call.
    let calls = |function: &serde_json::Value| -> Vec<(String, serde_json::Value)> {
        let tokens = function["tokens"].as_array().unwrap();
        tokens.iter().filter_map(|t| Some((t["text"].as_str()?.to_owned(), t.get("call")?.clone()))).collect()
    };
    let report = decompile(&mut server, "report", Vec::new());
    let found = calls(&report);
    let call = found.iter().find(|(text, _)| text == "logf_").map(|(_, call)| call.clone()).unwrap();
    assert!(found.iter().any(|(text, c)| text == "a" && *c == call), "{report}");
    // An unlocked prototype reads as the call's own arguments.
    assert_eq!(call["prototype"], "unsigned int logf_(unsigned long, int, int)", "{call}");
    let at = format!("0x{:x}", call["address"].as_u64().unwrap());
    let report = decompile(&mut server, "report", vec![format!("callproto {at} int logf_(char *fmt, ...)")]);
    let code = report["code"].as_str().unwrap();
    assert!(code.contains("logf_(\"x\",a,b)"), "{code}");
    let found = calls(&report);
    assert_eq!(found[0].1["prototype"], "int logf_(char *fmt, ...)", "{report}");
    // An indirect call has no callee name.
    let dispatch = decompile(&mut server, "dispatch", Vec::new());
    let found = calls(&dispatch);
    assert_eq!(found[0].1["prototype"], "long call(void *)", "{dispatch}");
}
