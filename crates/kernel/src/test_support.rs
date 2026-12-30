//! Small synthetic graphs shared by kernel tests.

/// Build an independent copy. Callers may change stop links or prime caches.
pub(crate) fn transfer_network() -> crate::Network {
    crate::build_from_bytes(
        include_bytes!("../../../tests/fixtures/grid.osm.pbf"),
        &[(
            "fixture.zip",
            include_bytes!("../../../tests/fixtures/fixture.zip"),
        )],
        &crate::BuildOptions::default(),
    )
    .unwrap()
}
