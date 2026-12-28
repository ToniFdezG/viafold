//! File and byte readers must preserve the graph and reject the same damage.
use super::{from_bytes, from_reader, HEADER, SECTION_HEADER};
use std::io::{self, Read};

struct Chunks<'a> {
    remaining: &'a [u8],
    step: usize,
    interrupt: bool,
}

impl Read for Chunks<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.interrupt = !self.interrupt;
        if self.interrupt {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = self.step.min(buf.len());
        self.remaining.read(&mut buf[..n])
    }
}
fn bytes() -> Vec<u8> {
    crate::build_from_bytes(
        include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "city.zip",
            include_bytes!("../../../../tests/fixtures/pathways.zip"),
        )],
        &crate::BuildOptions::default(),
    )
    .unwrap()
    .to_bytes()
}
fn stream(data: &[u8], step: usize) -> Result<Vec<u8>, String> {
    let file = Chunks {
        remaining: data,
        step,
        interrupt: false,
    };
    let result = from_reader(file, None).unwrap().map(|n| n.to_bytes());
    let file = Chunks {
        remaining: data,
        step,
        interrupt: false,
    };
    let bounded = from_reader(file, Some(data.len() as u64))
        .unwrap()
        .map(|n| n.to_bytes());
    assert_eq!(bounded, result);
    result
}
#[test]
fn tiny_reads_cross_every_boundary_and_retry_interruptions() {
    let graph = bytes();
    for step in [1, 3, 7, 8, 15, 16, 63, 64, 127, 4096, usize::MAX] {
        assert_eq!(stream(&graph, step).unwrap(), graph);
    }
}
#[test]
fn the_stream_never_trusts_table_lengths_or_reuses_trailing_bytes() {
    let mut graph = bytes();
    let mut offset = HEADER;
    let mut cuts = vec![0, 7, 8, 55, 56, 63, 64];
    while offset < graph.len() {
        let len = u64::from_le_bytes(graph[offset + 8..offset + 16].try_into().unwrap()) as usize;
        cuts.extend([
            offset + 1,
            offset + SECTION_HEADER - 1,
            offset + SECTION_HEADER,
        ]);
        offset += SECTION_HEADER + len;
        cuts.push(offset - 1);
    }
    for n in cuts {
        assert!(stream(&graph[..n], 127).is_err(), "cut at {n}");
    }
    for at in [8, 48, 56, 64, 72, 80, graph.len() - 8] {
        let mut bad = graph.clone();
        bad[at..at + 8].copy_from_slice(&(u64::MAX - 7).to_le_bytes());
        assert_eq!(stream(&bad, 17).unwrap_err(), from_bytes(&bad).unwrap_err());
    }
    graph.push(42);
    assert_eq!(
        stream(&graph, 16).unwrap_err(),
        from_bytes(&graph).unwrap_err()
    );
}

#[test]
fn short_payload_cannot_consume_a_header_from_the_next_message() {
    // A stream with a valid-looking header past its declared boundary.
    let mut invalid = super::header(8, super::FORMAT).to_vec();
    invalid.extend(super::section_header(*b"STRT", 0));
    assert_eq!(stream(&invalid, 3).unwrap_err(), super::cut_short());
}

#[test]
fn a_file_that_grows_or_shrinks_after_stat_is_still_refused() {
    let mut graph = bytes();
    let known = Some(graph.len() as u64);
    for end in [0, HEADER + SECTION_HEADER + 13, graph.len() - 1] {
        assert!(from_reader(&graph[..end], known).unwrap().is_err());
    }
    graph.push(17);
    assert_eq!(
        from_reader(graph.as_slice(), known).unwrap().unwrap_err(),
        super::cut_short()
    );
}

#[test]
fn preserve_io_errors_while_reading_street_columns() {
    struct Fault;
    impl Read for Fault {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("failed street read"))
        }
    }
    let graph = bytes();
    let input = graph[..HEADER + SECTION_HEADER + 13].chain(Fault);
    let error = from_reader(input, Some(graph.len() as u64)).unwrap_err();
    assert_eq!(error.to_string(), "failed street read");
}

#[test]
fn legacy_pathways_preserve_their_precision_and_version_when_saved_again() {
    use crate::{BuildOptions, Network, PathwayTiming, StationOptions};
    let graph = crate::build_from_bytes(
        include_bytes!("../../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "city.zip",
            include_bytes!("../../../../tests/fixtures/station_levels.zip"),
        )],
        &BuildOptions::default(),
    )
    .unwrap();
    let mut layer = graph.layer().clone();
    layer.paths.legacy = true;
    let v7 = Network::new(graph.street().clone(), layer).to_bytes();
    let old = from_bytes(&v7).unwrap();
    assert_eq!(old.graph_format(), 7);
    assert_eq!(old.to_bytes(), v7);
    assert_eq!(stream(&v7, 11).unwrap(), v7);
    for (net, length, lift) in [(&old, 37186, 110), (&graph, 37185, 140)] {
        let path = |a, b| {
            net.layer()
                .station_path(
                    "city",
                    a,
                    b,
                    StationOptions {
                        pathway_timing: PathwayTiming::Otp,
                        ..Default::default()
                    },
                )
                .unwrap()
                .unwrap()
        };
        assert_eq!(path("E", "H:1").steps[0].duration_ms, Some(length));
        assert_eq!(path("H:1", "H:2").seconds, lift);
    }
    // A valid checksum is insufficient. Verify the values themselves.
    for (original, bad) in [
        (37.1856_f64, f64::NAN),
        (37.1856, -0.0001),
        (37.1856, 12.34),
        (2.5, f64::INFINITY),
        (2.5, -1.),
    ] {
        let mut bytes = graph.to_bytes();
        let indices: Vec<_> = bytes
            .windows(8)
            .enumerate()
            .filter(|(_, w)| *w == original.to_le_bytes())
            .map(|(i, _)| i)
            .collect();
        assert_eq!(indices.len(), 1);
        let at = indices[0];
        bytes[at..at + 8].copy_from_slice(&bad.to_le_bytes());
        let mut sum = super::Checksum::new();
        sum.update(&bytes[HEADER..]);
        sum.update(&bytes[..56]);
        bytes[56..64].copy_from_slice(&sum.value().to_le_bytes());
        assert!(from_bytes(&bytes).is_err());
        assert!(stream(&bytes, 41).is_err());
    }
}
