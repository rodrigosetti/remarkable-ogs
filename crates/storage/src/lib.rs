use std::{fs::File, io, path::Path};
use tempfile::NamedTempFile;

/// Write to a private (0600 on Unix) sibling file, sync it, then atomically
/// replace the destination. The parent must already exist; callers own its
/// permissions and policy. This syncs the file, not the parent directory.
///
/// # Errors
///
/// Returns an error if staging, writing, syncing, or replacing the file fails.
pub fn replace(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary = NamedTempFile::new_in(parent)?;
    write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    #[test]
    fn partial_write_never_publishes_or_truncates_the_destination() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings");
        fs::write(&path, "prior settings").unwrap();

        let result = replace(&path, |file| {
            file.write_all(b"partial")?;
            assert_eq!(fs::read_to_string(&path).unwrap(), "prior settings");
            Err(io::ErrorKind::WriteZero.into())
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WriteZero);
        assert_eq!(fs::read_to_string(&path).unwrap(), "prior settings");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        replace(&path, |file| file.write_all(b"new")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }

    #[test]
    fn failed_rename_cleans_up_the_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("occupied");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("existing"), "keep me").unwrap();

        assert!(replace(&path, |file| file.write_all(b"replacement")).is_err());
        assert_eq!(
            fs::read_to_string(path.join("existing")).unwrap(),
            "keep me"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
