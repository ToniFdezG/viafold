//! Command failures must be actionable without printing any input.
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn graph_failures_identify_the_recovery_without_paths_or_header_text() {
    let path = std::env::temp_dir().join(format!("vf-private-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir = Scratch(path);
    let graph = dir.0.join("private.viafold");
    let export = dir.0.join("out.csv");
    let mut newer = [0; 64];
    newer[..8].copy_from_slice(b"\x89VIAFOLD");
    newer[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    newer[16..23].copy_from_slice(b"private");
    let cases: [(Option<&[u8]>, i32, &str, &str); 4] = [
        (None, 10, "graph_missing", "path"),
        (
            Some(include_bytes!("fixtures/fixture.zip")),
            11,
            "graph_archive",
            "build",
        ),
        (Some(&newer), 12, "graph_version", "version"),
        (Some(b"private"), 13, "graph_unreadable", "copy"),
    ];
    for (input, status, code, hint) in cases {
        if let Some(data) = input {
            fs::write(&graph, data).unwrap();
        }
        let mut commands = vec!["stream", "export"];
        if cfg!(feature = "http") {
            commands.push("serve");
        }
        for command in commands {
            let mut child = Command::new(env!("CARGO_BIN_EXE_viafold"));
            child.arg(command).arg(&graph);
            if command == "export" {
                child.arg(&export);
            }
            let mut child = child
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            if command == "export" {
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(
                        include_str!("../examples/transfer.ndjson")
                            .lines()
                            .next()
                            .unwrap()
                            .as_bytes(),
                    )
                    .unwrap();
            }
            let out = child.wait_with_output().unwrap();
            assert!(out.stdout.is_empty());
            assert!(!export.exists());
            let err = std::str::from_utf8(&out.stderr).unwrap();
            assert!(!err.contains("private") && !err.contains(&*dir.0.to_string_lossy()));
            assert_eq!(out.status.code(), Some(status), "{command} {code}");
            assert!(
                err.starts_with(code) && err.contains(hint),
                "{command} {code}"
            );
            assert_eq!(err.lines().count(), 1);
        }
    }
}

#[test]
fn broken_output_and_invalid_exports_are_distinct_from_unreachable_rows() {
    let path = std::env::temp_dir().join(format!("vf-stream-errors-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir = Scratch(path);
    let graph = dir.0.join("saved.viafold");
    viafold::kernel::build_from_bytes(
        include_bytes!("fixtures/grid.osm.pbf"),
        &[("city.zip", include_bytes!("fixtures/fixture.zip"))],
        &Default::default(),
    )
    .unwrap()
    .save(&graph)
    .unwrap();

    let mut pipe = Command::new(env!("CARGO_BIN_EXE_viafold"))
        .arg("stream")
        .arg(&graph)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(pipe.stdout.take());
    writeln!(pipe.stdin.take().unwrap(), "{{\"op\":\"info\"}}").unwrap();
    let failed = pipe.wait_with_output().unwrap();
    assert_eq!(failed.status.code(), Some(14));
    let err = std::str::from_utf8(&failed.stderr).unwrap();
    assert!(err.starts_with("engine_interrupted") && err.contains("partial"));
    let export = dir.0.join("private.csv");
    let mut child = Command::new(env!("CARGO_BIN_EXE_viafold"))
        .arg("export")
        .arg(&graph)
        .arg(&export)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"op\":\"private\"}")
        .unwrap();
    let rejected = child.wait_with_output().unwrap();
    assert_eq!(rejected.status.code(), Some(15));
    let err = std::str::from_utf8(&rejected.stderr).unwrap();
    assert!(err.starts_with("invalid_query") && err.contains("request"));
    assert!(!err.contains("private"));
    assert!(!export.exists());
}
