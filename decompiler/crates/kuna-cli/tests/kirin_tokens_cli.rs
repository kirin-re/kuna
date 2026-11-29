//! (kirin) `decompile --json --tokens`: each record carries its verified token
//! map, and a field token names the structure it belongs to and its offset.
use crate::common;

use object::write::{Object, Symbol, SymbolSection};
use object::{Architecture, BinaryFormat, Endianness, SectionKind, SymbolFlags, SymbolKind, SymbolScope};

/// `int read_value(const struct Packet *p) { return p->value; }` (x86-64).
fn object_file() -> std::path::PathBuf {
    let mut obj = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
    let section = obj.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
    let code: &[u8] = &[0x8b, 0x47, 0x08, 0xc3];
    let value = obj.append_section_data(section, code, 16);
    obj.add_symbol(Symbol {
        name: b"read_value".to_vec(),
        value,
        size: code.len() as u64,
        kind: SymbolKind::Text,
        scope: SymbolScope::Linkage,
        weak: false,
        section: SymbolSection::Section(section),
        flags: SymbolFlags::None,
    });
    let path = common::scratch_file("kirin-tokens", "o");
    std::fs::write(&path, obj.write().unwrap()).unwrap();
    path
}

const PACKET: [&str; 2] = [
    "typedef struct Packet { int mode; float gain; int value; };",
    "prototype read_value int read_value(const struct Packet *packet)",
];

fn decompile(input: &std::path::Path, extra: &[&str]) -> (serde_json::Value, String, i32) {
    let mut args = vec!["decompile", input.to_str().unwrap(), "read_value", "--json"];
    args.extend(extra);
    for a in PACKET {
        args.extend(["--assert", a]);
    }
    let (stdout, stderr, code) = common::run_kuna(&args);
    (serde_json::from_str(&stdout).unwrap_or(serde_json::Value::Null), stderr, code)
}

#[test]
fn tokens_rebuild_the_code_and_name_field_owners() {
    let input = object_file();
    let (doc, stderr, code) = decompile(&input, &["--tokens"]);
    assert_eq!(code, 0, "{stderr}");
    let f = &doc["functions"][0];
    assert_eq!(f["tokens_error"], serde_json::Value::Null, "{f}");
    let text = f["code"].as_str().unwrap();
    let tokens = f["tokens"].as_array().unwrap();
    // Every token reads its own text at its place (ASCII here, so UTF-16
    // columns are byte columns).
    let lines: Vec<&str> = text.split('\n').collect();
    for t in tokens {
        let line = lines[t["line"].as_u64().unwrap() as usize - 1];
        let col = t["col"].as_u64().unwrap() as usize;
        let len = t["len"].as_u64().unwrap() as usize;
        assert_eq!(&line[col..col + len], t["text"].as_str().unwrap(), "{t}");
    }
    let field = tokens.iter().find(|t| t["kind"] == "field").unwrap_or_else(|| panic!("no field token in {text}"));
    assert_eq!(field["text"], "value");
    assert_eq!(field["type"], "Packet");
    assert_eq!(field["field"], 8);
    assert!(field["address"].is_u64(), "{field}");
    std::fs::remove_file(input).unwrap();
}

#[test]
fn tokens_are_opt_in_and_need_json() {
    let input = object_file();
    let (doc, stderr, code) = decompile(&input, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(doc["functions"][0].get("tokens").is_none());
    let (_, stderr, code) = common::run_kuna(&["decompile", input.to_str().unwrap(), "read_value", "--tokens"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("--tokens"), "{stderr}");
    std::fs::remove_file(input).unwrap();
}
