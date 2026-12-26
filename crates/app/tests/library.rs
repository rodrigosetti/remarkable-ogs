use goban_app::library::{GameId, Library, Summary};
use goban_core::{
    BoardSize, Rules,
    record::{Color, GameRecord, GameResult, Metadata, Move, Player, Setup, Source},
};
use std::{
    collections::BTreeSet,
    env, fs, io,
    os::unix::fs::{PermissionsExt as _, symlink},
    path::PathBuf,
    process::Command,
};
use uuid::Uuid;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let path = env::temp_dir().join(format!("goban-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn library(&self) -> Library {
        Library::in_data_directory(&self.0)
    }

    fn path(&self, id: GameId) -> PathBuf {
        self.0.join("library").join(format!("{id}.sgf"))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn record(date: &str, source: Source) -> GameRecord {
    GameRecord::new(
        Metadata {
            black: Player {
                name: "../../李/Black".into(),
                rank: Some("3d".into()),
            },
            white: Player {
                name: "White".into(),
                rank: None,
            },
            played_date: date.into(),
            source,
            engine_settings: None,
            size: BoardSize::Nine,
            rules: Rules::Chinese,
            komi: 7.5,
            handicap: 0,
            result: GameResult::Resignation {
                winner: Color::White,
            },
        },
        Setup {
            black: BTreeSet::new(),
            white: BTreeSet::new(),
            to_play: Color::Black,
        },
        [Move {
            color: Color::Black,
            point: Some(2),
        }],
    )
    .unwrap()
}

#[test]
fn first_run_and_relaunch_use_private_device_files() {
    const ID_ENV: &str = "GOBAN_LIBRARY_RELAUNCH_ID";
    let game = record("2026-01-01", Source::Offline);
    if let Ok(id) = env::var(ID_ENV) {
        let library = Library::new().unwrap();
        let id = id.parse().unwrap();
        assert_eq!(library.load(id).unwrap(), game);
        assert_eq!(
            library.list().unwrap(),
            [Summary {
                id,
                black: game.metadata().black.clone(),
                white: game.metadata().white.clone(),
                played_date: "2026-01-01".into(),
                source: Source::Offline,
                size: BoardSize::Nine,
                result: GameResult::Resignation {
                    winner: Color::White
                },
            }]
        );
        return;
    }
    let temp = Temp::new();
    let library = temp.library();
    assert_eq!(library.list().unwrap(), []);
    assert!(!temp.0.join("library").exists());
    let id = GameId::for_record(&game);
    library.save(id, &game).unwrap();
    assert_eq!(
        fs::read_to_string(temp.path(id)).unwrap(),
        game.to_sgf().unwrap()
    );
    assert_eq!(
        fs::metadata(temp.path(id)).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(temp.0.join("library"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(fs::read_dir(temp.0.join("library")).unwrap().count(), 1);

    let child = Command::new(env::current_exe().unwrap())
        .args(["--exact", "first_run_and_relaunch_use_private_device_files"])
        .env(ID_ENV, id.to_string())
        .env("GOBAN_OFFLINE_DIR", &temp.0)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
}

#[test]
fn repeat_ogs_save_keeps_review_edits_and_original_sort_order() {
    let temp = Temp::new();
    let library = temp.library();
    let original = record("2026-01-01", Source::Ogs { game_id: 42 });
    let id = GameId::for_record(&original);
    library.save(id, &original).unwrap();
    let recent = record("2026-01-03", Source::Remote);
    let recent_id = GameId::for_record(&recent);
    library.save(recent_id, &recent).unwrap();
    let before = library.list().unwrap();
    assert_eq!(
        before.iter().map(|row| row.id).collect::<Vec<_>>(),
        [recent_id, id]
    );

    let mut edited = library.load(id).unwrap();
    let branch = edited
        .add_review_move(
            edited.played_end(),
            Move {
                color: Color::White,
                point: Some(15),
            },
        )
        .unwrap();
    edited.annotation_mut(branch).unwrap().comment = Some("Review branch".into());
    library
        .begin_update(id, &original)
        .unwrap()
        .publish(&edited)
        .unwrap();

    let reopened = temp.library();
    let retry = record("2026-01-01", Source::Ogs { game_id: 42 });
    let retry_id = GameId::for_record(&retry);
    assert_eq!(retry_id, id);
    reopened.save(retry_id, &retry).unwrap();
    assert_eq!(reopened.load(id).unwrap(), edited);
    assert_eq!(reopened.list().unwrap(), before);
    assert_eq!(
        fs::metadata(temp.path(id)).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn distinct_local_games_with_equal_dates_have_a_stable_tie_break() {
    let temp = Temp::new();
    let library = temp.library();
    let game = record("2026-01-01", Source::Offline);
    let mut ids = [GameId::for_record(&game), GameId::for_record(&game)];
    assert_ne!(ids[0], ids[1]);
    ids.sort_unstable();
    for &id in ids.iter().rev() {
        library.save(id, &game).unwrap();
    }
    let mut edited = library.load(ids[1]).unwrap();
    edited.annotation_mut(GameRecord::ROOT).unwrap().comment = Some("local edit".into());
    library
        .begin_update(ids[1], &game)
        .unwrap()
        .publish(&edited)
        .unwrap();
    library.save(ids[1], &game).unwrap();
    assert_eq!(temp.library().load(ids[0]).unwrap(), game);
    assert_eq!(temp.library().load(ids[1]).unwrap(), edited);
    for library in [library, temp.library()] {
        assert_eq!(
            library
                .list()
                .unwrap()
                .iter()
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            ids
        );
    }
}

#[test]
fn rejects_unsafe_ids_and_does_not_recreate_stale_entries_on_update() {
    let temp = Temp::new();
    let library = temp.library();
    let game = record("2026-01-01", Source::Offline);
    let id = GameId::for_record(&game);
    for input in [
        "",
        "../ogs-42",
        "/tmp/ogs-42",
        "ogs-42.sgf",
        "ogs-042",
        "ogs-+42",
        "ogs-18446744073709551616",
        "local-../outside",
        "ogs-42\0",
    ] {
        assert_eq!(
            input.parse::<GameId>().unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
    assert_eq!(
        library.load(id).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        library.begin_update(id, &game).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        library
            .save("ogs-42".parse().unwrap(), &game)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    library.save(id, &game).unwrap();
    fs::remove_file(temp.path(id)).unwrap();
    let stale = id.to_string().parse().unwrap();
    assert_eq!(
        library.load(stale).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        library.begin_update(stale, &game).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(library.list().unwrap(), []);
}

#[test]
fn bad_files_do_not_hide_valid_games_or_follow_symlinks() {
    let temp = Temp::new();
    let library = temp.library();
    let game = record("2026-01-01", Source::Offline);
    let good = GameId::for_record(&game);
    library.save(good, &game).unwrap();
    let malformed = GameId::for_record(&game);
    fs::write(temp.path(malformed), b"(;FF[4]").unwrap();
    let linked = GameId::for_record(&game);
    let outside = temp.0.join("outside.sgf");
    fs::write(&outside, game.to_sgf().unwrap()).unwrap();
    symlink(&outside, temp.path(linked)).unwrap();
    let mismatched = "ogs-42".parse().unwrap();
    fs::write(temp.path(mismatched), game.to_sgf().unwrap()).unwrap();
    fs::write(temp.0.join("library/.tmpPartial"), game.to_sgf().unwrap()).unwrap();
    assert_eq!(
        library
            .list()
            .unwrap()
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>(),
        [good]
    );
    for id in [malformed, linked, mismatched] {
        assert_eq!(
            library.load(id).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    assert_eq!(
        library.save(malformed, &game).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(temp.path(malformed)).unwrap(), b"(;FF[4]");
}

#[test]
fn concurrent_edit_and_delete_cannot_race_a_checked_update() {
    let temp = Temp::new();
    let writer = temp.library();
    let other = temp.library();
    let game = record("2026-01-01", Source::Offline);
    let id = GameId::for_record(&game);
    writer.save(id, &game).unwrap();
    let update = writer.begin_update(id, &game).unwrap();
    assert_eq!(
        other.begin_update(id, &game).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(
        other.delete(id).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    let mut edited = game.clone();
    edited.annotation_mut(GameRecord::ROOT).unwrap().comment = Some("first review".into());
    update.publish(&edited).unwrap();
    assert_eq!(
        other.begin_update(id, &game).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(other.load(id).unwrap(), edited);
    other
        .begin_update(id, &edited)
        .unwrap()
        .publish(&edited)
        .unwrap();
}

#[test]
fn failed_save_and_edit_leave_no_partial_publication() {
    let temp = Temp::new();
    let library = temp.library();
    let game = record("2026-01-01", Source::Offline);
    let id = GameId::for_record(&game);
    let directory = temp.0.join("library");
    fs::write(&directory, b"obstructed").unwrap();
    assert_eq!(
        library.save(id, &game).unwrap_err().kind(),
        io::ErrorKind::NotADirectory
    );
    assert_eq!(fs::read(&directory).unwrap(), b"obstructed");
    fs::remove_file(&directory).unwrap();
    assert_eq!(library.list().unwrap(), []);
    library.save(id, &game).unwrap();
    let original = fs::read(temp.path(id)).unwrap();
    let wrong_game = record("2026-01-02", Source::Offline);
    assert_eq!(
        library
            .begin_update(id, &game)
            .unwrap()
            .publish(&wrong_game)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );

    let mut unencodable = library.load(id).unwrap();
    unencodable
        .annotation_mut(GameRecord::ROOT)
        .unwrap()
        .comment = Some("bad\0text".into());
    assert_eq!(
        library
            .begin_update(id, &game)
            .unwrap()
            .publish(&unencodable)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(fs::read(temp.path(id)).unwrap(), original);

    let mut edited = game.clone();
    edited.annotation_mut(GameRecord::ROOT).unwrap().comment = Some("valid edit".into());
    let other = GameId::for_record(&game);
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o500)).unwrap();
    let probe = directory.join("permission-probe");
    let denial = fs::write(&probe, []);
    let (failed_edit, failed_save) = if denial.is_err() {
        (
            Some(library.begin_update(id, &game).unwrap().publish(&edited)),
            Some(library.save(other, &game)),
        )
    } else {
        // A privileged runner can bypass mode bits. The storage tests inject a
        // partial write failure independently of the runner's permissions.
        fs::remove_file(probe).unwrap();
        (None, None)
    };
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    if let (Some(edit), Some(save)) = (failed_edit, failed_save) {
        assert_eq!(edit.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(save.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }
    assert_eq!(fs::read(temp.path(id)).unwrap(), original);
    assert_eq!(library.load(id).unwrap(), game);
    assert_eq!(
        library.load(other).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
}
