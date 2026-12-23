use crate::gtp::Remote;
use goban_core::BoardSize;
use std::{
    collections::BTreeMap,
    env, fs, io,
    io::Write,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub(crate) enum BoardMode {
    GnuGo,
    Remote,
    QuickMatch,
}

impl BoardMode {
    fn size_file(self) -> &'static str {
        match self {
            Self::GnuGo => "gnugo-size",
            Self::Remote => "remote-size",
            Self::QuickMatch => "quick-match-size",
        }
    }
}

#[derive(Default)]
pub(crate) struct Settings(Option<PathBuf>);

impl Settings {
    pub fn new() -> Self {
        Self(settings_dir())
    }

    #[cfg(test)]
    pub fn in_directory(dir: PathBuf) -> Self {
        Self(Some(dir))
    }

    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.0.as_ref()?.join(file)).ok()
    }

    fn directory(&self) -> io::Result<&Path> {
        let dir = self.0.as_deref().ok_or(io::ErrorKind::NotFound)?;
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir)?;
        Ok(dir)
    }

    fn save(&self, file: &str, value: impl AsRef<[u8]>) -> io::Result<()> {
        goban_storage::replace(&self.directory()?.join(file), |file| {
            file.write_all(value.as_ref())
        })
    }

    pub fn preferences(&self) -> BTreeMap<String, bool> {
        self.read("preferences.json")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_preferences(&self, preferences: &BTreeMap<String, bool>) -> io::Result<()> {
        self.save("preferences.json", serde_json::to_vec(preferences)?)
    }

    pub fn size(&self, mode: BoardMode) -> BoardSize {
        self.read(mode.size_file())
            .and_then(|s| s.trim().parse().ok())
            .and_then(|n| BoardSize::new(n).ok())
            .unwrap_or_default()
    }

    pub fn save_size(&self, mode: BoardMode, size: BoardSize) -> io::Result<()> {
        self.save(mode.size_file(), size.side().to_string())
    }

    pub fn gnugo_level(&self) -> u8 {
        self.read("gnugo-level")
            .and_then(|s| s.trim().parse().ok())
            .filter(|&n| n <= 10)
            .unwrap_or(3)
    }

    pub fn save_gnugo_level(&self, level: u8) -> io::Result<()> {
        self.save("gnugo-level", level.to_string())
    }

    pub fn remote(&self) -> Option<Remote> {
        self.read("remote.json")
            .and_then(|s| serde_json::from_str(&s).ok())
            .filter(Remote::valid)
    }

    pub fn save_remote(&self, remote: Option<Remote>) -> io::Result<()> {
        self.save("remote.json", serde_json::to_vec(&remote)?)
    }
}

fn settings_dir() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("GOBAN_OFFLINE_DIR") {
        return Some(dir.into());
    }
    let home = if cfg!(all(target_arch = "arm", target_os = "linux")) {
        PathBuf::from("/home/root")
    } else {
        env::var_os("HOME")?.into()
    };
    Some(home.join(".goban"))
}
