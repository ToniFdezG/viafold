//! Identity of the actual import stream. A digest covers each raw file
//! name and payload in order, even when two archives contain the same rows.
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use viafold_kernel::{BuildInputs, BuildOptions};

pub(super) struct Identity(Sha256);

impl Identity {
    pub fn new(inputs: &BuildInputs) -> Self {
        let mut h = Sha256::new();
        h.update(b"viafold/import/v1\0");
        h.update(env!("CARGO_PKG_VERSION").as_bytes());
        h.update([0]);
        h.update(inputs.import_parameters());
        Self(h)
    }

    fn header(&mut self, path: &Path, size: u64) {
        let name = path
            .file_name()
            .expect("import from a directory")
            .as_encoded_bytes();
        self.0.update((name.len() as u64).to_le_bytes());
        self.0.update(name);
        self.0.update(size.to_le_bytes());
    }

    pub fn observe(&mut self, path: &Path, bytes: &[u8]) {
        self.header(path, bytes.len() as u64);
        self.0.update(bytes);
    }

    pub fn finish(self) -> String {
        format!("v1:{}", crate::fingerprint::hex(self.0.finalize().into()))
    }

    pub fn known(key: &str) -> bool {
        key.strip_prefix("v1:").is_some_and(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
    }
}

/// Read in bounded chunks even for multi-gigabyte extracts. File lengths
/// frame the bytes, but a length or a timestamp can never authorize a hit.
fn read(inputs: &BuildInputs) -> io::Result<String> {
    let mut buffer = vec![0; 64 * 1024];
    let mut key = Identity::new(inputs);
    for path in inputs.paths() {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        key.header(path, size);
        let mut left = size;
        let mut file = file.take(size);
        while left > 0 {
            let n = match file.read(&mut buffer) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => other?,
            };
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "import changed while reading",
                ));
            }
            key.0.update(&buffer[..n]);
            left -= n as u64;
        }
        if file.into_inner().metadata()?.len() != size {
            return Err(io::Error::other("import changed while reading"));
        }
    }
    Ok(key.finish())
}

pub(super) const CHANGED: &str = "import changed during build or lookup";

pub(super) struct Sources<'a> {
    pub spec: BuildInputs,
    dir: &'a Path,
    options: &'a BuildOptions,
    files: Vec<std::fs::Metadata>,
}

impl<'a> Sources<'a> {
    pub fn open(dir: &'a Path, options: &'a BuildOptions) -> Result<Self, String> {
        let spec = BuildInputs::from_dir(dir, options).map_err(|e| e.to_string())?;
        let files = spec
            .paths()
            .map(|p| {
                let m = p.metadata().map_err(super::io)?;
                if !m.is_file() {
                    return Err("expected regular import files".to_string());
                }
                Ok(m)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            spec,
            dir,
            options,
            files,
        })
    }

    pub fn digest(&self) -> Result<String, String> {
        read(&self.spec).map_err(super::io)
    }

    // Metadata can veto reuse if the directory changed while hashing.
    // It never replaces a comparison of the full source bytes.
    pub fn verify(&self) -> Result<(), String> {
        let now = BuildInputs::from_dir(self.dir, self.options).map_err(|e| e.to_string())?;
        if !self.spec.paths().eq(now.paths()) {
            return Err(CHANGED.into());
        }
        for (path, before) in self.spec.paths().zip(&self.files) {
            if !super::slot::same(before, &path.metadata().map_err(super::io)?) {
                return Err(CHANGED.into());
            }
        }
        Ok(())
    }
}
