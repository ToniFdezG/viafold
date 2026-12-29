/// Lowercase SHA-256 text shared by source imports and realtime revisions.
pub(crate) fn hex(bytes: [u8; 32]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        write!(hex, "{byte:02x}").expect("writing to a string");
    }
    hex
}
