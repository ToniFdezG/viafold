//! Exclusive publication of complete graphs and analytical tables.
use std::fs::File;
use std::io;
use std::path::Path;

/// Write and sync a new file beside its final path. A filesystem that
/// supports hard links is required. An existing target is never opened
/// or replaced. A failed operation may leave a temporary sibling if the
/// operating system cannot unlink it.
pub fn write_new<T>(path: &Path, write: impl FnOnce(&mut File) -> io::Result<T>) -> io::Result<T> {
    publish(path, false, write)
}

pub(crate) fn publish<T>(
    path: &Path,
    replace: bool,
    write: impl FnOnce(&mut File) -> io::Result<T>,
) -> io::Result<T> {
    static SAVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    // Beside the target, so that the rename stays within one file
    // system. The file is created only if nothing has that name (a
    // name already taken, link or file, is never written through):
    // the process id and a counter keep concurrent saves apart, and
    // another name is tried when one is taken.
    let create = || -> std::io::Result<(std::fs::File, std::path::PathBuf)> {
        let mut taken = None;
        for _ in 0..64 {
            let mut name = path.file_name().unwrap_or_default().to_os_string();
            name.push(format!(
                ".{}-{}.part",
                std::process::id(),
                SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            let part = path.with_file_name(name);
            let made = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&part);
            match made {
                Ok(file) => return Ok((file, part)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => taken = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(taken.unwrap_or_else(|| std::io::ErrorKind::AlreadyExists.into()))
    };
    // only a file this call created is ever removed

    let (mut file, part) = create()?;
    let result = write(&mut file).and_then(|result| file.sync_all().map(|()| result));
    drop(file);
    let status = result.and_then(|result| {
        if replace {
            std::fs::rename(&part, path)?;
        } else {
            // Both names point at a complete synced file. Publishing
            // succeeded even if cleanup of the private name fails.
            std::fs::hard_link(&part, path)?;
        }
        Ok(result)
    });
    if !replace || status.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn failed_refresh_cannot_publish_half_a_graph() {
        let dir = std::env::temp_dir().join(format!("vf-part-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("network.viafold");
        let fault = |out: &mut File| -> io::Result<()> {
            out.write_all(b"partial graph")?;
            Err(io::Error::other("injected write failure"))
        };
        assert!(write_new(&path, fault).is_err());
        assert!(!path.exists());
        write_new(&path, |out| out.write_all(b"old graph")).unwrap();
        assert!(publish(&path, true, fault).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old graph");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
