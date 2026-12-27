//! Treat the reference manual's copyable JSON blocks as executable examples.
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use viafold::Engine;
use viafold::kernel::{BuildOptions, build_from_bytes};

#[test]
fn protocol_examples_work_against_one_loaded_graph() {
    let graph =
        std::env::temp_dir().join(format!("viafold-examples-{}.viafold", std::process::id()));
    let net = build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("fixture.zip", include_bytes!("fixtures/fixture.zip"))],
        &BuildOptions::default(),
    )
    .unwrap();
    Engine::new(net).unwrap().save(&graph).unwrap();
    let mut requests = Vec::new();
    let mut expected = Vec::new();
    for block in include_str!("../docs/protocol.md")
        .split("```json\n")
        .skip(1)
    {
        let lines = block
            .split_once("```")
            .expect("unclosed JSON block")
            .0
            .lines();
        for line in lines {
            let record = serde_json::from_str::<Value>(line).expect("one object per line");
            if record.get("op").is_some() {
                requests.push(record);
            } else {
                expected.push(record);
            }
        }
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_viafold"))
        .arg("stream")
        .arg(&graph)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    // Drain output concurrently, even when adding long examples to the manual.
    let output = std::thread::scope(|s| {
        s.spawn(|| {
            for req in &requests {
                writeln!(input, "{req}").unwrap();
            }
            drop(input);
        });
        child.wait_with_output().unwrap()
    });
    fs::remove_file(graph).unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    let mut records = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    assert!(!expected.is_empty());
    let mut visited = std::collections::BTreeSet::new();
    for (i, q) in requests.iter().enumerate() {
        let op = q["op"].as_str().unwrap();
        visited.insert(op);
        let mut results = Vec::new();
        loop {
            let r = records.next().expect("missing response");
            let ty = r["type"].as_str().unwrap();
            assert_ne!(ty, "error", "example {i}: {}", r["message"]);
            let partial = matches!(ty, "row" | "score" | "connection");
            if !partial {
                if ty == "end" {
                    assert_eq!(r["rows"], results.len());
                    assert!(!results.is_empty());
                } else {
                    assert_eq!(ty, op);
                }
            }
            results.push(r);
            if !partial {
                break;
            }
        }
        if i == 0 {
            assert_eq!(results, expected);
        }
        let first = &results[0];
        match op {
            "timetable" => assert!(first["schedule"].is_object()),
            "via" => assert_eq!(first["trip"]["visits"][0]["start_s"], 29420),
            "accessibility" => assert_eq!(first["values"], json!([0.0, 3.0, 3.0, 8.0])),
            "reach" => assert_eq!(first["collection"]["features"].as_array().unwrap().len(), 3),
            "route" => assert_eq!(first["candidate"]["departure_s"], 28738),
            "plan" => assert!(!first["candidates"].as_array().unwrap().is_empty()),
            "snap" => {
                assert!(first["projections"][0].is_object() && first["projections"][1].is_null())
            }
            _ => {}
        }
    }
    assert!(records.next().is_none());
    for operation in [
        "info",
        "timetable",
        "snap",
        "route",
        "plan",
        "via",
        "matrix",
        "accessibility",
        "reach",
    ] {
        assert!(visited.contains(operation), "{operation} needs an example");
    }
}
