//! Exercise the real CLI and deserialization boundary on a disposable graph.
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn one_process_handles_mixed_requests_and_recovers_from_bad_lines() {
    let dir = std::env::temp_dir().join(format!("viafold-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let graph = dir.join("city.viafold");
    fs::copy("tests/fixtures/grid.osm.pbf", dir.join("grid.osm.pbf")).unwrap();
    fs::copy(
        "vendor/vigo/test/fixtures/format-0.5.0/fixture.zip",
        dir.join("fixture.zip"),
    )
    .unwrap();
    let exe = env!("CARGO_BIN_EXE_viafold");
    let build = || {
        Command::new(exe)
            .arg("build")
            .arg(&dir)
            .arg(&graph)
            .output()
            .unwrap()
    };
    assert!(build().status.success());
    assert!(!build().status.success(), "must not overwrite a graph");
    let mut child = Command::new(exe)
        .arg("stream")
        .arg(&graph)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{{\"op\":\"route\",\"secret_field\":12345}}").unwrap();
    input.write_all(&vec![b'a'; (1 << 20) + 40]).unwrap();
    input.write_all(b"\n").unwrap();
    input
        .write_all(include_bytes!("../examples/transfer.ndjson"))
        .unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("secret_field"));
    let records: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 7);
    assert_eq!(records[0]["type"], "error");
    assert_eq!(records[1]["type"], "error");
    assert_eq!(records[2]["minutes"], serde_json::json!([15, 35]));
    assert_eq!(records[3]["minutes"], serde_json::json!([null, null]));
    assert_eq!(records[4], serde_json::json!({"type":"end","rows":2}));
    assert_eq!(
        records[5]["candidate"]["journey"]["arrivalTime"],
        "08:30:01"
    );
    assert_eq!(
        records[6]["candidate"]["journey"]["departureTime"],
        "07:58:58"
    );
    let mut blob = fs::read(&graph).unwrap();
    let last = blob.last_mut().unwrap();
    *last ^= 1;
    fs::write(&graph, blob).unwrap();
    assert!(
        !Command::new(exe)
            .arg("stream")
            .arg(&graph)
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::remove_dir_all(dir).unwrap();
}
