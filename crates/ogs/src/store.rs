use std::{
    env, fs, io,
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::PathBuf,
};

pub(crate) const STORAGE_ERROR: &str =
    "Cannot access the private Goban account file. Check space and permissions on the tablet.";

// Outside the installed package: upgrades preserve the session and a copied
// application directory never carries account credentials.
pub(crate) struct Store(PathBuf);

pub(crate) fn tablet() -> bool {
    cfg!(target_os = "linux") || env::var("GOBAN_PAIRING").as_deref() == Ok("1")
}

impl Store {
    pub(crate) fn local() -> Result<Self, &'static str> {
        let home = if cfg!(all(target_os = "linux", target_arch = "arm")) {
            PathBuf::from("/home/root")
        } else {
            PathBuf::from(env::var_os("HOME").ok_or(STORAGE_ERROR)?)
        };
        Ok(Self(home.join(".goban")))
    }

    fn path(&self) -> PathBuf {
        self.0.join("refresh-token")
    }

    fn check_directory(&self) -> io::Result<()> {
        let dir = fs::symlink_metadata(&self.0)?;
        if !dir.is_dir() || dir.mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    pub(crate) fn exists(&self) -> bool {
        self.path().symlink_metadata().is_ok()
    }

    pub(crate) fn load(&self) -> io::Result<Option<String>> {
        match self.check_directory() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        }
        let path = self.path();
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        if !meta.is_file() || meta.mode() & 0o077 != 0 || meta.len() == 0 || meta.len() > 16384 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        fs::read_to_string(path).map(Some)
    }

    pub(crate) fn save(&self, token: &str) -> io::Result<()> {
        match fs::DirBuilder::new().mode(0o700).create(&self.0) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => self.check_directory()?,
            result => result?,
        }
        let temp = self
            .0
            .join(format!(".refresh-{:016x}", rand::random::<u64>()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| {
            file.write_all(token.as_bytes())?;
            file.sync_all()?;
            fs::rename(&temp, self.path())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(crate) fn forget(&self) -> io::Result<()> {
        match self
            .check_directory()
            .and_then(|_| fs::remove_file(self.path()))
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn refresh_survives_restart_rotates_privately_and_can_be_forgotten() {
        let store = Store(env::temp_dir().join(format!("goban-{:016x}", rand::random::<u64>())));
        assert!(store.load().unwrap().is_none());
        store.save("first").unwrap();
        assert_eq!(fs::metadata(&store.0).unwrap().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(store.path()).unwrap().mode() & 0o777, 0o600);
        let reopened = Store(store.0.clone());
        assert_eq!(reopened.load().unwrap().as_deref(), Some("first"));
        reopened.save("second").unwrap();
        assert_eq!(store.load().unwrap().as_deref(), Some("second"));
        reopened.forget().unwrap();
        assert!(store.load().unwrap().is_none());
        symlink("missing", store.path()).unwrap();
        assert!(store.load().is_err());
        store.forget().unwrap();
        fs::remove_dir(store.0).unwrap();
    }
}
