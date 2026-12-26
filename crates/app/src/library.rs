//! Device-local storage for finished Goban records. A game is published as one
//! private SGF; there is no separate index or OGS session state.

use goban_core::{
    BoardSize,
    record::{GameRecord, GameResult, Metadata, Player, Source},
};
use std::{
    fmt, fs, io,
    io::Write as _,
    os::unix::fs::DirBuilderExt as _,
    path::{Path, PathBuf},
    str::FromStr,
};
use uuid::Uuid;

/// Stable library identity. Persist or pass its display string as an opaque value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GameId(Id);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Id {
    Local(Uuid),
    Ogs(u64),
}

impl GameId {
    /// Choose once per finished local game and retain the ID for retries.
    /// OGS games always yield the same ID, even after relaunch.
    #[must_use]
    pub fn for_record(record: &GameRecord) -> Self {
        Self(match record.metadata().source {
            Source::Offline | Source::Remote => Id::Local(Uuid::new_v4()),
            Source::Ogs { game_id } => Id::Ogs(game_id),
        })
    }

    fn matches(self, source: Source) -> bool {
        match (self.0, source) {
            (Id::Local(_), Source::Offline | Source::Remote) => true,
            (Id::Ogs(id), Source::Ogs { game_id }) => id == game_id,
            _ => false,
        }
    }

    fn parse(text: &str) -> Option<Self> {
        if let Some(local) = text.strip_prefix("local-") {
            if local.len() != 32
                || !local
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            {
                return None;
            }
            let uuid = Uuid::try_parse(local).ok()?;
            (uuid.get_version() == Some(uuid::Version::Random)
                && uuid.get_variant() == uuid::Variant::RFC4122)
                .then_some(Self(Id::Local(uuid)))
        } else {
            let ogs = text.strip_prefix("ogs-")?;
            if ogs.starts_with('0') || !ogs.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(Self(Id::Ogs(ogs.parse().ok()?)))
        }
    }
}

impl fmt::Display for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Id::Local(uuid) => write!(f, "local-{}", uuid.simple()),
            Id::Ogs(id) => write!(f, "ogs-{id}"),
        }
    }
}

impl FromStr for GameId {
    type Err = io::Error;

    fn from_str(text: &str) -> io::Result<Self> {
        Self::parse(text)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid game ID"))
    }
}

#[derive(Debug, PartialEq)]
pub struct Summary {
    pub id: GameId,
    pub black: Player,
    pub white: Player,
    pub played_date: String,
    pub source: Source,
    pub size: BoardSize,
    pub result: GameResult,
}

pub struct Library {
    directory: PathBuf,
}

impl Library {
    /// Locate the library without touching the filesystem or any OGS data.
    ///
    /// # Errors
    /// Returns `NotFound` if the device data location is unavailable.
    pub fn new() -> io::Result<Self> {
        let data = crate::device_data_directory().ok_or(io::ErrorKind::NotFound)?;
        Ok(Self::in_data_directory(&data))
    }

    #[must_use]
    pub fn in_data_directory(data: &Path) -> Self {
        Self {
            directory: data.join("library"),
        }
    }

    /// Save a new game. Retrying the same ID keeps the saved SGF, including
    /// review edits. Only [`ReviewUpdate::publish`] replaces a record.
    ///
    /// # Errors
    /// Returns an error for an ID/source mismatch, a damaged existing file, an
    /// unencodable record, or a filesystem failure.
    pub fn save(&self, id: GameId, record: &GameRecord) -> io::Result<()> {
        if !id.matches(record.metadata().source) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Game ID does not match the source",
            ));
        }
        match self.load(id) {
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        let sgf = encode(record)?;
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&self.directory)?;
        self.require_directory()?;
        match goban_storage::create(&self.path(id), |file| file.write_all(sgf.as_bytes())) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => self.load(id).map(drop),
            result => result,
        }
    }

    /// Reopen the saved SGF by ID.
    ///
    /// # Errors
    /// Returns `NotFound` for a missing game, `InvalidData` for a damaged or
    /// mismatched file, or the filesystem error on read failure.
    pub fn load(&self, id: GameId) -> io::Result<GameRecord> {
        self.require_directory()?;
        load_file(id, &self.path(id))
    }

    /// Delete the local SGF, including any review data embedded in it.
    ///
    /// # Errors
    /// Returns an error if the path no longer holds this game's SGF or removal fails.
    pub fn delete(&self, id: GameId) -> io::Result<()> {
        let _lock = self.lock_directory()?;
        let path = self.path(id);
        load_file(id, &path)?;
        fs::remove_file(path)
    }

    // The SGF inode changes on replacement. Lock the stable parent instead,
    // without blocking the UI if another process is already publishing.
    fn lock_directory(&self) -> io::Result<fs::File> {
        self.require_directory()?;
        let directory = fs::File::open(&self.directory)?;
        directory.try_lock()?;
        Ok(directory)
    }

    /// Check the complete tree against the review's base before editing.
    ///
    /// # Errors
    /// Returns `AlreadyExists` for a newer version, `WouldBlock` for a busy
    /// library, or the filesystem error if the game cannot be read or locked.
    pub fn begin_update(&self, id: GameId, base: &GameRecord) -> io::Result<ReviewUpdate> {
        let lock = self.lock_directory()?;
        let path = self.path(id);
        let original = load_file(id, &path)?;
        if &original != base {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Saved game changed during review",
            ));
        }
        Ok(ReviewUpdate {
            _lock: lock,
            path,
            original,
        })
    }

    /// List games by descending played date, breaking ties by ID. Ignore
    /// unreadable and malformed individual files; direct loads report their errors.
    ///
    /// # Errors
    /// Returns an error if the library directory cannot be read. A missing
    /// directory on first run is an empty library.
    pub fn list(&self) -> io::Result<Vec<Summary>> {
        let entries = match self
            .require_directory()
            .and_then(|()| fs::read_dir(&self.directory))
        {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut summaries: Vec<_> = entries
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name();
                let id = GameId::parse(name.to_str()?.strip_suffix(".sgf")?)?;
                let Metadata {
                    black,
                    white,
                    played_date,
                    source,
                    size,
                    result,
                    ..
                } = load_file(id, &entry.path()).ok()?.into_metadata();
                Some(Summary {
                    id,
                    black,
                    white,
                    played_date,
                    source,
                    size,
                    result,
                })
            })
            .collect();
        summaries.sort_unstable_by(|a, b| {
            b.played_date
                .cmp(&a.played_date)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(summaries)
    }

    fn require_directory(&self) -> io::Result<()> {
        if fs::symlink_metadata(&self.directory)?.is_dir() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "Invalid game library directory",
            ))
        }
    }

    fn path(&self, id: GameId) -> PathBuf {
        self.directory.join(format!("{id}.sgf"))
    }
}

/// A checked edit holds the library lock until publication or cancellation.
#[derive(Debug)]
pub struct ReviewUpdate {
    _lock: fs::File,
    path: PathBuf,
    original: GameRecord,
}

impl ReviewUpdate {
    /// Atomically publish review edits, keeping the game's browse position stable.
    ///
    /// # Errors
    /// Rejects changes to metadata, setup or played moves, encoding errors and
    /// filesystem failures.
    pub fn publish(self, edited: &GameRecord) -> io::Result<()> {
        let sgf = encode(edited)?;
        let normalized = GameRecord::from_sgf(sgf.as_bytes())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        if self.original.metadata() != normalized.metadata()
            || self.original.setup() != edited.setup()
            || !self.original.played_moves().eq(edited.played_moves())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Review edits cannot change the played game",
            ));
        }
        goban_storage::replace(&self.path, |file| file.write_all(sgf.as_bytes()))
    }
}

fn encode(record: &GameRecord) -> io::Result<String> {
    record
        .to_sgf()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

fn load_file(id: GameId, path: &Path) -> io::Result<GameRecord> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Not a regular SGF file",
        ));
    }
    let record = GameRecord::from_sgf(&fs::read(path)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if !id.matches(record.metadata().source) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Saved game does not match its ID",
        ));
    }
    Ok(record)
}
