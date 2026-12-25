use crate::{
    game::{FIXTURE, Game, Phase},
    session::{Intent, Session},
    settings::Settings,
};
use futures_util::{SinkExt, StreamExt};
use goban_core::{BoardSize, Speed};
use goban_ogs::{Event, PlayerRank, Request};
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::mpsc,
    time::{Duration, timeout},
};
use tokio_tungstenite::{accept_async, connect_async, tungstenite::Message};

fn connected(generation: u64) -> Event {
    Event::Connected {
        generation,
        id: 7,
        username: "Player".into(),
        rank: PlayerRank::default(),
    }
}
fn data() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}
fn event(generation: u64, frame: Value) -> Event {
    Event::Frame { generation, frame }
}
fn sync(s: &mut Session, generation: u64, d: Value) {
    let frame = Value::Array(vec!["game/42/gamedata".into(), d]);
    s.event(event(generation, frame), 0);
}
fn live(s: &mut Session) {
    s.input(json!({"action":"live"}), 0);
    assert_eq!(s.ui.last().unwrap()["screen"], "live");
}

fn resume(s: &mut Session, d: &Value) {
    let mut entry = d.clone();
    entry["id"] = json!(42);
    s.event(event(1, json!(["active_game", entry])), 0);
    live(s);
    let status = s.ui.last().unwrap();
    let row = &status["roster"]["rows"][0];
    assert_eq!(row["width"], d["width"]);
    assert_eq!(row["canOpen"], true);
    assert_eq!(status["size"], 19);
    s.input(json!({"action":"open","id":row["id"]}), 0);
}
fn game() -> Session {
    let mut s = Session::new(false);
    s.event(connected(1), 0);
    resume(&mut s, &data());
    sync(&mut s, 1, data());
    s.requests.clear();
    s
}
mod roster;

fn on_connection(s: &mut Session) -> Value {
    let Some(Request::Overview { generation, .. }) = s.requests.pop() else {
        panic!("expected background overview after recovery")
    };
    assert!(
        matches!(s.requests.as_slice(), [Request::Send { generation: g, .. }] if *g == generation)
    );
    outbound(s)
}

fn outbound(s: &mut Session) -> Value {
    assert_eq!(s.requests.len(), 1);
    let Some(Request::Send { frame, .. }) = s.requests.pop() else {
        panic!("expected command")
    };
    frame
}

#[test]
fn offline_setup_cannot_queue_sign_in_or_take_over_a_live_game() {
    let mut s = Session::new(false);
    s.intent(Intent::Offline, 0);
    for action in [
        Intent::Login,
        Intent::Find {
            rated: true,
            size: BoardSize::Nine,
        },
        Intent::Open { id: 42 },
        Intent::Play { point: 3 },
        Intent::Pass,
        Intent::Resign { confirmed: true },
    ] {
        s.intent(action, 0);
        assert!(s.requests.is_empty());
        assert_eq!(s.ui.last().unwrap()["screen"], "offline");
    }
    for (level, color) in [(11, 1), (0, 0), (10, 3)] {
        s.intent(
            Intent::StartOffline {
                level,
                color,
                size: BoardSize::Nine,
            },
            0,
        );
        let status = s.ui.last().unwrap();
        assert_eq!(status["busy"], false);
        assert_ne!(status["note"].as_str().unwrap(), "");
    }
    s.intent(Intent::Lobby, 0);
    s.intent(Intent::Login, 0);
    s.intent(Intent::Offline, 0);
    assert_eq!(s.ui.last().unwrap()["screen"], "signin");
    assert!(matches!(s.requests.as_slice(), [Request::Login]));

    let mut s = game();
    s.intent(Intent::Offline, 0);
    s.intent(
        Intent::StartOffline {
            level: 3,
            color: 2,
            size: BoardSize::Thirteen,
        },
        0,
    );
    assert_eq!(s.ui.last().unwrap()["screen"], "play");
    s.intent(Intent::Play { point: 79 }, 0);
    assert_eq!(outbound(&mut s)[1], json!({"game_id":42,"move":"de"}));
}

#[test]
fn home_returns_to_engine_choices_even_during_reconnect() {
    for reconnecting in [false, true] {
        let mut s = Session::with_settings(false, Settings::default());
        s.event(connected(1), 0);
        s.event(
            event(1, json!(["active_game", {"id":42,"width":9,"height":9}])),
            0,
        );
        s.requests.clear();
        if reconnecting {
            s.event(Event::Disconnected, 1);
        }
        s.intent(Intent::Home, 2);
        let status = s.ui.last().unwrap();
        assert_eq!(status["screen"], "signin");
        assert!(status.get("roster").is_none());
        assert_eq!(status["user"], "");
        s.event(connected(2), 3);
        s.intent(Intent::Login, 4);
        assert!(matches!(s.requests.as_slice(), [Request::Logout]));
        s.intent(Intent::Offline, 5);
        s.event(Event::LoginRequired(String::new()), 6);
        assert_eq!(s.ui.last().unwrap()["screen"], "offline");
        s.intent(Intent::Lobby, 7);
        s.intent(Intent::Remote, 8);
        assert_eq!(s.ui.last().unwrap()["screen"], "remote");
        s.intent(Intent::Lobby, 9);
        s.intent(Intent::Login, 10);
        assert!(matches!(
            s.requests.as_slice(),
            [Request::Logout, Request::Login]
        ));
        s.requests.clear();
        s.event(connected(3), 11);
        assert_eq!(s.ui.last().unwrap()["screen"], "lobby");
        assert_eq!(on_connection(&mut s)[0], "automatch/list");
    }
}

#[test]
fn home_cannot_abandon_an_open_or_game() {
    let mut s = Session::new(false);
    s.event(connected(1), 0);
    resume(&mut s, &data());
    s.requests.clear();
    s.intent(Intent::Home, 2);
    assert_eq!(s.ui.last().unwrap()["busy"], true);
    s.event(Event::Disconnected, 3);
    assert_eq!(s.ui.last().unwrap()["busy"], true);
    s.event(connected(2), 4);
    sync(&mut s, 2, data());
    s.requests.clear();
    s.intent(Intent::Home, 5);
    assert_eq!(s.ui.last().unwrap()["screen"], "play");
    assert!(s.requests.is_empty());
}

#[test]
fn server_dimensions_drive_snapshots_moves_and_score_maps() {
    for (n, corner) in [(9, "ii"), (13, "mm"), (19, "ss")] {
        let mut s = Session::with_settings(false, Settings::default());
        s.event(connected(1), 0);
        let mut d = data();
        d["width"] = json!(n);
        d["height"] = json!(n);
        d["moves"] = json!([]);
        d["handicap"] = json!(2);
        d["free_handicap_placement"] = json!(true);
        resume(&mut s, &d);
        sync(&mut s, 1, d.clone());
        let board = s.ui.iter().find(|m| m["kind"] == "board").unwrap();
        let area = n * n;
        assert_eq!(board["size"], n);
        assert_eq!(board["cells"], json!(vec![0; area]));
        s.requests.clear();
        s.intent(Intent::Play { point: area }, 0);
        assert!(s.requests.is_empty());
        s.intent(Intent::Play { point: area - 1 }, 0);
        assert_eq!(outbound(&mut s)[1]["move"], corner);
        s.event(
            event(1, json!(["game/42/move", {"move_number":1,"move":corner}])),
            1,
        );
        let delta = s.ui.iter().find(|m| m["kind"] == "delta").unwrap();
        assert_eq!(delta["changes"], json!([[area - 1, 1]]));
        assert_eq!(delta["last"], area - 1);
        assert_eq!(s.ui.last().unwrap()["handicapLeft"], 1);
        s.intent(Intent::Pass, 1);
        assert!(s.requests.is_empty());
        s.intent(Intent::Play { point: 0 }, 1);
        assert_eq!(outbound(&mut s)[1]["move"], "aa");
        s.event(Event::Disconnected, 2);
        s.event(connected(2), 3);
        assert_eq!(on_connection(&mut s)[0], "game/connect");
        d["moves"] = json!([corner, "aa"]);
        d["clock"]["current_player"] = json!(9);
        sync(&mut s, 2, d.clone());
        assert_eq!(s.ui.last().unwrap()["handicapLeft"], 0);
        assert_eq!(s.ui.last().unwrap()["turn"], 2);
        assert_eq!(s.game.as_ref().unwrap().board.cells()[area - 1], 1);
        s.requests.clear();
        s.event(
            event(2, json!(["game/42/move", {"move_number":3,"move":"bb"}])),
            4,
        );
        s.event(event(2, json!(["game/42/undo_accepted", 3])), 5);
        assert_eq!(outbound(&mut s)[0], "game/connect");
        sync(&mut s, 2, d);
        assert_eq!(s.game.as_ref().unwrap().board.cells()[n + 1], 0);
        assert_eq!(s.ui.last().unwrap()["moveNo"], 2);
        s.requests.clear();
        s.event(event(2, json!(["game/42/phase", "stone removal"])), 6);
        s.intent(Intent::Mark { point: area }, 2);
        assert!(s.requests.is_empty());
        s.intent(Intent::Mark { point: area - 1 }, 2);
        assert_eq!(outbound(&mut s)[1]["stones"], corner);
        s.event(
            event(2, json!(["game/42/removed_stones",{"all_removed":corner}])),
            7,
        );
        let markers = &s.ui.last().unwrap()["score"]["markers"];
        assert_eq!(markers.as_array().unwrap().len(), area);
        assert_eq!(markers[area - 1], 3);
        s.event(
            event(
                2,
                json!(["game/42/removed_stones_accepted", {
                    "phase":"finished","winner":9,"outcome":"1.5 points"
                }]),
            ),
            8,
        );
        assert_eq!(s.ui.last().unwrap()["result"], "White wins · 1.5 points");
        s.intent(Intent::Lobby, 9);
        assert_eq!(s.ui.last().unwrap()["size"], 19);
    }
}

#[test]
fn discovery_and_open_reject_ineligible_games() {
    for patch in [
        json!({"width": 9, "height": 13}),
        json!({"width": 11, "height": 11}),
        json!({"width": 4_294_967_305_u64, "height": 9}),
        json!({"bot_game":true}),
        json!({"rengo":true}),
        json!({"time_per_move":3600,"time_control":{"speed":"correspondence"}}),
        json!({"players":{"black":{"id":7},"white":{"id":9,"bot":true}}}),
        json!({"players":{"black":{"id":8},"white":{"id":9}}}),
        json!({"time_control":{"speed":"rapid"}}),
        json!({"time_control":{"speed":"blitz","system":"fischer"}}),
        json!({"time_control":{"speed":"correspondence","system":"none"}}),
        json!({"time_control":{"speed":"live","system":"none"}}),
        json!({"time_control":{"speed":"live","system":"canadian"}}),
        json!({"time_control":{"speed":"live","system":"absolute","total_time":600}}),
        json!({"rules":"nz"}),
    ] {
        let mut d = data();
        d["id"] = json!(42);
        d["width"] = json!(9);
        d["height"] = json!(9);
        d["moves"] = json!([]);
        d.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let mut s = Session::with_settings(false, Settings::default());
        s.event(connected(1), 0);
        s.requests.clear();
        s.event(event(1, json!(["active_game", d])), 0);
        live(&mut s);
        assert_eq!(s.ui.last().unwrap()["roster"]["liveCount"], 0, "{patch}");
        s.input(json!({"action":"open","id":42}), 0);
        assert!(s.requests.is_empty());

        // The same restrictions apply if discovery looked valid but the
        // subscribed position differs from the selected row.
        let mut valid = data();
        valid["width"] = json!(9);
        valid["height"] = json!(9);
        valid["moves"] = json!([]);
        valid["rengo"] = json!(false);
        valid["bot_game"] = json!(false);
        valid["players"]["white"]["bot"] = json!(false);
        resume(&mut s, &valid);
        assert_eq!(outbound(&mut s)[0], "game/connect");
        sync(&mut s, 1, d);
        assert_eq!(s.ui.last().unwrap()["screen"], "live", "{patch}");
        assert!(s.game.is_none());
    }
}

#[test]
fn automatch_cannot_open_non_live_positions() {
    for speed in ["blitz", "rapid", "correspondence", "unknown"] {
        let mut s = Session::with_settings(false, Settings::default());
        s.event(connected(1), 0);
        s.requests.clear();
        live(&mut s);
        s.intent(
            Intent::Find {
                rated: true,
                size: BoardSize::Nine,
            },
            0,
        );
        let find = outbound(&mut s);
        let start = json!({"uuid":find[1]["uuid"],"game_id":42});
        s.event(event(1, json!(["automatch/start", start])), 0);
        assert_eq!(outbound(&mut s)[0], "game/connect");
        let mut d = data();
        d["time_control"]["speed"] = json!(speed);
        sync(&mut s, 1, d);
        let status = s.ui.last().unwrap();
        assert_eq!(status["screen"], "live");
        assert_eq!(status["canPlay"], false);
        assert_eq!(status["size"], 9);
        assert!(!s.ui.iter().any(|m| m["kind"] == "board"));
    }
}

mod correspondence;
mod navigation;
mod records;

#[test]
fn resume_chinese_fischer_with_five_free_placements() {
    let mut d = data();
    d["rules"] = json!("chinese");
    d["allow_superko"] = json!(false);
    d["superko_algorithm"] = json!("csk");
    d["free_handicap_placement"] = json!(true);
    d["handicap"] = json!(5);
    d["komi"] = json!(0.5);
    d["time_control"] = json!({"system":"fischer","speed":"live","initial_time":14400,"max_time":14400,"time_increment":10});
    d["clock"]["black_time"] = json!({"thinking_time":14399.8585,"skip_bonus":false});
    d["clock"]["white_time"] = json!({"thinking_time":14400,"skip_bonus":false});
    d["moves"] = json!([[3, 3], [15, 15], [3, 15], [15, 3]]);
    let mut s = Session::new(false);
    s.event(connected(1), 0);
    resume(&mut s, &d);
    sync(&mut s, 1, d.clone());
    assert_eq!(s.ui.last().unwrap()["handicapLeft"], 1);
    s.requests.clear();
    s.intent(Intent::Pass, 0);
    assert!(s.requests.is_empty());
    d["moves"] = json!([
        [3, 3],
        [15, 15],
        [3, 15],
        [15, 3],
        [9, 9],
        [5, 5],
        [7, 7],
        [10, 10]
    ]);
    sync(&mut s, 1, d);
    let status = s.ui.last().unwrap();
    assert_eq!(status["screen"], "play");
    assert_eq!(status["handicapLeft"], 0);
    assert_eq!(status["moveNo"], 8);
    assert_eq!(status["canPlay"], true);
    let terms = status["terms"].as_str().unwrap();
    for term in [
        "Unrated",
        "Chinese",
        "Fischer 4h + 10s (max 4h)",
        "H5",
        "Komi 0.5",
    ] {
        assert!(terms.contains(term), "{terms}");
    }
    let board = &s.game.as_ref().unwrap().board;
    for p in [60, 300, 288, 72, 180, 140] {
        assert_eq!(board.cells()[p], 1);
    }
    assert_eq!(board.cells()[100], 2);
    assert_eq!(board.cells()[200], 2);
}

#[test]
fn explicit_rating_and_cancel() {
    let mut s = Session::with_settings(false, Settings::default());
    s.event(connected(1), 0);
    s.requests.clear();
    s.input(json!({"action":"find","rated":true,"size":9}), 0);
    live(&mut s);
    s.intent(
        Intent::Find {
            rated: false,
            size: BoardSize::Nine,
        },
        0,
    );
    assert!(s.requests.is_empty());
    s.intent(
        serde_json::from_value(json!({"action":"find","rated":true})).unwrap(),
        0,
    );
    let request = outbound(&mut s);
    assert_eq!(request[0], "automatch/find_match");
    assert_eq!(
        request[1]["size_speed_options"],
        json!([
            {"size":"19x19","speed":"live","system":"fischer"},
            {"size":"19x19","speed":"live","system":"byoyomi"}
        ])
    );
    assert_eq!(
        request[1]["rules"],
        json!({"condition":"preferred","value":"aga"})
    );
    assert_eq!(request[1]["lower_rank_diff"], 3);
    assert_eq!(request[1]["upper_rank_diff"], 3);
    assert_eq!(
        request[1]["handicap"],
        json!({"condition":"required","value":"disabled"})
    );
    s.intent(Intent::Home, 0);
    assert_eq!(s.ui.last().unwrap()["screen"], "queue");
    assert!(s.requests.is_empty());
    s.intent(Intent::Cancel, 0);
    let cancel = outbound(&mut s);
    assert_eq!(cancel[0], "automatch/cancel");
    assert_eq!(cancel[1]["uuid"], request[1]["uuid"]);
    s.event(event(1, json!(["automatch/cancel", cancel[1]])), 0);
    assert_eq!(s.ui.last().unwrap()["screen"], "lobby");
}

#[test]
fn reconnect_lists_live_searches_without_changing_the_confirmed_size() {
    for (size, other) in [(9, 13), (13, 19), (19, 9)] {
        let mut s = Session::with_settings(false, Settings::default());
        s.event(connected(1), 0);
        assert_eq!(on_connection(&mut s)[0], "automatch/list");
        live(&mut s);
        s.intent(
            serde_json::from_value(json!({"action":"find","rated":true,"size":size})).unwrap(),
            0,
        );
        let find = outbound(&mut s);
        let wire = format!("{size}x{size}");
        assert_eq!(
            find[1]["size_speed_options"],
            json!([
                {"size":wire,"speed":"live","system":"fischer"},
                {"size":wire,"speed":"live","system":"byoyomi"}
            ])
        );
        assert_eq!(s.ui.last().unwrap()["searchSizes"], json!([size]));
        s.event(event(1, json!(["automatch/entry", find[1]])), 1);
        s.event(Event::Disconnected, 2);
        s.intent(Intent::Cancel, 2);
        s.event(connected(2), 3);
        assert_eq!(on_connection(&mut s)[0], "automatch/list");
        s.event(event(1, json!(["automatch/entry", find[1]])), 3);
        assert_eq!(s.ui.last().unwrap()["screen"], "live");
        let other_wire = format!("{other}x{other}");
        let entry = json!({"uuid":"existing","size_speed_options":[
            {"size":other_wire,"speed":"live","system":"byoyomi"},
            {"size":other_wire,"speed":"live","system":"fischer"},
            {"size":wire,"speed":"rapid","system":"fischer"}
        ]});
        s.event(event(2, json!(["automatch/entry", entry])), 4);
        s.event(event(2, json!(["automatch/cancel", find[1]])), 4);
        s.event(
            event(2, json!(["automatch/start",{"uuid":"other","game_id":9}])),
            4,
        );
        assert_eq!(s.ui.last().unwrap()["searchSizes"], json!([other]));
        s.intent(Intent::Cancel, 5);
        s.event(event(2, json!(["automatch/entry", entry])), 5);
        s.intent(Intent::Cancel, 5);
        let cancel = outbound(&mut s);
        assert_eq!(cancel[1], json!({"uuid":"existing"}));
        s.event(event(2, json!(["automatch/cancel", cancel[1]])), 6);
        assert_eq!(s.ui.last().unwrap()["screen"], "lobby");
        assert_eq!(s.ui.last().unwrap()["size"], size);
        assert!(s.requests.is_empty());
    }
}

fn fischer(d: &mut Value, seconds: u64) {
    d["time_control"] = json!({
        "system":"fischer", "speed":"live", "initial_time":seconds,
        "time_increment":10, "max_time":3600
    });
    for side in ["black_time", "white_time"] {
        d["clock"][side] = json!({"thinking_time":seconds});
    }
}

#[test]
fn board_terms_use_starting_values_not_remaining_banks() {
    for (speed, mut tc, label) in [
        (
            Speed::Live,
            json!({"speed":"live","system":"byoyomi","main_time":0,"periods":3,"period_time":30}),
            "0s + 3 × 30s",
        ),
        (
            Speed::Live,
            json!({"speed":"live","system":"fischer","initial_time":2400,"time_increment":10,"max_time":3600}),
            "Fischer 40m + 10s (max 1h)",
        ),
        (
            Speed::Correspondence,
            json!({"system":"simple","per_move":86400}),
            "1d per move",
        ),
        (
            Speed::Correspondence,
            json!({"system":"absolute","total_time":604_800}),
            "Absolute 7d",
        ),
        (
            Speed::Correspondence,
            json!({"system":"canadian","main_time":86400,"stones_per_period":5,"period_time":3600}),
            "Canadian 1d + 5 stones / 1h",
        ),
        (Speed::Correspondence, json!({"system":"none"}), "Untimed"),
    ] {
        if speed == Speed::Correspondence {
            tc["speed"] = json!("correspondence");
        }
        let mut d = data();
        d["time_control"] = tc;
        for side in ["black_time", "white_time"] {
            d["clock"][side] = json!({
                "thinking_time":65, "periods":2, "moves_left":1, "block_time":90
            });
        }
        let mut g = Game::new(&d, 7, speed, 0, 0).unwrap();
        let terms = format!("Unrated  /  Japanese  /  {label}  /  H0  /  Komi 6.5");
        assert_eq!(g.terms, terms);

        d["clock"]["black_time"]["thinking_time"] = json!(40);
        g.update_clock(&d["clock"], 0, 0).unwrap();
        let expected = if label == "Untimed" {
            "Untimed"
        } else {
            "00:40"
        };
        assert_eq!(g.clock.as_ref().unwrap().display(1, 0).text, expected);
        assert_eq!(g.terms, terms);
    }
}

#[test]
fn custom_fischer_keeps_forty_minutes_and_adds_ten_seconds() {
    let mut s = Session::new(false);
    s.event(connected(1), 0);
    s.event(
        Event::Time {
            generation: 1,
            server_ms: 0,
        },
        0,
    );
    let mut d = data();
    fischer(&mut d, 2400);
    resume(&mut s, &d);
    sync(&mut s, 1, d);
    let g = s.game.as_ref().unwrap();
    assert!(g.terms.contains("Fischer 40m + 10s"));
    assert_eq!(g.clock.as_ref().unwrap().display(1, 0).text, "40:00");
    let played = json!(["game/42/move",{"move_number":41,"move":[3,4]}]);
    s.event(event(1, played), 15_000);
    let clock = s.game.as_ref().unwrap().clock.as_ref().unwrap();
    assert_eq!(clock.display(1, 15_000).text, "39:55");
    assert_eq!(clock.display(2, 15_000).text, "40:00");
}

#[test]
fn rated_search_plays_negotiated_rules_and_clocks_without_requeueing() {
    for (rules, algorithm, name, komi, use_fischer) in [
        ("aga", "ssk", "AGA", 7.5, true),
        ("japanese", "noresult", "Japanese", 6.5, true),
        ("japanese", "noresult", "Japanese", 6.5, false),
        ("chinese", "csk", "Chinese", 7.5, false),
    ] {
        let mut s = Session::with_settings(false, Settings::default());
        s.event(connected(1), 0);
        s.requests.clear();
        live(&mut s);
        s.intent(
            Intent::Find {
                rated: true,
                size: BoardSize::Nineteen,
            },
            0,
        );
        let request = outbound(&mut s);
        let start = json!({"uuid":request[1]["uuid"],"game_id":42});
        s.event(event(1, json!(["automatch/start", start])), 0);
        assert_eq!(outbound(&mut s)[0], "game/connect");
        let mut d = data();
        d["ranked"] = json!(true);
        d["rules"] = json!(rules);
        d["allow_superko"] = json!(rules == "japanese");
        d["superko_algorithm"] = json!(algorithm);
        d["komi"] = json!(komi);
        if use_fischer {
            fischer(&mut d, 600);
        }
        sync(&mut s, 1, d);
        let status = s.ui.last().unwrap();
        let terms = status["terms"].as_str().unwrap();
        assert!(terms.contains(name) && terms.contains(&format!("Komi {komi}")));
        let clock = s
            .game
            .as_ref()
            .unwrap()
            .clock
            .as_ref()
            .unwrap()
            .display(2, 0);
        if use_fischer {
            assert!(terms.contains("Fischer 10m + 10s (max 1h)"));
            assert_eq!(clock.text, "10:00");
        } else {
            assert_eq!(clock.periods, 5);
        }
        assert_eq!(status["canPlay"], true);
        assert!(matches!(
            s.requests.as_slice(),
            [Request::Game {
                generation: 1,
                id: Some(42)
            }]
        ));
        s.requests.clear();
        s.intent(Intent::Play { point: 79 }, 0);
        assert_eq!(outbound(&mut s)[1], json!({"game_id":42,"move":"de"}));
    }
}

#[test]
fn rejected_duplicate_and_gapped_moves() {
    let mut s = game();
    s.intent(Intent::Resign { confirmed: false }, 0);
    assert!(s.requests.is_empty());
    s.intent(Intent::Play { point: 79 }, 0);
    s.intent(Intent::Pass, 0);
    let request = outbound(&mut s);
    assert_eq!(request[1], json!({"game_id":42,"move":"de"}));
    s.event(
        event(1, json!([request[2],null,{"code":"invalid_move"}])),
        1,
    );
    assert_eq!(s.game.as_ref().unwrap().board.cells()[60], 2);
    s.intent(Intent::Play { point: 79 }, 2);
    let request = outbound(&mut s);
    let played = json!(["game/42/move",{"move_number":41,"move":[3,4,100]}]);
    s.event(event(1, played.clone()), 3);
    s.event(event(1, played), 4);
    s.event(event(1, json!([request[2],null,{"code":"late"}])), 5);
    let board = &s.game.as_ref().unwrap().board;
    assert_eq!(board.history().len(), 41);
    assert_eq!(board.cells()[60], 0);
    s.event(
        event(1, json!(["game/42/move",{"move_number":43,"move":[0,0]}])),
        6,
    );
    assert!(!s.online());
    assert!(matches!(s.requests.as_slice(), [Request::Reconnect(1)]));
}

#[test]
fn opponent_pass_follows_live_moves_and_restored_history() {
    let mut s = Session::new(false);
    s.event(connected(1), 0);
    let mut opening = data();
    opening["moves"] = json!([]);
    resume(&mut s, &opening);
    sync(&mut s, 1, opening.clone());
    s.requests.clear();

    let has_notice = |s: &Session| s.ui.last().unwrap()["opponentPassed"].as_bool().unwrap();
    let play = |s: &mut Session, generation, n, point: Value| {
        s.event(
            event(
                generation,
                json!(["game/42/move", {"move_number":n,"move":point}]),
            ),
            n,
        );
    };

    assert!(!has_notice(&s));
    s.intent(Intent::Pass, 0);
    assert_eq!(outbound(&mut s)[1]["move"], "..");
    play(&mut s, 1, 1, json!([-1, -1]));
    assert!(!has_notice(&s)); // My pass.
    play(&mut s, 1, 2, json!("aa"));
    assert!(!has_notice(&s)); // Opponent stone.
    play(&mut s, 1, 3, json!("bb"));
    play(&mut s, 1, 4, json!([-1, -1]));
    assert!(has_notice(&s));

    s.intent(Intent::Play { point: 40 }, 5);
    assert_eq!(outbound(&mut s)[1]["move"], "cc");
    play(&mut s, 1, 5, json!("cc"));
    assert!(!has_notice(&s));

    let mut restored = opening.clone();
    restored["moves"] = json!(["..", "aa", "bb", ".."]);
    s.event(event(1, json!(["game/42/undo_accepted", 5])), 6);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    sync(&mut s, 1, restored.clone());
    assert!(has_notice(&s));
    s.requests.clear();
    s.event(Event::Disconnected, 7);
    s.event(connected(2), 8);
    assert_eq!(on_connection(&mut s)[0], "game/connect");
    sync(&mut s, 2, restored);
    assert!(has_notice(&s));
    s.requests.clear();

    s.intent(Intent::Pass, 9);
    assert_eq!(outbound(&mut s)[1]["move"], "..");
    play(&mut s, 2, 5, json!([-1, -1]));
    assert!(!has_notice(&s));
    s.event(event(2, json!(["game/42/phase", "stone removal"])), 10);
    assert_eq!(s.ui.last().unwrap()["screen"], "scoring");
    assert!(!has_notice(&s));

    opening["initial_player"] = json!("white");
    opening["moves"] = json!([".."]);
    s.event(Event::Disconnected, 11);
    s.event(connected(3), 12);
    sync(&mut s, 3, opening);
    assert!(has_notice(&s)); // Opponent passed on the opening move.
}

#[test]
fn missing_ack_reconciles_only_from_new_history() {
    for recorded in [false, true] {
        let mut s = game();
        s.intent(Intent::Play { point: 79 }, 10);
        outbound(&mut s);
        s.wake(12010);
        s.intent(Intent::Pass, 12011);
        assert!(matches!(s.requests.as_slice(), [Request::Reconnect(1)]));
        s.requests.clear();
        s.event(connected(2), 12012);
        assert_eq!(on_connection(&mut s)[0], "game/connect");
        s.intent(Intent::Pass, 12013);
        assert!(s.requests.is_empty());
        let mut d = data();
        if recorded {
            d["moves"].as_array_mut().unwrap().push(json!([3, 4]));
        }
        sync(&mut s, 2, d);
        sync(&mut s, 1, data());
        let status = s.ui.last().unwrap();
        assert_eq!(status["canPlay"], !recorded);
        assert_eq!(status["moveNo"], if recorded { 41 } else { 40 });
        assert!(matches!(
            s.requests.as_slice(),
            [Request::Game {
                generation: 2,
                id: Some(42)
            }]
        ));
    }
}

#[test]
fn undo_is_bound_to_the_current_move_and_requester() {
    let mut s = game();
    s.event(event(1, json!(["game/42/undo_requested", 39])), 0);
    assert_eq!(s.ui.last().unwrap()["canPlay"], true);
    s.event(event(1, json!(["game/42/undo_requested", 40])), 1);
    assert_eq!(s.ui.last().unwrap()["undo"]["mine"], false);
    s.intent(Intent::Pass, 2);
    s.intent(Intent::RequestUndo { number: 40 }, 2);
    s.intent(
        Intent::AcceptUndo {
            number: 40,
            count: 2,
        },
        2,
    );
    s.intent(
        Intent::AcceptUndo {
            number: 39,
            count: 1,
        },
        2,
    );
    assert!(s.requests.is_empty());
    s.event(event(1, json!(["game/42/undo_canceled", 39])), 3);
    s.intent(
        Intent::AcceptUndo {
            number: 40,
            count: 1,
        },
        4,
    );
    let accept = outbound(&mut s);
    assert_eq!(accept[0], "game/undo/accept");
    s.event(event(1, json!([accept[2], null])), 5);
    assert_eq!(s.ui.last().unwrap()["canAct"], false);
    s.event(event(1, json!(["game/42/undo_accepted", 40])), 6);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    let mut d = data();
    d["moves"].as_array_mut().unwrap().pop();
    d["clock"]["current_player"] = json!(9);
    d["clock"]["black_time"]["thinking_time"] = json!(123);
    sync(&mut s, 1, d);
    let g = s.game.as_ref().unwrap();
    assert_eq!(g.board.turn(), 2);
    assert_eq!(g.clock.as_ref().unwrap().display(1, 0).text, "02:03");
    assert!(g.undo.is_none());
}

#[test]
fn resumed_undo_cannot_be_self_accepted_or_survive_a_move() {
    let mut s = game();
    let mut d = data();
    d["undo_requested"] = json!(40);
    d["undo_requested_by"] = json!(7);
    d["undo_requested_move_count"] = json!(2);
    sync(&mut s, 1, d);
    s.requests.clear();
    assert_eq!(s.ui.last().unwrap()["undo"], json!({"mine":true,"count":2}));
    s.intent(
        Intent::AcceptUndo {
            number: 40,
            count: 2,
        },
        0,
    );
    assert!(s.requests.is_empty());
    s.intent(
        Intent::CancelUndo {
            number: 40,
            mine: true,
        },
        1,
    );
    assert_eq!(outbound(&mut s)[0], "game/undo/cancel");
    s.event(
        event(1, json!(["game/42/move",{"move_number":41,"move":[3,4]}])),
        2,
    );
    let status = s.ui.last().unwrap();
    assert!(status["undo"].is_null());
    assert_eq!(status["canUndo"], true);
    s.intent(Intent::RequestUndo { number: 41 }, 3);
    s.intent(Intent::RequestUndo { number: 41 }, 3);
    let request = outbound(&mut s);
    s.event(event(1, json!([request[2],null,{"code":"denied"}])), 4);
    assert_eq!(s.ui.last().unwrap()["canUndo"], true);
    s.event(event(1, json!(["game/42/phase", "stone removal"])), 5);
    s.intent(Intent::RequestUndo { number: 41 }, 6);
    assert!(s.requests.is_empty());
}

#[test]
fn practice_undo_stops_at_the_fixture_and_restores_both_turns() {
    let mut s = Session::new(true);
    s.start(0);
    let initial = s.game.as_ref().unwrap().board.clone();
    s.intent(Intent::Play { point: 79 }, 1);
    let capture = s.game.as_ref().unwrap().board.clone();
    s.intent(Intent::Play { point: 0 }, 2);
    s.intent(Intent::RequestUndo { number: 44 }, 3);
    assert_eq!(s.game.as_ref().unwrap().board.cells(), capture.cells());
    s.intent(Intent::RequestUndo { number: 42 }, 4);
    assert_eq!(s.ui.last().unwrap()["canUndo"], false);
    s.intent(Intent::RequestUndo { number: 40 }, 5);
    let g = s.game.as_ref().unwrap();
    assert_eq!(g.board.cells(), initial.cells());
    assert_eq!(g.board.history(), initial.history());
    assert!(s.requests.is_empty());
}

#[test]
fn proposal_changes_invalidate_acceptance_and_resume_resyncs() {
    let mut s = game();
    s.event(event(1, json!(["game/42/phase", "stone removal"])), 0);
    s.event(event(1,json!(["game/42/removed_stones_accepted",{"player_id":7,"stones":"","phase":"stone removal"}])),0);
    assert_eq!(s.ui.last().unwrap()["accepted"], true);
    s.event(
        event(1, json!(["game/42/removed_stones",{"all_removed":"dd"}])),
        0,
    );
    assert_eq!(s.ui.last().unwrap()["accepted"], false);
    s.intent(
        Intent::Accept {
            proposal: String::new(),
        },
        0,
    );
    assert!(s.requests.is_empty());
    s.intent(Intent::Reject, 0);
    assert_eq!(outbound(&mut s)[0], "game/removed_stones/reject");
    s.event(event(1, json!(["game/42/phase", "play"])), 0);
    assert!(!s.online());
    s.event(connected(2), 1);
    sync(&mut s, 2, data());
    assert_eq!(s.game.as_ref().unwrap().phase, Phase::Play);
}
#[test]
fn score_proposals_use_rules_then_yield_to_server_positions_and_totals() {
    let mut s = game();
    s.event(event(1, json!(["game/42/phase", "stone removal"])), 0);
    let original = s.ui.last().unwrap()["score"].clone();
    assert_eq!(original["japanese"], true);
    assert_eq!(original["rows"][1]["komi"], 6.5);
    s.event(
        event(
            1,
            json!(["game/42/removed_stones",{"all_removed":"ddaaccss"}]),
        ),
        0,
    );
    let updated = &s.ui.last().unwrap()["score"];
    assert_eq!(updated["markers"][60], 3);
    for p in [0, 40, 360] {
        assert_eq!(updated["markers"][p], 0);
    }
    assert_eq!(updated["rows"][0]["added"], 1);
    s.intent(Intent::Mark { point: 0 }, 0);
    assert!(s.requests.is_empty());
    assert_eq!(s.ui.last().unwrap()["proposal"], "ddaaccss");
    s.event(event(1, json!(["game/42/removed_stones_accepted",{
        "phase":"finished","outcome":"3.5 points","winner":9,
        "score":{"black":{"total":4,"territory":3,"prisoners":1,"scoring_positions":"aabaab"},
                 "white":{"total":7.5,"territory":1,"prisoners":0,"scoring_positions":"ss"}}
    }])), 0);
    let status = s.ui.last().unwrap();
    let score = &status["score"];
    assert_eq!(status["result"], "White wins · 3.5 points");
    assert_eq!(score["rows"][0]["total"], 4.0);
    assert_eq!(score["rows"][1]["total"], 7.5);
    assert_eq!(score["markers"][0], 1);
    assert_eq!(score["markers"][360], 2);
    assert_eq!(score["markers"][40], 0);
    assert_eq!(score["markers"][60], 3);
}

#[test]
fn zero_territory_does_not_paint_excluded_points_in_a_legacy_score_map() {
    let mut d = data();
    d["phase"] = json!("finished");
    d["outcome"] = json!("6.5 points");
    d["winner"] = json!(9);
    d["removed"] = json!("aass");
    d["score"] = json!({
        "black":{"total":0,"territory":0,"scoring_positions":"aass"},
        "white":{"total":6.5,"territory":0,"scoring_positions":""}
    });
    let game = Game::new(&d, 7, Speed::Live, 0, 0).unwrap();
    let score = json!(game.score);
    assert_eq!(score["markers"][0], 0);
    assert_eq!(score["markers"][360], 0);
}

#[test]
fn area_scoring_includes_komi_and_handicap_compensation() {
    for (rules, adjustment) in [("aga", 2), ("chinese", 3)] {
        let mut d = data();
        d["phase"] = json!("stone removal");
        d["rules"] = json!(rules);
        d["moves"] = json!([]);
        d["initial_state"] = json!({"black":"ddpddp","white":"pp"});
        d["handicap"] = json!(3);
        d["free_handicap_placement"] = json!(false);
        d["komi"] = json!(0.5);
        let game = Game::new(&d, 7, Speed::Live, 0, 0).unwrap();
        let score = json!(game.score);
        assert_eq!(score["rows"][0]["total"], 3.0);
        assert_eq!(score["rows"][1]["total"], 1.5 + f64::from(adjustment));
    }
}

#[test]
fn authoritative_results_and_confirmed_resignation() {
    let mut s = game();
    s.intent(Intent::Resign { confirmed: true }, 0);
    assert_eq!(outbound(&mut s)[0], "game/resign");
    assert_eq!(s.game.as_ref().unwrap().phase, Phase::Play);
    // A server-only margin that disagrees with our open-board estimate
    // must not be accompanied by the local totals.
    for outcome in ["Resignation", "Timeout", "25.5 points"] {
        let mut s = game();
        s.event(event(1, json!(["game/42/phase", "finished"])), 1);
        assert_eq!(outbound(&mut s)[0], "game/connect");
        let mut finished = data();
        finished["phase"] = json!("finished");
        finished["winner"] = json!(9);
        finished["outcome"] = json!(outcome);
        sync(&mut s, 1, finished);
        assert!(s.ui.last().unwrap()["score"].is_null());
        assert_eq!(
            s.game.as_ref().unwrap().result,
            format!("White wins · {outcome}")
        );
        s.intent(Intent::Lobby, 10);
        assert_eq!(s.ui.last().unwrap()["screen"], "lobby");
    }
}

#[tokio::test]
async fn websocket_match_to_score_and_lobby() {
    timeout(Duration::from_secs(5),async {
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();
        let server=tokio::spawn(async move {
            let (stream,_)=listener.accept().await.unwrap();let mut ws=accept_async(stream).await.unwrap();
            macro_rules! send {
                ($v:tt) => { ws.send(Message::text(json!($v).to_string())).await.unwrap() }
            }
            let mut dismissed = Vec::new();
            while let Some(Ok(Message::Text(text)))=ws.next().await {
                let f:Value=serde_json::from_str(&text).unwrap();let payload=&f[1];
                match f[0].as_str().unwrap(){
                    "authenticate"=>{
                        send!(["active_game",{"id":88,"width":9,"height":9,"time_per_move":86400,
                            "phase":"play","player_to_move":7,"black":{"id":7},"white":{"id":9}}]);
                        send!([f[2],{"id":7,"username":"Player"}]);
                    }
                    "net/ping"=>send!(["net/pong",{"server":payload["client"],"client":payload["client"]}]),
                    "automatch/list"|"game/latency"=>(),
                    "automatch/find_match"=>{
                        send!(["automatch/entry",payload]);
                        send!(["notification",{"type":"gameStarted","id":"start","game_id":42}]);
                        send!(["automatch/start",{"uuid":payload["uuid"],"game_id":42}]);
                    }
                    "notification/delete"=>dismissed.push(f),
                    "game/connect" => {
                        assert_eq!(payload, &json!({"game_id":42,"chat":false}));
                        let mut d = data();
                        d["ranked"] = json!(true);
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap();
                        d["clock"]["last_move"] = json!(now.as_millis());
                        send!(["game/42/gamedata", d]);
                    }
                    "game/move"=>{
                        assert_eq!(payload,&json!({"game_id":42,"move":".."}));send!([f[2],null]);
                        for n in [41,42] {send!(["game/42/move",{"move_number":n,"move":[-1,-1]}]);}
                        send!(["game/42/phase","stone removal"]);
                    }
                    "game/removed_stones/set"=>{assert_eq!(payload,&json!({"game_id":42,"stones":"dd","removed":true}));send!(["game/42/removed_stones",{"all_removed":"dd","stones":"dd","removed":true}]);}
                    "game/removed_stones/accept"=>{
                        assert_eq!(payload,&json!({"game_id":42,"stones":"dd","strict_seki_mode":false}));
                        send!(["notification",{"type":"gameEnded","id":"end","game_id":42}]);
                        send!(["game/42/removed_stones_accepted",{"phase":"finished","winner":7,"outcome":"2.5 points","score":{"black":{"total":65},"white":{"total":62.5}}}]);
                    }
                    "game/disconnect"=>{
                        assert_eq!(dismissed, [
                            json!(["notification/delete",{"notification_id":"start"}]),
                            json!(["notification/delete",{"notification_id":"end"}]),
                        ]);
                        return;
                    }
                    other=>panic!("unexpected command {other}")
                }
            }
            panic!("unexpected end");
        });
        let (socket,_)=connect_async(format!("ws://{addr}")).await.unwrap();
        let (out,mut rx)=mpsc::channel(16);let (tx,mut incoming)=mpsc::channel(16);
        let client=tokio::spawn(async move{goban_ogs::serve(socket,"fixture",7,1,None,&mut rx,&tx).await.unwrap()});
        let mut s=Session::with_settings(false, Settings::default());
        let mut step=0;
        while let Some(e)=incoming.recv().await {
            s.event(e,0);
            let action=match (&s.game,step){
                (None,0) if s.online()=>{
                    live(&mut s);
                    Some(Intent::Find{rated:true,size:BoardSize::Nineteen})
                },
                (Some(_),1)=>Some(Intent::Pass),
                (Some(g),2) if g.phase==Phase::Scoring=>Some(Intent::Mark{point:60}),
                (Some(g),3) if g.proposal=="dd"=>Some(Intent::Accept{proposal:g.proposal.clone()}),
                (Some(g),4) if g.phase==Phase::Finished=>{
                    assert_eq!(g.result,"Black wins · 2.5 points");
                    let score=&s.ui.last().unwrap()["score"];
                    assert_eq!(score["rows"][0]["total"],65.0);
                    assert_eq!(score["rows"][1]["total"],62.5);
                    assert!(score["rows"][0]["territory"].is_null());
                    Some(Intent::Lobby)
                }
                _=>None,
            };
            if let Some(intent)=action {step+=1;s.intent(intent,0);}
            for r in s.requests.drain(..){out.send(r).await.unwrap();}
            if step==5 {break;}
        }
        assert_eq!(step,5);assert_eq!(s.ui.last().unwrap()["screen"],"lobby");
        let roster=&s.ui.last().unwrap()["roster"];
        assert_eq!(roster["count"],1);
        assert_eq!(roster["attention"],1);
        assert_eq!(roster["rows"][0]["id"],88);
        server.await.unwrap();client.abort();
    }).await.expect("loopback replay timed out");
}
