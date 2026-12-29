//! Deterministic changes between lookup and publication.
use super::{
    identity::{Identity, Sources},
    slot::Slot,
};
use std::fs;
use std::path::Path;
use viafold_kernel::{BuildInputs, BuildOptions};

#[test]
fn ordering_and_field_boundaries_are_part_of_the_key() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let inputs = BuildInputs::from_dir(source, &BuildOptions::default()).unwrap();
    let digest = |pairs: &[(&str, &[u8])]| {
        let mut key = Identity::new(&inputs);
        for (name, data) in pairs {
            key.observe(Path::new(name), data);
        }
        key.finish()
    };
    let a = ("north.zip", b"equal".as_slice());
    let b = ("south.zip", b"equal".as_slice());
    let key = digest(&[a, b]);
    assert!(Identity::known(&key));
    assert_ne!(key, digest(&[b, a]));
    assert_ne!(key, digest(&[a]));
    assert_ne!(digest(&[("a", b"bc")]), digest(&[("ab", b"c")]));
    assert_eq!(
        key,
        digest(&[("one/north.zip", a.1), ("two/south.zip", b.1)])
    );
}

#[test]
fn changes_in_a_directory_or_slot_abort_an_in_progress_lookup() {
    let dir = std::env::temp_dir().join(format!("vf-content-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let map = dir.join("map.pbf");
    let opts = BuildOptions::default();
    let data = vec![42; 128 * 1024 + 1];
    fs::write(&map, &data).unwrap();
    let load = || Sources::open(&dir, &opts).unwrap();
    let inputs = load();
    let mut key = Identity::new(&inputs.spec);
    key.observe(&map, &data);
    assert_eq!(key.finish(), inputs.digest().unwrap());
    inputs.verify().unwrap();
    let mut replaced = data;
    *replaced.last_mut().unwrap() = 0;
    let original = inputs.digest().unwrap();
    fs::write(&map, &replaced).unwrap();
    assert_ne!(load().digest().unwrap(), original);
    fs::write(&map, b"shorter").unwrap();
    assert!(inputs.verify().is_err());
    let next = load();
    fs::write(dir.join("new.zip"), b"new").unwrap();
    assert!(next.verify().is_err());
    let target = dir.join("network.viafold");
    {
        let slot = Slot::lock(&target).unwrap();
        fs::write(&target, b"unrelated").unwrap();
        assert!(slot.verify().is_err());
    }
    {
        let slot = Slot::lock(&target).unwrap();
        fs::write(&target, b"another file").unwrap();
        assert!(slot.verify().is_err());
    }
    fs::remove_dir_all(dir).unwrap();
}
