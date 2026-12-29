//! Cooperative exclusion is separate from atomic graph publication.
//! The lock stays at a stable name when a new inode replaces the graph.
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub(super) struct Slot<'a> {
    path: &'a Path,
    before: Option<Metadata>,
    _guard: File,
}

fn regular(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => Ok(Some(m)),
        Ok(_) => Err(io::Error::other(
            "expected a regular cache file without symlinks",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn lock_path(path: &Path) -> io::Result<PathBuf> {
    let mut name = path
        .file_name()
        .ok_or_else(|| io::Error::other("expected a graph file name"))?
        .to_owned();
    name.push(".lock");
    Ok(path.with_file_name(name))
}

pub(super) fn same(a: &Metadata, b: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if a.ino() != b.ino()
            || a.dev() != b.dev()
            || a.ctime() != b.ctime()
            || a.ctime_nsec() != b.ctime_nsec()
        {
            return false;
        }
    }
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

impl<'a> Slot<'a> {
    pub fn lock(path: &'a Path) -> io::Result<Self> {
        let lock = lock_path(path)?;
        regular(&lock)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .truncate(false)
            .create(true)
            .open(&lock)?;
        file.lock()?;
        let guard = file.metadata()?;
        if guard.len() != 0 || !regular(&lock)?.is_some_and(|m| same(&guard, &m)) {
            return Err(io::Error::other("cache lock changed or is not empty"));
        }
        let before = regular(path)?;
        Ok(Self {
            path,
            before,
            _guard: file,
        })
    }

    pub fn exists(&self) -> bool {
        self.before.is_some()
    }

    pub fn verify(&self) -> io::Result<()> {
        match (&self.before, regular(self.path)?) {
            (None, None) => Ok(()),
            (Some(a), Some(b)) if same(a, &b) => Ok(()),
            _ => Err(io::Error::other("cache target changed during import")),
        }
    }
}
