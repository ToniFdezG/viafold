use super::bytes;
use crate::{GraphFile, Network};
use std::fs;
use std::io::Write;
use std::path::Path;

fn with_path(label: &str, check: impl FnOnce(&Path)) {
    let dir = std::env::temp_dir().join(format!("vf-{label}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    check(&dir.join("network.viafold"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_file_limit_applies_to_the_open_revision() {
    with_path("limit", |path| {
        let data = bytes();
        let size = data.len() as u64;
        assert!(GraphFile::open(path, size).is_err());
        assert!(GraphFile::open(path.parent().unwrap(), size).is_err());
        fs::write(path, &data).unwrap();
        assert!(GraphFile::open(path, size - 1).is_err());
        for limit in [size, size + 1, u64::MAX] {
            let opened = GraphFile::open(path, limit).unwrap();
            assert_eq!(opened.len_bytes(), size);
            assert_eq!(opened.load().unwrap().to_bytes(), data);
        }
        let current = Network::from_bytes(&data).unwrap();
        let mut legacy = current.layer().clone();
        legacy.paths.legacy = true;
        let old = Network::new(current.street().clone(), legacy);
        old.save(path).unwrap();
        let restored = GraphFile::open(path, u64::MAX).unwrap().load().unwrap();
        assert_eq!(restored.graph_format(), 7);
        assert_eq!(restored.to_bytes(), old.to_bytes());
    });
}

#[test]
fn atomic_replacement_preserves_a_reader_and_detects_a_same_size_change() {
    with_path("replace", |path| {
        let mut graph = Network::from_bytes(&bytes()).unwrap();
        graph.set_note("id", "old");
        graph.save(path).unwrap();
        let first = GraphFile::open(path, u64::MAX).unwrap();
        let size = first.len_bytes();
        graph.save(path).unwrap();
        assert_eq!(
            GraphFile::open(path, size).unwrap().revision(),
            first.revision()
        );
        graph.set_note("id", "new");
        graph.save(path).unwrap();
        let next = GraphFile::open(path, size).unwrap();
        assert_eq!(next.len_bytes(), size);
        assert_ne!(first.revision(), next.revision());
        assert_eq!(first.load().unwrap().note("id"), Some("old"));
        assert_eq!(next.load().unwrap().note("id"), Some("new"));
    });
}

#[test]
fn invalid_headers_lengths_and_changed_payloads_fail_closed() {
    with_path("damage", |path| {
        let original = bytes();
        let size = original.len() as u64;
        for n in [0, 63, 64, original.len() - 1] {
            fs::write(path, &original[..n]).unwrap();
            assert!(GraphFile::open(path, size).is_err());
        }
        let mut damaged = original.clone();
        damaged[0] ^= 1;
        fs::write(path, &damaged).unwrap();
        assert!(GraphFile::open(path, size).is_err());
        fs::write(path, &original).unwrap();
        let open = || GraphFile::open(path, size).unwrap();
        let reader = open();
        fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(b"x")
            .unwrap();
        assert!(reader.load().is_err());
        assert!(GraphFile::open(path, size + 1).is_err());
        fs::write(path, &original).unwrap();
        let reader = open();
        fs::write(path, &original[..original.len() - 1]).unwrap();
        assert!(reader.load().is_err());
        let mut changed = original;
        *changed.last_mut().unwrap() ^= 1;
        fs::write(path, &changed).unwrap();
        assert!(open().load().is_err());
    });
}
