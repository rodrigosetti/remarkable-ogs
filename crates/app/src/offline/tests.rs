use super::*;
use crate::{
    gtp::{Options, Style},
    session::Session,
};
use goban_core::record::{Color, GameResult, Source};
use goban_ogs::PlayerRank;
use serde_json::json;
use std::{env, fs, path::PathBuf};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};

#[test]
fn remote_setup_rejects_public_or_invalid_destinations_and_cannot_sign_in() {
    let mut session = Session::with_settings(false, Settings::default());
    session.intent(Intent::Remote, 0);
    session.intent(Intent::Login, 0);
    let valid = Options::default();
    for (host, port, options) in [
        ("0.0.0.0", 19190, valid),
        ("203.0.113.1", 19190, valid),
        ("192.168.0.256", 19190, valid),
        ("192.168.0.1", 0, valid),
        ("192.168.0.1", 65536, valid),
        ("192.168.0.1", 19190, Options { rank: -21, ..valid }),
        ("192.168.0.1", 19190, Options { rank: 0, ..valid }),
        ("192.168.0.1", 19190, Options { rank: 10, ..valid }),
        (
            "192.168.0.1",
            19190,
            Options {
                year: 1799,
                ..valid
            },
        ),
        (
            "192.168.0.1",
            19190,
            Options {
                year: 2024,
                ..valid
            },
        ),
        ("192.168.0.1", 19190, Options { color: 3, ..valid }),
    ] {
        session.intent(
            Intent::StartRemote {
                size: BoardSize::Nine,
                host: host.into(),
                port,
                options,
            },
            0,
        );
        let status = session.ui.last().unwrap();
        assert_eq!(status["screen"], "remote");
        assert_eq!(status["busy"], false);
        assert_ne!(status["note"], "");
    }
    session.intent(Intent::Lobby, 0);
    assert_eq!(session.ui.last().unwrap()["screen"], "signin");
    assert!(session.requests.is_empty());
}

#[test]
fn size_intents_default_only_when_omitted() {
    for mut data in [
        json!({"action":"startoffline","level":3,"color":1}),
        json!({"action":"startremote","host":"127.0.0.1","port":19190,"options":Options::default()}),
        json!({"action":"find","rated":true}),
    ] {
        let parse = |data: &Value| {
            serde_json::from_value(data.clone()).map(|action| match action {
                Intent::StartOffline { size, .. }
                | Intent::StartRemote { size, .. }
                | Intent::Find { size, .. } => size.side(),
                _ => unreachable!(),
            })
        };
        assert_eq!(parse(&data).unwrap(), 19);
        for n in [9, 13, 19] {
            data["size"] = json!(n);
            assert_eq!(parse(&data).unwrap(), n);
        }
        for invalid in [json!(0), json!(10), json!(19.5), json!("9"), Value::Null] {
            data["size"] = invalid;
            assert!(parse(&data).is_err());
        }
    }
}

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let path = env::temp_dir().join(format!("goban-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn settings(&self) -> Settings {
        Settings::in_directory(self.0.clone())
    }

    fn write(&self, name: &str, contents: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), contents).unwrap();
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn device_preferences_save_immediately_and_survive_restarts_and_account_changes() {
    let dir = TestDir::new();
    let mut session = Session::with_settings(false, dir.settings());
    session.start(0);
    let initial = session.ui.last().unwrap().clone();
    session.input(json!({"action":"settings"}), 0);
    let status = session.ui.last().unwrap();
    assert_eq!(status["screen"], "settings");
    assert_eq!(status["preferences"], json!({}));
    session.input(json!({"action":"login"}), 0);
    session.input(json!({"action":"offline"}), 0);
    assert_eq!(session.ui.last().unwrap()["screen"], "settings");
    session.input(json!({"action":"backfromsettings"}), 0);
    let returned = session.ui.last().unwrap();
    for key in ["screen", "online", "busy", "user", "saved", "savedName"] {
        assert_eq!(returned[key], initial[key]);
    }
    assert!(session.requests.is_empty());
    assert!(session.game.is_none());

    let set = |s: &mut Session, key: &str, enabled: bool| {
        s.input(
            json!({"action":"setpreference","key":key,"enabled":enabled}),
            0,
        );
    };
    let reopen = || {
        let mut s = Session::with_settings(false, dir.settings());
        s.input(json!({"action":"settings"}), 0);
        s
    };
    set(&mut session, "example", true); // Not writable from the lobby.
    session = reopen();
    assert_eq!(session.ui.last().unwrap()["preferences"], json!({}));
    set(&mut session, "example", true);
    set(&mut session, "another", true);
    drop(session); // No Back or Save required.
    let mut session = reopen();
    assert_eq!(
        session.ui.last().unwrap()["preferences"],
        json!({"example":true,"another":true})
    );
    set(&mut session, "example", false);
    session.input(json!({"action":"backfromsettings"}), 0);

    for (generation, id) in [(1, 7), (2, 8)] {
        session.event(
            goban_ogs::Event::Connected {
                generation,
                id,
                username: format!("Player {id}"),
                rank: PlayerRank::default(),
            },
            0,
        );
    }
    session.event(goban_ogs::Event::LoginRequired(String::new()), 0);
    session.input(json!({"action":"settings"}), 0);
    assert_eq!(
        session.ui.last().unwrap()["preferences"],
        json!({"example":false,"another":true})
    );
    assert_eq!(
        reopen().ui.last().unwrap()["preferences"],
        json!({"example":false,"another":true})
    );
}

#[test]
fn failed_preference_save_keeps_the_displayed_value_and_can_be_retried() {
    let dir = TestDir::new();
    dir.write("preferences.json", r#"{"example":true}"#);
    let mut session = Session::with_settings(false, dir.settings());
    session.input(json!({"action":"settings"}), 0);

    let path = dir.0.join("preferences.json");
    let backup = dir.0.join("saved-preferences");
    fs::rename(&path, &backup).unwrap();
    fs::create_dir(&path).unwrap();
    let toggle = json!({"action":"setpreference","key":"example","enabled":false});
    session.input(toggle.clone(), 0);
    let status = session.ui.last().unwrap();
    assert_eq!(status["note"], "Could not save the setting. Try again.");
    assert_eq!(status["preferences"], json!({"example":true}));

    fs::remove_dir(&path).unwrap();
    fs::rename(backup, path).unwrap();
    session.input(toggle, 0);
    let mut reopened = Session::with_settings(false, dir.settings());
    reopened.input(json!({"action":"settings"}), 0);
    assert_eq!(
        reopened.ui.last().unwrap()["preferences"],
        json!({"example":false})
    );
}

#[test]
fn setup_sizes_are_independent_of_legacy_level_and_address() {
    let dir = TestDir::new();
    let settings = dir.settings();
    dir.write("gnugo-level", "7\n");
    dir.write("remote.json", r#"{"address":"127.0.0.1:8888"}"#);
    let check = |offline, remote, quick| {
        let mut s = Session::with_settings(false, dir.settings());
        s.intent(Intent::Offline, 0);
        let status = s.ui.last().unwrap();
        assert_eq!(status["level"], 7);
        assert_eq!(status["size"], offline);
        s.intent(Intent::Lobby, 0);
        s.intent(Intent::Remote, 0);
        let status = s.ui.last().unwrap();
        assert_eq!(status["host"], "127.0.0.1");
        assert_eq!(status["port"], 8888);
        assert_eq!(status["options"], json!(Options::default()));
        assert_eq!(status["size"], remote);
        s.intent(Intent::Lobby, 0);
        s.event(
            goban_ogs::Event::Connected {
                generation: 1,
                id: 7,
                username: "Player".into(),
                rank: PlayerRank::default(),
            },
            0,
        );
        assert_eq!(s.ui.last().unwrap()["size"], quick);
        s
    };
    check(19, 19, 19);
    settings
        .save_size(BoardMode::GnuGo, BoardSize::Nine)
        .unwrap();
    check(9, 19, 19);
    settings
        .save_size(BoardMode::Remote, BoardSize::Thirteen)
        .unwrap();
    let mut s = check(9, 13, 19);
    s.input(json!({"action":"live"}), 0);
    s.intent(
        Intent::Find {
            rated: true,
            size: BoardSize::Nine,
        },
        0,
    );
    let Some(goban_ogs::Request::Send { frame, .. }) = s.requests.last() else {
        panic!("missing search request")
    };
    assert_eq!(frame[1]["size_speed_options"][0]["size"], "9x9");
    check(9, 13, 9);
    dir.write("gnugo-size", "10");
    check(19, 13, 9);
}

async fn plain_peer(listener: &TcpListener, setup: &[(&str, &str)]) {
    let preamble = [
        ("name", "= GNU Go\n\n"),
        (
            "list_commands",
            "= boardsize\nclear_board\nkomi\nplay\ngenmove\nundo\nfinal_status_list\n\n",
        ),
    ];
    let (socket, _) = listener.accept().await.unwrap();
    let mut peer = BufReader::new(socket);
    for &(command, reply) in preamble.iter().chain(setup) {
        let mut line = String::new();
        peer.read_line(&mut line).await.unwrap();
        assert_eq!(line.trim(), command);
        peer.write_all(reply.as_bytes()).await.unwrap();
    }
}

#[tokio::test]
async fn plain_gtp_size_refusal_keeps_last_successful_settings() {
    let engine = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let limited = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = engine.local_addr().unwrap();
    let limited_port = limited.local_addr().unwrap().port();
    let dir = TestDir::new();
    let legacy = Options {
        color: 0,
        rank: -8,
        year: 1885,
        ..Options::default()
    };
    dir.write(
        "remote.json",
        json!({"address": address, "options": legacy}).to_string(),
    );
    let mut session = Session::with_settings(false, dir.settings());
    session.intent(Intent::Remote, 0);
    let saved = session.ui.last().unwrap();
    assert_eq!(saved["size"], 19);
    assert_eq!(saved["host"], "127.0.0.1");
    assert_eq!(saved["port"], address.port());
    assert_eq!(saved["options"], json!(legacy));

    let options = Options::default();
    let start = |port, size, options| Intent::StartRemote {
        host: "127.0.0.1".into(),
        port: u32::from(port),
        options,
        size,
    };
    let server = async {
        for size in [13, 9] {
            let command = format!("boardsize {size}");
            if size == 9 {
                plain_peer(&limited, &[(&command, "? unacceptable size\n\n")]).await;
            }
            plain_peer(
                &engine,
                &[
                    (&command, "=\n\n"),
                    ("clear_board", "=\n\n"),
                    ("komi 7.5", "=\n\n"),
                ],
            )
            .await;
        }
    };
    let client = async {
        session.intent(start(address.port(), BoardSize::Thirteen, options), 0);
        session.engine_reply().await;
        assert_eq!(session.ui.last().unwrap()["white"], "GNU Go");

        let open_setup = || {
            let mut session = Session::with_settings(false, dir.settings());
            session.intent(Intent::Remote, 0);
            session
        };
        let mut session = open_setup();
        session.intent(
            start(
                limited_port,
                BoardSize::Nine,
                Options {
                    color: 2,
                    ..options
                },
            ),
            0,
        );
        session.engine_reply().await;
        let status = session.ui.last().unwrap();
        assert_eq!(status["screen"], "remote");
        assert_eq!(status["busy"], false);
        assert!(
            status["note"]
                .as_str()
                .unwrap()
                .contains("refused a 9×9 board")
        );
        assert!(!session.ui.iter().any(|frame| frame["kind"] == "board"));

        let restored = open_setup();
        let saved = restored.ui.last().unwrap();
        assert_eq!(saved["size"], 13);
        assert_eq!(saved["port"], address.port());
        assert_eq!(saved["options"], json!(options));

        session.intent(start(address.port(), BoardSize::Nine, options), 0);
        session.engine_reply().await;
        assert_eq!(session.ui.last().unwrap()["screen"], "play");
        assert_eq!(open_setup().ui.last().unwrap()["size"], 9);
    };
    timeout(Duration::from_secs(3), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}

// Close the stream without a reply at a precise point in a GTP exchange.
async fn connection(listener: &TcpListener, size: BoardSize, turns: &[(&str, &str)]) {
    let (socket, _) = listener.accept().await.unwrap();
    let mut peer = BufReader::new(socket);
    let boardsize = format!("boardsize {}", size.side());
    let setup = [
        ("name", "KataGo"),
        (
            "list_commands",
            "play\ngenmove\nundo\nfinal_status_list\nkata-get-models\nkata-set-param\nkata-set-rules",
        ),
        ("kata-set-rules aga", ""),
        ("kata-get-models", r#"[{},{"usesHumanSLProfile":true}]"#),
        ("kata-set-param humanSLProfile rank_3d", ""),
        ("kata-set-param humanSLChosenMoveIgnorePass true", ""),
        ("kata-set-param humanSLChosenMoveProp 1", ""),
        ("kata-set-param chosenMoveTemperatureEarly 0.85", ""),
        ("kata-set-param chosenMoveTemperature 0.7", ""),
        ("kata-set-param allowResignation true", ""),
        ("kata-set-param maxTime 5", ""),
        ("kata-set-param ponderingEnabled true", ""),
        (boardsize.as_str(), ""),
        ("clear_board", ""),
        ("komi 7.5", ""),
    ];
    for &(expected, reply) in setup.iter().chain(turns) {
        let mut line = String::new();
        peer.read_line(&mut line).await.unwrap();
        assert_eq!(line.trim(), expected);
        if reply == "DROP" {
            return;
        }
        peer.write_all(format!("= {reply}\r\n\r\n").as_bytes())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn passes_after_reject_and_undo_start_a_new_pair() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let size = BoardSize::Nine;
    let options = Options {
        opponent: Style::Modern,
        rank: 3,
        ..Options::default()
    };
    let server = connection(
        &listener,
        size,
        &[
            ("play b pass", ""),
            ("genmove w", "pass"),
            ("final_status_list dead", ""),
            ("play b A9", ""),
            ("genmove w", "B9"),
            ("undo", ""),
            ("undo", ""),
            ("play b pass", ""),
            ("genmove w", "pass"),
            ("final_status_list dead", ""),
        ],
    );
    let client = async {
        let dir = TestDir::new();
        let mut s = Session::with_settings(false, dir.settings());
        s.intent(Intent::Remote, 0);
        s.intent(
            serde_json::from_value(json!({
                "action":"startremote", "host":"127.0.0.1", "port":port,
                "options":options, "size":size.side()
            }))
            .unwrap(),
            0,
        );
        s.engine_reply().await;

        s.intent(Intent::Pass, 0);
        s.engine_reply().await;
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["screen"], "scoring");
        assert!(s.finished_record().unwrap().is_none());
        s.intent(Intent::Reject, 0);
        assert!(s.finished_record().unwrap().is_none());

        s.intent(Intent::Play { point: 0 }, 0);
        s.engine_reply().await;
        s.intent(Intent::RequestUndo { number: 4 }, 0);
        s.engine_reply().await;
        let restored = s.ui.last().unwrap();
        assert_eq!(restored["moveNo"], 2);
        assert_eq!(restored["screen"], "play");
        assert_eq!(restored["opponentPassed"], false);

        s.intent(Intent::Pass, 0);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["moveNo"], 4);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["screen"], "scoring");
        s.intent(
            Intent::Accept {
                proposal: String::new(),
            },
            0,
        );
        let record = s.assert_record(GameResult::Points {
            winner: Color::White,
            margin: 7.5,
        });
        assert_eq!(record.played_len(), 4);
        assert!(record.played_moves().all(|mv| mv.point.is_none()));
    };
    timeout(Duration::from_secs(3), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn replay_after_lost_move_and_partial_undo_preserves_turn_and_rank() {
    for (size, right, top, outside) in [
        (BoardSize::Nine, "J1", "A9", "K2"),
        (BoardSize::Thirteen, "N1", "A13", "O2"),
        (BoardSize::Nineteen, "T1", "A19", "U2"),
    ] {
        replay(size, right, top, outside).await;
    }
}

async fn replay_peer(
    listener: TcpListener,
    size: BoardSize,
    right: &str,
    top: &str,
    outside: &str,
) {
    let black = format!("play b {right}");
    let white = format!("play w {top}");
    connection(&listener, size, &[(&black, ""), ("genmove w", "DROP")]).await;
    // An out-of-range file must not wrap into the next row on retry.
    connection(&listener, size, &[(&black, ""), ("genmove w", outside)]).await;
    connection(
        &listener,
        size,
        &[
            (&black, ""),
            ("genmove w", top),
            ("undo", ""),
            ("undo", "DROP"),
        ],
    )
    .await;
    connection(
        &listener,
        size,
        &[
            (&black, ""),
            (&white, ""),
            ("undo", ""),
            ("undo", ""),
            (&black, ""),
            ("genmove w", "pass"),
            ("play b pass", ""),
            ("final_status_list dead", outside),
        ],
    )
    .await;
    // An invalid dead stone must discard the entire reply and trigger recovery.
    connection(
        &listener,
        size,
        &[
            (&black, ""),
            ("play w pass", ""),
            ("play b pass", ""),
            ("final_status_list dead", right),
            ("genmove w", "Resign"),
        ],
    )
    .await;
}

fn assert_remote_record(s: &Session, point: usize) {
    let record = s.assert_record(GameResult::Resignation {
        winner: Color::Black,
    });
    let meta = record.metadata();
    assert_eq!(meta.source, Source::Remote);
    assert_eq!(meta.white.name, "KataGo");
    assert_eq!(meta.white.rank, None);
    assert_eq!(meta.engine_settings.as_deref(), Some("Modern 3d"));
    assert_eq!(
        record.played_moves().map(|mv| mv.point).collect::<Vec<_>>(),
        [Some(point), None, None]
    );
    let sgf = record.to_sgf().unwrap();
    assert!(sgf.contains("GC[Modern 3d]"));
    assert!(!sgf.contains("127.0.0.1") && !sgf.contains("kata-set-param") && !sgf.contains("WR["));
}

async fn replay(size: BoardSize, right: &str, top: &str, outside: &str) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let options = Options {
        opponent: Style::Modern,
        rank: 3,
        ..Options::default()
    };
    let server = replay_peer(listener, size, right, top, outside);
    let client = async {
        let dir = TestDir::new();
        let mut s = Session::with_settings(false, dir.settings());
        s.intent(Intent::Remote, 0);
        s.intent(
            serde_json::from_value(json!({
                "action":"startremote", "host":"127.0.0.1", "port":address.port(),
                "options":options, "size":size.side()
            }))
            .unwrap(),
            0,
        );
        s.engine_reply().await;
        let status = s.ui.last().unwrap();
        assert_eq!(status["white"], "KataGo · Modern 3d");
        assert_eq!(status["opponentPassed"], false);
        let empty =
            json!({"kind":"board","cells":vec![0; size.area()],"size":size.side(),"last":-1});
        assert!(s.ui.contains(&empty));
        let mut restored = Session::with_settings(false, dir.settings());
        restored.intent(Intent::Remote, 0);
        let setup = restored.ui.last().unwrap();
        assert_eq!(setup["size"], size.side());
        assert_eq!(setup["options"], json!(options));
        assert_eq!(setup["port"], address.port());

        let point = size.area() - 1;
        s.ui.clear();
        s.intent(Intent::Play { point: size.area() }, 0);
        assert_eq!(s.ui.last().unwrap()["moveNo"], 0);
        s.intent(Intent::Play { point }, 0);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["busy"], true);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["disconnected"], true);
        assert!(s.finished_record().unwrap().is_none());
        s.intent(Intent::Pass, 0);
        assert_eq!(s.ui.last().unwrap()["moveNo"], 1);
        s.intent(Intent::Reconnect, 0);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["canPlay"], true);
        assert_eq!(s.ui.last().unwrap()["opponentPassed"], false);
        assert!(s.ui.contains(&json!({"kind":"delta","changes":[[0,2]],"last":0})));
        s.intent(Intent::RequestUndo { number: 2 }, 0);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["moveNo"], 2);
        s.engine_reply().await;
        assert!(s.ui.contains(&empty));
        assert_eq!(s.ui.last().unwrap()["moveNo"], 0);
        assert_eq!(s.ui.last().unwrap()["opponentPassed"], false);

        s.intent(Intent::Play { point }, 0);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["opponentPassed"], true);
        s.intent(Intent::Pass, 0);
        assert_eq!(s.ui.last().unwrap()["opponentPassed"], false);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["busy"], true);
        s.engine_reply().await;
        let status = s.ui.last().unwrap();
        assert_eq!(status["screen"], "scoring");
        assert_eq!(status["opponentPassed"], false);
        let score = &status["score"];
        assert_eq!(score["markers"].as_array().unwrap().len(), size.area());
        assert_eq!(score["markers"][point], 3);
        s.intent(Intent::Mark { point: size.area() }, 0);
        assert_eq!(s.ui.last().unwrap()["score"]["markers"][point], 3);
        s.intent(Intent::Mark { point }, 0);
        assert_eq!(s.ui.last().unwrap()["proposal"], "");
        let area = f64::from(u32::try_from(size.area()).unwrap());
        assert_eq!(s.ui.last().unwrap()["score"]["rows"][0]["total"], area);
        s.intent(Intent::Mark { point: 0 }, 0);
        assert_eq!(
            s.ui.last().unwrap()["score"]["rows"][0]["total"],
            area - 1.0
        );
        s.intent(Intent::Reject, 0);
        s.engine_reply().await;
        assert_eq!(s.ui.last().unwrap()["result"], "Black wins · Resignation");
        assert_remote_record(&s, point);
        assert!(s.requests.is_empty());
    };
    timeout(Duration::from_secs(3), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}
