//! (kirin) `--types-first`: a caller's `typedef` is the program's type, and the
//! debug info that names the same structure adopts it, prototypes included.
use crate::common;

const NODE: &str = "typedef struct Node { int value; struct Node *link; };";

fn walk_list(extra: &[&str]) -> (serde_json::Value, String) {
    let fixture = common::fixture("dwarfstructs_x86_64");
    let mut args = vec!["decompile", &fixture, "walk_list", "--json", "--assert", NODE];
    args.extend(extra);
    let (stdout, stderr, code) = common::run_kuna(&args);
    assert_eq!(code, 0, "{stderr}");
    let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let text = doc["functions"][0]["code"].as_str().unwrap().to_string();
    (doc["assertions"][0].clone(), text)
}

#[test]
fn a_typedef_before_the_passes_replaces_the_debug_info_layout() {
    let (outcome, code) = walk_list(&["--types-first"]);
    assert_eq!(outcome["status"], "applied", "{outcome}");
    // The DWARF prototype `walk_list(struct Node *)` now reads the caller's
    // member names.
    assert!(code.contains("n->value") && code.contains("n->link"), "{code}");
    assert!(!code.contains("n->val;") && !code.contains("n->next"), "{code}");
}

#[test]
fn without_it_the_debug_info_layout_keeps_the_name() {
    let (outcome, code) = walk_list(&[]);
    assert_eq!(outcome["status"], "rejected", "{outcome}");
    assert!(code.contains("n->next"), "{code}");
}
