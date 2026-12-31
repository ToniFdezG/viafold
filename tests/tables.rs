//! Round-trip analytical exports through a reader, with nulls and repeated samples.
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use viafold::{Engine, TableRequest, kernel};

struct Context {
    dir: PathBuf,
    engine: Engine,
}
impl Context {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("vf-table-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let net = kernel::build_from_bytes(
            include_bytes!("fixtures/grid.osm.pbf"),
            &[("fixture.zip", include_bytes!("fixtures/fixture.zip"))],
            &Default::default(),
        )
        .unwrap();
        Self {
            dir,
            engine: Engine::new(net).unwrap(),
        }
    }
}
impl Drop for Context {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}
fn matrix() -> Value {
    serde_json::from_str(
        include_str!("../examples/transfer.ndjson")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap()
}
fn query(value: Value) -> TableRequest {
    serde_json::from_value(value).unwrap()
}

#[test]
fn cli_writes_one_complete_csv_and_never_overwrites_or_keeps_partial_files() {
    let ctx = Context::new("one");
    let graph = ctx.dir.join("demo.viafold");
    ctx.engine.save_new(&graph).unwrap();
    let run = |target: &str, data: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_viafold"))
            .arg("export")
            .arg(&graph)
            .arg(ctx.dir.join(target))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(data.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let m = matrix().to_string();
    let good = run("a.csv", &m);
    assert!(good.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&good.stdout).unwrap(),
        json!({"format":"csv","rows":4,"nulls":2})
    );
    let csv = fs::read_to_string(ctx.dir.join("a.csv")).unwrap();
    assert_eq!(
        csv,
        concat!(
            "date,sample,departure_s,origin,percentile,network_has_frequencies,destination,minutes\n",
            "20260715,0,28500,0,50,false,0,15\n",
            "20260715,0,28500,0,50,false,1,35\n",
            "20260715,1,28800,0,50,false,0,\n",
            "20260715,1,28800,0,50,false,1,\n"
        )
    );
    let mut invalid = matrix();
    invalid["cell_budget"] = json!(0);
    for (name, request) in [
        ("a.csv", m.clone()),
        ("b.txt", m.clone()),
        ("c.csv", format!("{m}\n{m}")),
        ("d.csv", invalid.to_string()),
        ("e.parquet", invalid.to_string()),
    ] {
        let result = run(name, &request);
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("-77.05"));
    }
    assert_eq!(fs::read_to_string(ctx.dir.join("a.csv")).unwrap(), csv);
    assert_eq!(fs::read_dir(&ctx.dir).unwrap().count(), 2);
}

#[test]
fn two_exporters_cannot_publish_the_same_path() {
    let c = Context::new("race");
    let q = query(matrix());
    let path = c.dir.join("x.csv");
    let won = std::thread::scope(|s| {
        let a = s.spawn(|| c.engine.export(&q, &path));
        let b = s.spawn(|| c.engine.export(&q, &path));
        [a.join().unwrap(), b.join().unwrap()]
            .into_iter()
            .filter(Result::is_ok)
            .count()
    });
    assert_eq!(won, 1);
    assert_eq!(fs::read_dir(&c.dir).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(path).unwrap().lines().count(), 5);
}

#[cfg(feature = "parquet")]
mod parquet_files {
    use super::*;
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::record::{Field, RowAccessor};

    #[test]
    fn typed_od_rows_span_groups_and_preserve_every_repeated_sample() {
        let c = Context::new("groups");
        let mut m = matrix();
        m["origins"] = json!(vec![[-77.05, 38.9]; 67]);
        m["destinations"] = json!(
            (0..171)
                .map(|d| if d % 2 == 0 {
                    [-77.04, 38.905]
                } else {
                    [-77.03, 38.91]
                })
                .collect::<Vec<_>>()
        );
        m["departures_s"] = json!([28500, 28800, 28500]);
        m["sampling"] = json!({"percentiles":[90,10]});
        m["cell_budget"] = json!(171 * 2 * 7);
        let path = c.dir.join("times.parquet");
        let done = c.engine.export(&query(m), &path).unwrap();
        assert_eq!(done.rows, 67 * 171 * 3 * 2);
        assert_eq!(done.nulls, 67 * 171 * 2);
        let reader = SerializedFileReader::new(fs::File::open(path).unwrap()).unwrap();
        assert_eq!(reader.num_row_groups(), 5);
        assert_eq!(
            reader.metadata().file_metadata().num_rows() as u64,
            done.rows
        );
        for (i, row) in reader.get_row_iter(None).unwrap().enumerate() {
            let item = row.unwrap();
            let d = i % 171;
            let p = i / 171 % 2;
            let origin = i / (171 * 2) % 67;
            let sample = i / (171 * 2 * 67);
            assert_eq!(item.get_int(0).unwrap(), 20260715);
            assert_eq!(item.get_int(1).unwrap(), sample as i32);
            assert_eq!(item.get_int(2).unwrap(), [28500, 28800, 28500][sample]);
            assert_eq!(item.get_int(3).unwrap(), origin as i32);
            assert_eq!(item.get_int(4).unwrap(), [10, 90][p]);
            assert!(!item.get_bool(5).unwrap());
            assert_eq!(item.get_int(6).unwrap(), d as i32);
            if sample == 1 {
                assert!(matches!(
                    item.get_column_iter().nth(7).unwrap().1,
                    Field::Null
                ));
            } else {
                assert_eq!(item.get_int(7).unwrap(), [15, 35][d % 2]);
            }
        }
    }

    #[test]
    fn score_null_mask_distinguishes_rejected_snaps_from_zero_opportunities() {
        let c = Context::new("scores");
        let mut m = matrix();
        m.as_object_mut().unwrap().remove("op");
        m["origins"] = json!([[-77.05, 38.9], [0., 0.]]);
        m["limits"]["max_snap_m"] = json!(100);
        let q = query(
            json!({"op":"accessibility","query":m,"opportunities":[[3.125,7.5],[0.,0.]],"cutoffs":[36,16]}),
        );
        let path = c.dir.join("jobs.parquet");
        let done = c.engine.export(&q, &path).unwrap();
        assert_eq!((done.rows, done.nulls), (16, 8));
        let reader = SerializedFileReader::new(fs::File::open(path).unwrap()).unwrap();
        let rows = reader
            .get_row_iter(None)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        for r in rows {
            let sample = r.get_int(1).unwrap();
            let origin = r.get_int(3).unwrap();
            let attribute = r.get_int(6).unwrap();
            let cutoff = r.get_int(7).unwrap();
            if origin == 1 {
                assert!(matches!(r.get_column_iter().nth(8).unwrap().1, Field::Null));
            } else {
                let v = if sample == 1 || attribute == 1 {
                    0.
                } else if cutoff == 16 {
                    3.125
                } else {
                    10.625
                };
                assert_eq!(r.get_double(8).unwrap(), v);
            }
        }
    }
}

#[test]
fn stream_export_requires_an_explicit_directory_and_recovers_after_rejections() {
    let c = Context::new("opt-in");
    let graph = c.dir.join("demo.viafold");
    c.engine.save_new(&graph).unwrap();
    let run = |enabled: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_viafold"));
        cmd.arg("stream").arg(&graph).current_dir(&c.dir);
        if enabled {
            cmd.arg("--output-dir").arg(&c.dir);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        for file in [
            "../bad.csv",
            "bad/dir.csv",
            "-bad.csv",
            "good.csv",
            "good.csv",
        ] {
            let record = json!({"op":"export","file":file,"query":matrix()});
            writeln!(input, "{record}").unwrap();
        }
        writeln!(input, "{}", json!({"op":"info"})).unwrap();
        writeln!(input, "{}", json!({"op":"info","private":true})).unwrap();
        drop(input);
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success());
        String::from_utf8(result.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>()
    };
    let rejected = run(false);
    assert!(rejected[..5].iter().all(|r| r["type"] == "error"));
    assert_eq!(fs::read_dir(&c.dir).unwrap().count(), 1);
    let allowed = run(true);
    assert!(allowed[..3].iter().all(|r| r["type"] == "error"));
    assert_eq!(
        allowed[3],
        json!({"type":"export","format":"csv","rows":4,"nulls":2})
    );
    assert_eq!(allowed[4]["type"], "error");
    assert_eq!(allowed[5], rejected[5]);
    assert_eq!(allowed[5]["type"], "info");
    assert_eq!(allowed[6], rejected[6]);
    assert_eq!(allowed[6]["code"], "invalid_query");
    assert_eq!(fs::read_dir(&c.dir).unwrap().count(), 2);
}

fn journey_query() -> TableRequest {
    let mut m = matrix();
    m.as_object_mut().unwrap().remove("departures_s");
    m["op"] = json!("journey_matrix");
    m["at_s"] = json!([30600, 30601, 30600]);
    m["arrive_by"] = json!(true);
    query(m)
}

#[test]
fn journey_csv_uses_query_seconds_and_keeps_the_reason_for_an_empty_cell() {
    let c = Context::new("clock-csv");
    let path = c.dir.join("deadlines.csv");
    let summary = c.engine.export(&journey_query(), &path).unwrap();
    assert_eq!((summary.rows, summary.nulls), (6, 2));
    let text = fs::read_to_string(path).unwrap();
    let rows: Vec<_> = text.lines().collect();
    assert_eq!(
        rows[0],
        "date,origin,sample,at_s,destination,arrive_by,status,departure_s,arrival_s,duration_s,walking_s,boardings,estimated"
    );
    assert_eq!(rows[2], "20260715,0,0,30600,1,true,unreachable,,,,,,");
    assert_eq!(
        rows[4],
        "20260715,0,1,30601,1,true,found,28738,30601,1863,2,2,false"
    );
    assert_eq!(rows[6], "20260715,0,2,30600,1,true,unreachable,,,,,,");
    let changed = kernel::apply_trip_updates(
        c.engine.network(),
        "fixture",
        20260715,
        &[kernel::TripUpdate {
            trip: "T2".into(),
            delay_s: Some(0),
            ..Default::default()
        }],
    )
    .unwrap();
    let updated = Engine::new(changed).unwrap();
    let path = c.dir.join("estimated.csv");
    let mut request = matrix();
    request.as_object_mut().unwrap().remove("departures_s");
    request["op"] = json!("journey_matrix");
    request["at_s"] = json!([28500]);
    updated.export(&query(request), &path).unwrap();
    assert!(
        fs::read_to_string(path)
            .unwrap()
            .contains(",estimates_required,,,,,,")
    );
}

#[cfg(feature = "parquet")]
#[test]
fn journey_parquet_preserves_status_and_nullable_seconds() {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::record::{Field, RowAccessor};
    let c = Context::new("clock-parquet");
    let path = c.dir.join("clocks.parquet");
    let summary = c.engine.export(&journey_query(), &path).unwrap();
    assert_eq!((summary.rows, summary.nulls), (6, 2));
    let reader = SerializedFileReader::new(fs::File::open(path).unwrap()).unwrap();
    let records = reader
        .get_row_iter(None)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    for index in [1, 5] {
        let r = &records[index];
        assert_eq!(r.get_string(6).unwrap(), "unreachable");
        assert_eq!(r.get_column_iter().count(), 13);
        assert!(
            r.get_column_iter()
                .skip(7)
                .all(|(_, v)| matches!(v, Field::Null))
        );
    }
    let r = &records[3];
    assert!(r.get_bool(5).unwrap());
    assert_eq!(r.get_string(6).unwrap(), "found");
    assert_eq!(
        [7, 8, 9, 10, 11].map(|i| r.get_int(i).unwrap()),
        [28738, 30601, 1863, 2, 2]
    );
    assert!(!r.get_bool(12).unwrap());
}

#[test]
fn duration_csv_omits_unused_columns_and_distinguishes_strict_misses() {
    let c = Context::new("durations");
    let updated = Engine::new(
        kernel::apply_trip_updates(
            c.engine.network(),
            "fixture",
            20260715,
            &[kernel::TripUpdate {
                trip: "T2".into(),
                delay_s: Some(60),
                ..Default::default()
            }],
        )
        .unwrap(),
    )
    .unwrap();
    let mut m = matrix();
    m.as_object_mut().unwrap().remove("departures_s");
    m["op"] = json!("journey_durations");
    m["at_s"] = json!([28500]);
    m["destinations"]
        .as_array_mut()
        .unwrap()
        .push(json!([0, 0]));
    for allow in [false, true] {
        let path = c.dir.join(format!("seconds-{allow}.csv"));
        m["allow_estimates"] = json!(allow);
        let summary = updated.export(&query(m.clone()), &path).unwrap();
        assert_eq!(
            (summary.rows, summary.nulls),
            (3, if allow { 1 } else { 2 })
        );
        let csv = fs::read_to_string(path).unwrap();
        let rows: Vec<_> = csv.lines().collect();
        assert_eq!(
            rows[0],
            "date,origin,sample,at_s,destination,arrive_by,status,duration_s,estimated"
        );
        assert_eq!(rows[1], "20260715,0,0,28500,0,false,found,901,false");
        assert_eq!(
            rows[2],
            if allow {
                "20260715,0,0,28500,1,false,found,2161,true"
            } else {
                "20260715,0,0,28500,1,false,estimates_required,,"
            }
        );
        assert_eq!(rows[3], "20260715,0,0,28500,2,false,unreachable,,");
    }
    let invalid = c.dir.join("invalid.csv");
    m["cell_budget"] = json!(1);
    assert!(updated.export(&query(m), &invalid).is_err());
    assert!(!invalid.exists());
}

#[cfg(feature = "parquet")]
#[test]
fn duration_parquet_keeps_axes_flags_and_nulls_across_a_row_group() {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::record::{Field, RowAccessor};
    let c = Context::new("duration-parquet");
    let path = c.dir.join("duration.parquet");
    let mut m = matrix();
    m.as_object_mut().unwrap().remove("departures_s");
    m["op"] = json!("journey_durations");
    m["arrive_by"] = json!(true);
    m["at_s"] = json!(vec![30659; 64]);
    m["destinations"] = json!(
        (0..257)
            .map(|i| if i % 2 == 0 {
                [-77.03, 38.91]
            } else {
                [0., 0.]
            })
            .collect::<Vec<_>>()
    );
    m["cell_budget"] = json!(257 * 64);
    let summary = c.engine.export(&query(m), &path).unwrap();
    assert_eq!((summary.rows, summary.nulls), (257 * 64, 128 * 64));
    let reader = SerializedFileReader::new(fs::File::open(path).unwrap()).unwrap();
    assert_eq!(reader.num_row_groups(), 2);
    let mut count = 0;
    for (i, entry) in reader.get_row_iter(None).unwrap().enumerate() {
        let r = entry.unwrap();
        assert_eq!(r.get_column_iter().count(), 9);
        let j = (i % 257) as i32;
        assert_eq!(
            [0, 1, 2, 3, 4].map(|n| r.get_int(n).unwrap()),
            [20260715, 0, (i / 257) as i32, 30659, j]
        );
        assert!(r.get_bool(5).unwrap());
        if j % 2 == 0 {
            assert_eq!(r.get_string(6).unwrap(), "found");
            assert_eq!(r.get_int(7).unwrap(), 1863);
            assert!(!r.get_bool(8).unwrap());
        } else {
            assert_eq!(r.get_string(6).unwrap(), "unreachable");
            assert!(
                r.get_column_iter()
                    .skip(7)
                    .all(|(_, v)| matches!(v, Field::Null))
            );
        }
        count += 1;
    }
    assert_eq!(count, 257 * 64);
}
