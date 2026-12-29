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
    let mut expected = std::collections::BTreeMap::<usize, Vec<Value>>::new();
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
                let request = requests
                    .len()
                    .checked_sub(1)
                    .expect("response without request");
                expected.entry(request).or_default().push(record);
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
    assert!(
        expected.len() >= 2,
        "show matrix results with and without the route filter"
    );
    let mut visited = std::collections::BTreeSet::new();
    for (i, q) in requests.iter().enumerate() {
        let op = q["op"].as_str().unwrap();
        visited.insert(op);
        let mut results = Vec::new();
        loop {
            let r = records.next().expect("missing response");
            let ty = r["type"].as_str().unwrap();
            assert_ne!(ty, "error", "example {i}: {}", r["message"]);
            let partial = matches!(
                ty,
                "row"
                    | "journey_row"
                    | "duration_row"
                    | "score"
                    | "connection"
                    | "supply_row"
                    | "fleet_row"
                    | "assignment_row"
            );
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
        if let Some(rows) = expected.get(&i) {
            assert_eq!(&results, rows, "example {i}");
        }
        let first = &results[0];
        match op {
            "info" => assert_eq!(first["profile"], "standard"),
            "station_path" => assert!(first["path"].is_null()),
            "alerts" => assert_eq!(first["alerts"], json!([])),
            "timetable" => assert!(first["schedule"].is_object()),
            "via" => assert_eq!(first["trip"]["visits"][0]["start_s"], 29420),
            "assign_frequency" => {
                assert_eq!(results.len(), 10);
                assert_eq!(first["kind"], "pair");
                assert_eq!(first["journey"]["waiting_s"], 1800.);
                assert_eq!(first["journey"]["total_s"], 3302.);
                assert_eq!(first["journey"]["estimated"], true);
                assert!(first["journey"].get("arrival_s").is_none());
                assert_eq!(results[8]["estimated"], 12.);
                assert_eq!(results[8]["boardings"], 24.);
                assert!(results.iter().all(|r| r["kind"] != "trip"));
            }
            "assign" => {
                assert_eq!(results.len(), 12);
                assert_eq!(first["kind"], "pair");
                assert_eq!(first["journey"]["arrival_s"], 30601);
                assert_eq!(results[10]["kind"], "summary");
                assert_eq!(results[10]["boardings"], 25.);
                assert_eq!(results[10]["transfers"], 12.5);
                let trips: Vec<_> = results.iter().filter(|r| r["kind"] == "trip").collect();
                assert_eq!(trips.len(), 2);
                if q.get("capacity").is_some() {
                    let crowding = &results[10]["crowding"];
                    assert_eq!(crowding["over_capacity"], 1);
                    assert_eq!(crowding["peak_load_factor"], 1.25);
                    assert_eq!(trips[0]["occupancy"]["excess"], 2.5);
                    assert_eq!(trips[1]["occupancy"]["load_factor"], 0.625);
                } else {
                    assert!(results[10].get("crowding").is_none());
                    assert!(trips.iter().all(|r| r.get("occupancy").is_none()));
                }
            }
            "supply" => {
                assert_eq!(results.len(), 2);
                assert_eq!(first["kind"], "band");
                assert_eq!(first["route"], "R1");
                assert_eq!(first["running_s"], json!([600., 600., 600.]));
                assert_eq!(first["trips"], 1);
                assert!(first["mean_headway_s"].is_null());
            }
            "fleet" => {
                assert_eq!(results.len(), 6);
                assert_eq!(first["kind"], "run");
                assert_eq!(first["from"], "A");
                let last = &results[4];
                assert_eq!(last["kind"], "summary");
                assert!(last["route"].is_null());
                assert_eq!(last["vehicles"], 2);
                assert_eq!(last["peak"], 1);
                assert_eq!(last["in_service"], json!([1, 1, 0, 1, 1, 1, 0]));
            }
            "facilities" => {
                assert_eq!(first["costs"]["resolution_s"], 1);
                assert_eq!(first["nearest_s"], json!([2101]));
                assert_eq!(first["covered"], 100.);
                assert_eq!(first["exact_nodes"], 1);
            }
            "catchment" => {
                assert_eq!(first["index"], json!([0.3]));
                assert_eq!(first["unreached_supply"], 60.);
            }
            "accessibility" => assert_eq!(first["values"], json!([0.0, 3.0, 3.0, 8.0])),
            "reach" => assert_eq!(first["collection"]["features"].as_array().unwrap().len(), 3),
            "journey_matrix" => {
                assert_eq!(results.len(), 3);
                assert_eq!(first["cells"][0], json!({"status":"unreachable"}));
                assert_eq!(
                    results[1]["cells"][0],
                    json!({
                        "status":"found", "departure_s":28738,"arrival_s":30601,
                        "duration_s":1863, "walking_s":2,"boardings":2,"estimated":false
                    })
                );
            }
            "journey_durations" => {
                assert!(expected.contains_key(&i));
                assert_eq!(results[1]["duration_s"], json!([1863, null]));
            }
            "route" => assert_eq!(first["candidate"]["departure_s"], 28738),
            "journey_window" => {
                assert_eq!(first["distinct"], 1);
                assert_eq!(first["choices"][0]["at_s"], 28_738);
                assert_eq!(first["samples"][2]["status"], "unreachable");
            }
            "plan" => assert!(!first["candidates"].as_array().unwrap().is_empty()),
            "clock" => {
                let times = first["times"].as_array().unwrap();
                assert_eq!(times.len(), 4);
                assert_eq!(times[0]["at_s"], 28500);
                assert_eq!(times[1]["local"], "2026-07-15T08:30:01-04:00");
                assert_eq!(times[1], times[2]);
                assert_eq!(times[1], times[3]);
            }
            "stops" => {
                let ids: Vec<_> = first["stops"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s["id"].as_str().unwrap())
                    .collect();
                if q.get("near").is_some() {
                    assert_eq!(ids, ["X"]);
                    assert_eq!(first["stops"][0]["distance_m"], 0.0);
                } else {
                    assert_eq!(ids, ["B", "X"]);
                }
                assert!(first["next"].is_null());
            }
            "routes" => {
                let last = q.get("after").is_some();
                assert_eq!(first["routes"].as_array().unwrap().len(), 1);
                assert_eq!(first["routes"][0]["id"], if last { "R2" } else { "R1" });
                if last {
                    assert!(first["next"].is_null());
                } else {
                    assert_eq!(first["next"], json!({"feed":"fixture","id":"R1"}));
                }
            }
            "stop_board" => {
                let (trip, at) = if first["event"] == "arrival" {
                    ("T1", 29400)
                } else {
                    ("T2", 29700)
                };
                assert_eq!(first["matched"], 1);
                assert_eq!(first["entries"][0]["time_s"], at);
                assert_eq!(first["entries"][0]["trip"], trip);
                assert!(!first["entries"][0]["estimated"].as_bool().unwrap());
            }
            "stop_access" => {
                let stop = if first["direction"] == "from_stops" {
                    "B"
                } else {
                    "A"
                };
                assert_eq!(first["status"], "connected");
                assert_eq!(first["matched"], 1);
                assert_eq!(first["truncated"], false);
                assert_eq!(first["stops"][0]["id"], stop);
                assert_eq!(first["stops"][0]["seconds"], 1);
                assert_eq!(first["snap"]["connector_ms"], 0);
            }
            "snap" => {
                assert!(first["projections"][0].is_object() && first["projections"][1].is_null())
            }
            _ => {}
        }
    }
    assert!(records.next().is_none());
    for operation in [
        "info",
        "alerts",
        "station_path",
        "timetable",
        "snap",
        "stops",
        "routes",
        "stop_access",
        "clock",
        "stop_board",
        "route",
        "plan",
        "journey_window",
        "via",
        "matrix",
        "journey_matrix",
        "journey_durations",
        "accessibility",
        "supply",
        "fleet",
        "assign",
        "assign_frequency",
        "facilities",
        "catchment",
        "reach",
    ] {
        assert!(visited.contains(operation), "{operation} needs an example");
    }
}

#[test]
fn station_example_uses_the_installed_command_syntax() {
    let source = include_str!("../docs/stations.md");
    let requests = source
        .split_once("<<'END'\n")
        .unwrap()
        .1
        .split_once("\nEND\n")
        .unwrap()
        .0;
    let folder = std::env::temp_dir().join(format!("station-example-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let graph = folder.join("example.viafold");
    for name in ["grid.osm.pbf", "pathways.zip"] {
        fs::copy(format!("tests/fixtures/{name}"), folder.join(name)).unwrap();
    }
    let built = Command::new(env!("CARGO_BIN_EXE_viafold"))
        .arg("build")
        .arg(&folder)
        .arg(&graph)
        .args(["--profile", "step_free"])
        .output()
        .unwrap();
    assert!(built.status.success() && built.stderr.is_empty());
    let mut child = Command::new(env!("CARGO_BIN_EXE_viafold"))
        .arg("stream")
        .arg(&graph)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{requests}").unwrap();
    let output = child.wait_with_output().unwrap();
    fs::remove_dir_all(&folder).unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    let records = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter::<Value>()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(records.len(), 6);
    assert_eq!(records[0]["profile"], "step_free");
    assert_eq!(records[1]["path"]["seconds"], 50);
    assert!(records[2]["path"].is_null());
    assert_eq!(records[3]["stops"][0]["id"], "A");
    assert_eq!(records[3]["stops"][0]["seconds"], 51);
    assert_eq!(records[4]["direction"], "from_stops");
    assert_eq!(records[4]["matched"], 0);
    assert_eq!(records[5]["candidate"]["arrival_s"], 31208);
}
