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
    fs::copy("tests/fixtures/fixture.zip", dir.join("fixture.zip")).unwrap();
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
    writeln!(
        input,
        "{}",
        serde_json::json!({
            "op":"journey_durations","date":20260715,"at_s":[30600,30601],"arrive_by":true,
            "origins":[[-77.05,38.9]],"destinations":[[-77.03,38.91],[0,0]],
            "limits":{"walk_minutes":5,"trip_minutes":60,"rides":2}
        })
    )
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
    assert_eq!(records.len(), 10);
    for (sample, value) in [None, Some(1863)].into_iter().enumerate() {
        assert_eq!(
            records[7 + sample],
            serde_json::json!({
                "type":"duration_row", "origin":0, "sample":sample, "at_s":30600+sample,
                "arrive_by":true,"duration_s":[value,null],"estimated":[], "estimates_required":[]
            })
        );
    }
    assert_eq!(records[9], serde_json::json!({"type":"end","rows":2}));
    let diagnostic = include_str!("../docs/protocol.md")
        .split_once("### Errors\n")
        .unwrap()
        .1
        .split_once("```jsonl\n")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    assert_eq!(
        records[0],
        serde_json::from_str::<Value>(diagnostic).unwrap()
    );
    assert_eq!(records[0]["type"], "error");
    assert_eq!(records[1]["type"], "error");
    for failure in &records[..2] {
        assert_eq!(failure["code"], "invalid_query");
        assert!(failure["recovery"].as_str().unwrap().contains("request"));
    }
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

#[test]
fn simultaneous_publication_has_one_winner_and_keeps_the_complete_file() {
    use viafold::Engine;
    use viafold::kernel::{BuildOptions, build_from_bytes};
    let dir = std::env::temp_dir().join(format!("viafold-race-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let graph = dir.join("city.viafold");
    let net = Engine::new(
        build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap();
    let gate = std::sync::Barrier::new(4);
    let writes = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..4)
            .map(|_| {
                s.spawn(|| {
                    gate.wait();
                    net.save_new(&graph).is_ok()
                })
            })
            .collect();
        jobs.into_iter()
            .filter_map(|j| j.join().unwrap().then_some(()))
            .count()
    });
    assert_eq!(writes, 1);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(fs::read(&graph).unwrap(), net.network().to_bytes());
    assert_eq!(Engine::load(&graph).unwrap().info().stops, 0);
    net.save(&graph).unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn demo_returns_the_two_rows_and_both_journeys_in_an_empty_directory() {
    let dir = std::env::temp_dir().join(format!("viafold-demo-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = env!("CARGO_BIN_EXE_viafold");
    let result = Command::new(exe)
        .arg("demo")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(fs::read_dir(&dir).unwrap().next().is_none());
    fs::remove_dir(&dir).unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert!(
        !Command::new(exe)
            .args(["demo", "extra"])
            .output()
            .unwrap()
            .status
            .success()
    );

    let rows: Vec<Value> = result
        .stdout
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["minutes"], serde_json::json!([15, 35]));
    assert_eq!(rows[1]["minutes"], serde_json::json!([null, null]));
    assert_eq!(rows[2], serde_json::json!({"type": "end", "rows": 2}));
    for row in &rows[3..] {
        assert_eq!(row["candidate"]["arrival_s"], 30601);
    }
    assert_eq!(rows[4]["candidate"]["departure_s"], 28738);
}

#[test]
fn command_help_needs_neither_files_nor_a_listening_socket() {
    let exe = env!("CARGO_BIN_EXE_viafold");
    for name in [
        "demo", "validate", "build", "stream", "export", "serve", "unknown",
    ] {
        let supported = name != "unknown" && (name != "serve" || cfg!(feature = "http"));
        for flag in ["--help", "-h"] {
            let result = Command::new(exe).args([name, flag]).output().unwrap();
            assert_eq!(result.status.success(), supported, "{name} {flag}");
            if supported {
                let text = std::str::from_utf8(&result.stdout).unwrap();
                assert!(text.contains(&format!("viafold {name}")));
                assert!(text.contains("viafold demo"));
                assert!(text.contains(concat!("/blob/v", env!("CARGO_PKG_VERSION"), "/docs/")));
                assert!(result.stderr.is_empty());
            }
        }
    }
}
