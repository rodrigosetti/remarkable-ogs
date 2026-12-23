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

    fn username_path(&self) -> PathBuf {
        self.0.join("username")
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
        self.read(self.path())
    }

    pub(crate) fn username(&self) -> Option<String> {
        self.read(self.username_path()).ok().flatten()
    }

    fn read(&self, path: PathBuf) -> io::Result<Option<String>> {
        match self.check_directory() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        }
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
        if !self.exists() {
            // A new pairing must never inherit a previous account's label.
            self.remove(self.username_path())?;
        }
        self.write(self.path(), token)
    }

    pub(crate) fn remember_username(&self, username: &str) {
        if self.username().as_deref() != Some(username) && self.check_directory().is_ok() {
            // A missing display hint must not interrupt a working session.
            let _ = self.write(self.username_path(), username);
        }
    }

    fn write(&self, path: PathBuf, value: &str) -> io::Result<()> {
        let temp = self
            .0
            .join(format!(".account-{:016x}", rand::random::<u64>()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| {
            file.write_all(value.as_bytes())?;
            file.sync_all()?;
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(crate) fn forget(&self) -> io::Result<()> {
        self.remove(self.path())?;
        self.remove(self.username_path())
    }

    fn remove(&self, path: PathBuf) -> io::Result<()> {
        match self.check_directory().and_then(|()| fs::remove_file(path)) {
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
        assert!(store.username().is_none());
        store.remember_username("Alice");
        assert_eq!(
            fs::metadata(store.username_path()).unwrap().mode() & 0o777,
            0o600
        );
        let reopened = Store(store.0.clone());
        assert_eq!(reopened.load().unwrap().as_deref(), Some("first"));
        assert_eq!(reopened.username().as_deref(), Some("Alice"));
        reopened.save("second").unwrap();
        assert_eq!(store.load().unwrap().as_deref(), Some("second"));
        assert_eq!(store.username().as_deref(), Some("Alice"));
        reopened.remember_username("Renamed");
        assert_eq!(store.username().as_deref(), Some("Renamed"));
        reopened.forget().unwrap();
        assert!(store.load().unwrap().is_none());
        assert!(!store.username_path().exists());
        symlink(store.path(), store.username_path()).unwrap();
        assert!(store.username().is_none());
        store.save("third").unwrap();
        assert!(store.username().is_none());
        store.forget().unwrap();
        symlink("missing", store.path()).unwrap();
        assert!(store.load().is_err());
        store.forget().unwrap();
        fs::remove_dir(store.0).unwrap();
    }
}
