//! (kirin) `raw-pcode --past-undecodable`: the walk goes on past units that
//! do not lift, records them, and lifts what follows exactly as a walk
//! starting there does. Without the flag the output is upstream's.

use serde_json::Value as Json;

use crate::common::{self, run_kuna};

#[test]
fn raw_pcode_walks_past_undecodable_units() {
    let path = common::scratch_file("kirin-pastbad", "bin");
    // nop; ret; 0x06 (push es, invalid in 64-bit mode); nop; ret.
    std::fs::write(&path, [0x90, 0xc3, 0x06, 0x90, 0xc3]).unwrap();
    let binary = path.to_str().unwrap();
    let flags = ["--raw-image", "--target", "x86:LE:64:default", "--base", "0x1000", "--json"];
    let query = |range: &str, extra: &[&str]| {
        let (stdout, stderr, code) =
            run_kuna(&[&["raw-pcode", binary, range][..], &flags, extra].concat());
        (serde_json::from_str::<Json>(&stdout).expect(&stdout), stderr, code)
    };
    let addresses = |doc: &Json| -> Vec<u64> {
        doc["instructions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["address"].as_u64().unwrap())
            .collect()
    };

    // Upstream's walk stops at the first unit that does not lift.
    let (plain, _, code) = query("0x1000-0x1005", &[]);
    assert_eq!(code, 1);
    assert_eq!(plain["stop_reason"], "decode_error");
    assert_eq!(plain.get("skipped"), None);
    assert_eq!(addresses(&plain), [0x1000, 0x1001]);

    let (past, stderr, code) = query("0x1000-0x1005", &["--past-undecodable"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(past["stop_reason"], "range_end");
    assert_eq!(past["error"], Json::Null);
    assert_eq!(past["skipped"][0]["address"], 0x1002);
    assert_eq!(past["skipped"].as_array().unwrap().len(), 1);
    assert_eq!(addresses(&past), [0x1000, 0x1001, 0x1003, 0x1004]);
    // What precedes the skip is the plain walk; what follows, a walk from there.
    assert_eq!(past["instructions"][0], plain["instructions"][0]);
    assert_eq!(past["instructions"][1], plain["instructions"][1]);
    let (after, _, code) = query("0x1003-0x1005", &[]);
    assert_eq!(code, 0);
    assert_eq!(past["instructions"][2], after["instructions"][0]);
    assert_eq!(past["instructions"][3], after["instructions"][1]);

    // A lift past the window still ends the walk.
    let (cut, _, code) = query("0x1000-0x1003", &["--past-undecodable"]);
    assert_eq!(code, 0);
    assert_eq!(addresses(&cut), [0x1000, 0x1001]);
    assert_eq!(cut["skipped"][0]["address"], 0x1002);
}
