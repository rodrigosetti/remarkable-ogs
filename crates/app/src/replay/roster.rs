use super::*;
use goban_core::{ClockSystem, GameTerms, Rules};
use goban_ogs::{ActiveGame, Overview, OverviewError, Player};

pub(super) fn snapshot(id: u64) -> ActiveGame {
    let player = |id, name: &str| Player {
        id,
        username: name.into(),
        rank: PlayerRank::default(),
        bot: Some(false),
        accepted: None,
    };
    let time_control = json!({"speed":"correspondence", "system":"byoyomi", "main_time":0, "periods":5, "period_time":30});
    ActiveGame {
        id,
        black: player(7, "Player"),
        white: player(9, "Other"),
        width: 13,
        height: 13,
        phase: "play".into(),
        terms: GameTerms::discovery(Some("aga"), &time_control, None, Some(86400.)),
        ranked: Some(true),
        private: Some(false),
        rengo: None,
        bot_game: None,
        move_number: Some(3),
        preview: Some(format!("312{}", "0".repeat(166))),
        time_control,
        clock: json!({"last_move":1000, "black_player_id":7,"white_player_id":9,"current_player":7,
            "black_time":{"thinking_time":10,"periods":3}, "white_time":{"thinking_time":20,"periods":4}}),
        pause_control: Value::Null,
        paused_since: None,
    }
}

pub(super) fn request(s: &mut Session, generation: u64) -> u64 {
    let Some(Request::Overview {
        generation: g,
        request_id,
    }) = s.requests.pop()
    else {
        panic!("missing overview")
    };
    assert_eq!(generation, g);
    request_id
}

fn connect(s: &mut Session, generation: u64) -> u64 {
    s.event(connected(generation), 0);
    let id = request(s, generation);
    assert_eq!(outbound(s), json!(["automatch/list", {}]));
    id
}

fn start() -> (Session, u64) {
    let mut s = Session::with_settings(false, Settings::default());
    let id = connect(&mut s, 1);
    (s, id)
}

pub(super) fn overview(s: &mut Session, generation: u64, request_id: u64, games: Vec<ActiveGame>) {
    s.event(
        Event::Overview {
            generation,
            request_id,
            result: Ok(Overview { games, skipped: 0 }),
        },
        0,
    );
}

fn active(s: &mut Session, data: Value) {
    let frame = Value::Array(vec!["active_game".into(), data]);
    s.event(event(1, frame), 1);
}

fn list(s: &Session) -> &Value {
    &s.ui.last().unwrap()["roster"]
}
fn ids(s: &Session) -> Vec<u64> {
    list(s)["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_u64().unwrap())
        .collect()
}

#[test]
fn mixed_fallback_explicit_speeds_and_live_recovery_are_separate() {
    let (mut s, req) = start();
    for (id, t) in [(1, 0), (2, 3600), (3, 3601), (4, 9)] {
        active(
            &mut s,
            json!({"id":id,"width":9,"height":9,"time_per_move":t,"phase":"play",
            "black":{"id":9,"username":"Opponent"},"white":{"id":7}, "player_to_move":7, "move_number":2}),
        );
    }
    assert_eq!(ids(&s), [1, 3]);
    assert_eq!(list(&s)["rows"][0]["mine"], 2);
    assert_eq!(list(&s)["rows"][0]["opponent"], "Opponent");
    assert_eq!(list(&s)["attention"], 2);
    assert_eq!(list(&s)["liveCount"], 1);
    live(&mut s);
    assert_eq!(ids(&s), [2]);
    s.intent(Intent::Lobby, 1);
    let mut live = snapshot(5);
    live.time_control["speed"] = json!("live");
    live.terms = GameTerms::discovery(Some("aga"), &live.time_control, None, Some(86400.));
    let mut daily = snapshot(2);
    daily.terms.time_per_move = Some(3600.);
    let mut unsupported = snapshot(6);
    unsupported.time_control["speed"] = json!("rapid");
    unsupported.terms =
        GameTerms::discovery(Some("aga"), &unsupported.time_control, None, Some(86400.));
    overview(&mut s, 1, req, vec![live, daily, unsupported]);
    assert_eq!(ids(&s), [1, 2, 3]);
    assert_eq!(list(&s)["count"], 3);
    assert_eq!(list(&s)["rows"][1]["ranked"], true);
    active(
        &mut s,
        json!({"id":5,"time_per_move":86400,"move_number":5}),
    );
    s.intent(Intent::Live, 2);
    assert_eq!(ids(&s), [5]);
    assert_eq!(list(&s)["rows"][0]["width"], 13);
    assert_eq!(list(&s)["count"], 1);
    assert_eq!(list(&s)["attention"], 0);
    assert_eq!(list(&s)["liveCount"], 1);
    assert_eq!(s.ui.last().unwrap()["size"], 19);
    assert!(s.requests.is_empty());
}

#[test]
fn authoritative_terms_replace_partial_live_candidates_without_an_extra_fetch() {
    let (mut s, req) = start();
    active(
        &mut s,
        json!({"id":42,"width":19,"height":19,"time_per_move":90,"black":{"id":7},"white":{"id":9}}),
    );
    s.intent(Intent::Live, 1);
    assert_eq!(ids(&s), [42]);
    s.input(json!({"action":"open","id":ids(&s)[0]}), 2);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    let mut d = data();
    d["time_control"].as_object_mut().unwrap().remove("speed");
    d["time_per_move"] = json!(90);
    sync(&mut s, 1, d.clone());
    assert_eq!(list(&s)["liveCount"], 0);
    assert!(
        matches!(s.requests.as_slice(), [Request::Send { frame,.. }, Request::Game { generation: 1, id: None }] if frame[0]=="game/disconnect")
    );
    s.requests.clear();
    overview(&mut s, 1, req, vec![]);
    assert_eq!(list(&s)["state"], "empty");
    active(
        &mut s,
        json!({"id":42,"width":19,"height":19,"time_per_move":90,"black":{"id":7},"white":{"id":9}}),
    );
    assert_eq!(ids(&s), [42]);
    s.input(json!({"action":"open","id":ids(&s)[0]}), 3);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    d["time_control"]["speed"] = json!("correspondence");
    sync(&mut s, 1, d);
    assert_eq!(list(&s)["liveCount"], 0);
    assert_eq!(list(&s)["count"], 0);
    s.intent(Intent::Lobby, 3);
    assert_eq!(ids(&s), [42]);
    assert!(s.game.is_none());
}

#[test]
fn newer_move_finish_and_proposal_acceptance_win_over_inflight_snapshot() {
    let (mut s, req) = start();
    for _ in 0..2 {
        active(
            &mut s,
            json!({"id":1,"move_number":4,"phase":"play","player_to_move":9}),
        );
        active(&mut s, json!({"id":2,"phase":"finished"}));
        active(
            &mut s,
            json!({"id":3,"phase":"stone removal","black":{"accepted":true}}),
        );
    }
    overview(&mut s, 1, req, vec![snapshot(1), snapshot(2), snapshot(3)]);
    assert_eq!(ids(&s), [1, 3]);
    assert_eq!(list(&s)["attention"], 0);
    let first = &list(&s)["rows"][0];
    assert_eq!(first["moveNo"], 4);
    assert_eq!(first["opponent"], "Other");
    assert!(first["deadlineMs"].is_null());
    assert!(list(&s)["rows"][1]["preview"].is_null());
    for (accepted, attention) in [(false, 1), (true, 0), (false, 1)] {
        active(
            &mut s,
            json!({"id":3,"phase":"stone removal","player_to_move":9,
            "black":{"accepted":accepted},"white":{"accepted":!accepted}}),
        );
        assert_eq!(list(&s)["attention"], attention);
        if !accepted {
            assert_eq!(ids(&s), [3, 1]);
            assert_eq!(list(&s)["rows"][0]["action"], "score");
        }
    }
    active(&mut s, json!({"id":3,"phase":"play","player_to_move":9}));
    assert_eq!(list(&s)["attention"], 0);
    assert!(s.requests.is_empty());
}

fn scoring(id: u64, accepted: Option<bool>) -> ActiveGame {
    let mut game = snapshot(id);
    game.phase = "stone removal".into();
    game.black.accepted = accepted;
    game
}

#[test]
fn sparse_scoring_only_overrides_inflight_agreement_with_new_evidence() {
    for (patch, rest, attention) in [
        (json!({"black":{"accepted_stones":""}}), false, 1),
        (json!({"black":{"accepted_stones":"aa"}}), true, 0),
        (
            json!({"black":{"accepted_stones":"","accepted":false}}),
            true,
            1,
        ),
        (
            json!({"players":{"black":{"accepted_stones":"aa","accepted":true}}}),
            false,
            0,
        ),
        (
            json!({"removed":"","black":{"accepted_stones":""}}),
            false,
            0,
        ),
        (
            json!({"removed":"aa","black":{"accepted_stones":"","accepted":true}}),
            true,
            1,
        ),
        (
            json!({"json":{"removed":"aa","players":{"black":{"accepted_stones":"aa"}}}}),
            false,
            0,
        ),
    ] {
        let (mut s, req) = start();
        overview(&mut s, 1, req, vec![scoring(1, Some(!rest))]);
        s.intent(Intent::Refresh, 2);
        let req = request(&mut s, 1);
        let mut update = patch.clone();
        update["id"] = json!(1);
        active(&mut s, update);
        active(&mut s, json!({"id":1,"white":{"accepted":true}}));
        overview(&mut s, 1, req, vec![scoring(1, Some(rest)), snapshot(2)]);
        assert_eq!(list(&s)["attention"], 1 + attention, "{patch}");
        assert_eq!(ids(&s), [2, 1]); // The move has a known deadline.
        let row = &list(&s)["rows"][1];
        assert_eq!(row["action"] == "score", attention == 1, "{patch}");
        assert!(row["preview"].is_string());
        assert!(s.requests.is_empty());
    }
}

#[test]
fn agreement_does_not_survive_a_new_round_or_an_authoritative_omission() {
    let (mut s, req) = start();
    overview(&mut s, 1, req, vec![scoring(1, Some(true))]);
    s.intent(Intent::Refresh, 2);
    let req = request(&mut s, 1);
    active(&mut s, json!({"id":1,"phase":"play"}));
    active(&mut s, json!({"id":1,"phase":"stone removal"}));
    overview(&mut s, 1, req, vec![scoring(1, Some(true))]);
    assert_eq!(list(&s)["rows"][0]["action"], "score");
    assert!(list(&s)["rows"][0]["preview"].is_null());

    active(&mut s, json!({"id":1,"black":{"accepted":true}}));
    assert_eq!(list(&s)["attention"], 0);
    s.intent(Intent::Refresh, 3);
    let req = request(&mut s, 1);
    overview(&mut s, 1, req, vec![scoring(1, None)]);
    assert_eq!(list(&s)["attention"], 1);
}

#[test]
fn sparse_terms_preserve_unsupported_names_and_explicit_speed_over_estimates() {
    let (mut s, req) = start();
    active(&mut s, json!({"id":1,"json":{"rules":"nz"}}));
    active(&mut s, json!({"id":2,"time_control":{"system":"unknown"}}));
    active(
        &mut s,
        json!({"id":3,"speed":"live","json":{"time_control":{"speed":"correspondence"}}}),
    );
    active(
        &mut s,
        json!({"id":4,"speed":"blitz","time_per_move":86400}),
    );
    for id in 1..=4 {
        active(&mut s, json!({"id":id,"time_per_move":30}));
    }
    let mut live = snapshot(3);
    live.terms.explicit_speed = Some(Speed::Live);
    overview(
        &mut s,
        1,
        req,
        vec![snapshot(1), snapshot(2), live, snapshot(4)],
    );
    assert_eq!(ids(&s), [1, 2, 3]);
    assert_eq!(list(&s)["liveCount"], 0);
    for (i, why) in ["Unsupported rules", "Unsupported clock"]
        .iter()
        .enumerate()
    {
        let row = &list(&s)["rows"][i];
        assert_eq!(row["needsOgs"], *why);
        assert_eq!(row["canOpen"], false);
    }
    assert_eq!(list(&s)["rows"][2]["canOpen"], true);
    active(&mut s, json!({"id":2,"time_control":{"system":"none"}}));
    assert_eq!(list(&s)["rows"][2]["id"], 2);
    assert_eq!(list(&s)["rows"][2]["canOpen"], true);
}

#[test]
fn sparse_thumbnail_updates_do_not_resurrect_an_inflight_position() {
    let (mut s, req) = start();
    // Clock/rank detail arriving first is not evidence of a changed board.
    active(&mut s, json!({"id":1,"clock_expiration":30000}));
    overview(&mut s, 1, req, vec![snapshot(1)]);
    let preview = snapshot(1).preview.unwrap();
    assert_eq!(list(&s)["rows"][0]["preview"], preview);
    active(
        &mut s,
        json!({"id":1,"paused":true,"white":{"id":9,"username":"Renamed"}}),
    );
    assert_eq!(list(&s)["rows"][0]["preview"], preview);

    s.intent(Intent::Refresh, 2);
    let req = request(&mut s, 1);
    active(&mut s, json!({"id":1,"move_number":2,"player_to_move":9}));
    assert!(list(&s)["rows"][0]["preview"].is_null());
    active(&mut s, json!({"id":1,"move_number":3,"player_to_move":7}));
    // Same ply count, but the third move may have changed after the undo.
    overview(&mut s, 1, req, vec![snapshot(1)]);
    assert!(list(&s)["rows"][0]["preview"].is_null());
    assert_eq!(list(&s)["rows"][0]["canOpen"], true);
    assert!(s.requests.is_empty());

    s.intent(Intent::Refresh, 3);
    let req = request(&mut s, 1);
    let mut fresh = snapshot(1);
    fresh.preview = Some(format!("0123{}", "0".repeat(165)));
    let updated = fresh.preview.clone().unwrap();
    overview(&mut s, 1, req, vec![fresh]);
    assert_eq!(list(&s)["rows"][0]["preview"], updated);
    active(
        &mut s,
        json!({"id":1,"white":{"id":11,"username":"Different opponent"}}),
    );
    assert_eq!(list(&s)["rows"][0]["opponent"], "Different opponent");
    assert!(list(&s)["rows"][0]["preview"].is_null());
}

#[test]
fn sparse_scoring_phase_hides_the_previous_thumbnail_immediately() {
    let (mut s, req) = start();
    let game = snapshot(1);
    let preview = game.preview.clone().unwrap();
    overview(&mut s, 1, req, vec![game]);

    active(&mut s, json!({"id":1,"phase":"play","paused":true}));
    assert_eq!(list(&s)["rows"][0]["preview"], preview);
    active(&mut s, json!({"id":1,"phase":"stone removal"}));
    let row = &list(&s)["rows"][0];
    assert_eq!(row["action"], "score");
    assert_eq!(row["canOpen"], true);
    assert!(row["preview"].is_null(), "stale play thumbnail: {row}");
}

#[test]
fn sparse_scoring_phase_rejects_an_older_inflight_thumbnail() {
    let (mut s, req) = start();
    overview(&mut s, 1, req, vec![snapshot(1)]);
    s.intent(Intent::Refresh, 2);
    let req = request(&mut s, 1);
    active(&mut s, json!({"id":1,"phase":"stone removal"}));
    overview(&mut s, 1, req, vec![snapshot(1)]);
    let row = &list(&s)["rows"][0];
    assert_eq!(row["action"], "score");
    assert!(row["preview"].is_null(), "older overview thumbnail: {row}");

    s.intent(Intent::Refresh, 3);
    let req = request(&mut s, 1);
    let mut scoring = snapshot(1);
    scoring.phase = "stone removal".into();
    scoring.move_number = Some(5);
    let preview = format!("112{}", "0".repeat(166));
    scoring.preview = Some(preview.clone());
    overview(&mut s, 1, req, vec![scoring]);
    active(&mut s, json!({"id":1,"phase":"stone removal"}));
    assert_eq!(list(&s)["rows"][0]["preview"], preview);
}

#[test]
fn sparse_turn_without_ply_cannot_confirm_a_clockless_snapshot() {
    let (mut s, req) = start();
    active(&mut s, json!({"id":1,"player_to_move":9}));
    let mut clockless = snapshot(1);
    clockless.clock = Value::Null;
    overview(&mut s, 1, req, vec![clockless]);
    assert!(list(&s)["rows"][0]["preview"].is_null());
}

#[test]
fn clock_ahead_of_move_hides_thumbnail_when_leaving_the_board() {
    let game = super::correspondence::daily();
    let mut s = super::correspondence::open(&game, 7);
    let mut clock = game["clock"].clone();
    clock["current_player"] = json!(9);
    clock["last_move"] = json!(1000);
    s.event(event(1, json!(["game/42/clock", clock])), 1);
    s.intent(Intent::BackToGames, 2);
    assert_eq!(list(&s)["rows"][0]["moveNo"], 0);
    assert_eq!(list(&s)["rows"][0]["canOpen"], true);
    assert!(list(&s)["rows"][0]["preview"].is_null());
}

#[test]
fn confirmed_thumbnails_survive_back_and_hide_during_undo_resync() {
    let (mut s, req) = start();
    let mut game = super::correspondence::daily();
    let mut initial = snapshot(42);
    initial.width = 9;
    initial.height = 9;
    initial.terms = GameTerms::discovery(game["rules"].as_str(), &game["time_control"], None, None);
    initial.ranked = game["ranked"].as_bool();
    initial.time_control = game["time_control"].clone();
    initial.clock = game["clock"].clone();
    initial.move_number = Some(0);
    initial.preview = Some("0".repeat(81));
    overview(&mut s, 1, req, vec![initial]);

    s.input(json!({"action":"open","id":42}), 0);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    sync(&mut s, 1, game.clone());
    s.requests.clear();
    let mv = |num, pt: &str| event(1, json!(["game/42/move",{"move_number":num,"move":pt}]));
    s.intent(Intent::Play { point: 0 }, 1);
    assert_eq!(outbound(&mut s)[1]["move"], "aa");
    s.event(mv(1, "aa"), 2);
    s.event(mv(2, "bb"), 3);
    s.intent(Intent::BackToGames, 4);
    let req = request(&mut s, 1);
    assert_eq!(
        list(&s)["rows"][0]["preview"],
        format!("1{}4{}", "0".repeat(9), "0".repeat(70))
    );
    s.requests.clear();

    s.input(json!({"action":"open","id":42}), 5);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    game["moves"] = json!(["aa", "bb"]);
    sync(&mut s, 1, game);
    s.requests.clear();
    s.event(event(1, json!(["game/42/undo_accepted", 2])), 6);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    s.intent(Intent::BackToGames, 7); // Leave before the undo snapshot arrives.
    assert!(list(&s)["rows"][0]["preview"].is_null());
    assert!(
        !s.requests
            .iter()
            .any(|r| matches!(r, Request::Overview { .. }))
    );
    s.requests.clear();
    overview(&mut s, 1, req, vec![snapshot(42)]);
    assert!(list(&s)["rows"][0]["preview"].is_null());

    s.intent(Intent::Refresh, 8);
    let req = request(&mut s, 1);
    let mut undone = snapshot(42);
    undone.width = 9;
    undone.height = 9;
    undone.move_number = Some(1);
    undone.preview = Some(format!("3{}", "0".repeat(80)));
    overview(&mut s, 1, req, vec![undone]);
    assert_eq!(
        list(&s)["rows"][0]["preview"],
        format!("3{}", "0".repeat(80))
    );
}

#[test]
fn urgency_uses_total_periods_and_ignores_paused_and_untimed_deadlines() {
    let (mut s, req) = start();
    let mut games = vec![];
    for id in [7, 5, 6, 4, 3, 2, 1] {
        let mut g = snapshot(id);
        match id {
            1 => g.clock["current_player"] = json!(9),
            2 => g.pause_control = json!({"weekend":true}),
            3 => {
                g.terms.system = Some(ClockSystem::Untimed);
                g.time_control = json!({"speed":"correspondence","system":"none"});
            }
            4 => g.clock["black_time"]["periods"] = json!(4),
            5 => g.clock["black_time"]["thinking_time"] = json!(20),
            _ => (),
        }
        games.push(g);
    }
    overview(&mut s, 1, req, games);
    assert_eq!(ids(&s), [6, 7, 5, 4, 2, 3, 1]);
    let rows = &list(&s)["rows"];
    assert_eq!(rows[0]["deadlineMs"], 101_000);
    assert_eq!(rows[4]["paused"], true);
    assert_eq!(rows[5]["untimed"], true);
    assert_eq!(list(&s)["attention"], 6);
    for id in [2, 3] {
        active(&mut s, json!({"id":id,"clock_expiration":1}));
    }
    assert_eq!(ids(&s), [6, 7, 5, 4, 2, 3, 1]);
    for i in [4, 5] {
        assert!(list(&s)["rows"][i]["deadlineMs"].is_null());
    }
    active(
        &mut s,
        json!({"id":2,"paused":false,"clock_expiration":90000}),
    );
    assert_eq!(ids(&s), [2, 6, 7, 5, 4, 3, 1]);
}

#[test]
fn private_human_games_and_unsupported_correspondence_stay_visible_but_not_spectators() {
    let (mut s, req) = start();
    let mut games = vec![];
    for id in 1..=7 {
        let mut g = snapshot(id);
        match id {
            1 => {
                g.private = Some(true);
                g.ranked = Some(false);
            }
            2 => g.width = 9,
            3 => g.terms.rules = Some(Rules::Unsupported),
            4 => g.rengo = Some(true),
            5 => g.white.bot = Some(true),
            6 => g.bot_game = Some(true),
            _ => g.black.id = 10,
        }
        games.push(g);
    }
    overview(&mut s, 1, req, games);
    assert_eq!(ids(&s), [1, 2, 3, 4, 5, 6]);
    assert_eq!(list(&s)["count"], 6);
    assert_eq!(list(&s)["attention"], 6);
    let rows = &list(&s)["rows"];
    assert_eq!(rows[0]["private"], true);
    assert_eq!(rows[0]["ranked"], false);
    assert!(rows[0]["needsOgs"].is_null());
    for (i, why) in ["board size", "rules", "Team", "Bot", "Bot"]
        .iter()
        .enumerate()
    {
        assert!(rows[i + 1]["needsOgs"].as_str().unwrap().contains(why));
    }
    assert!(s.requests.is_empty());
}

#[test]
fn refresh_retry_partial_reconnect_omissions_and_account_isolation() {
    let (mut s, req) = start();
    assert_eq!(list(&s)["state"], "loading");
    s.intent(Intent::Refresh, 1);
    assert!(s.requests.is_empty());
    s.event(
        Event::Overview {
            generation: 1,
            request_id: req,
            result: Err(OverviewError::Unavailable),
        },
        2,
    );
    assert_eq!(list(&s)["state"], "error");
    s.intent(
        serde_json::from_value(json!({"action":"refresh"})).unwrap(),
        3,
    );
    let retry = request(&mut s, 1);
    overview(&mut s, 1, req, vec![snapshot(77)]);
    assert_eq!(list(&s)["state"], "loading");
    overview(&mut s, 1, retry, vec![]);
    assert_eq!(list(&s)["state"], "empty");
    active(
        &mut s,
        json!({"id":1,"time_per_move":0,"phase":"play","player_to_move":7}),
    );
    s.intent(Intent::Refresh, 4);
    let partial = request(&mut s, 1);
    s.event(
        Event::Overview {
            generation: 1,
            request_id: partial,
            result: Ok(Overview {
                games: vec![snapshot(2)],
                skipped: 1,
            }),
        },
        5,
    );
    assert_eq!(list(&s)["state"], "stale");
    assert_eq!(ids(&s), [2, 1]);
    s.intent(Intent::Refresh, 6);
    let old = request(&mut s, 1);
    s.event(Event::Disconnected, 7);
    assert_eq!(list(&s)["state"], "stale");
    assert!(list(&s)["rows"][0]["preview"].is_null());
    let next = connect(&mut s, 2);
    overview(&mut s, 1, old, vec![snapshot(77)]);
    assert_eq!(ids(&s), [2, 1]);
    overview(&mut s, 2, next, vec![snapshot(3)]);
    assert_eq!(ids(&s), [3]);
    s.intent(Intent::Home, 8);
    assert!(s.ui.last().unwrap()["roster"].is_null());
    assert!(matches!(s.requests.pop(), Some(Request::Logout)));
    s.event(Event::LoginRequired(String::new()), 9);
    s.intent(Intent::Login, 10);
    assert!(matches!(s.requests.pop(), Some(Request::Login)));
    let relogin = connect(&mut s, 3);
    assert_eq!(list(&s)["rows"], json!([]));
    overview(&mut s, 3, relogin, vec![snapshot(4)]);
    assert_eq!(ids(&s), [4]);
    assert!(list(&s)["rows"][0]["preview"].is_string());
    s.event(
        Event::Connected {
            generation: 4,
            id: 9,
            username: "Other".into(),
            rank: PlayerRank::default(),
        },
        11,
    );
    assert_eq!(on_connection(&mut s)[0], "automatch/list");
    s.event(
        event(3, json!(["active_game",{"id":99,"time_per_move":0}])),
        12,
    );
    assert_eq!(list(&s)["rows"], json!([]));
    assert_eq!(s.ui.last().unwrap()["size"], 19);
}

#[test]
fn bounded_pages_and_one_board_refresh_without_background_joins() {
    let (mut s, req) = start();
    let games = (1..=512)
        .map(|id| {
            let mut g = snapshot(id);
            g.white.username = "\u{1}".repeat(256);
            g
        })
        .collect();
    overview(&mut s, 1, req, games);
    assert_eq!(list(&s)["count"], 512);
    let mut displayed = vec![];
    let pages = usize::try_from(list(&s)["pages"].as_u64().unwrap()).unwrap();
    assert_eq!(pages, 74);
    for page in 0..pages {
        s.intent(Intent::Page { page }, 1);
        let rows = ids(&s);
        assert_eq!(rows.len(), if page + 1 == pages { 1 } else { 7 });
        displayed.extend(rows);
        assert!(serde_json::to_vec(s.ui.last().unwrap()).unwrap().len() < 16 * 1024);
    }
    assert_eq!(displayed, (1..=512).collect::<Vec<_>>());
    s.intent(Intent::Lobby, 2);
    assert!(s.requests.is_empty());
    resume(&mut s, &data());
    assert_eq!(outbound(&mut s)[0], "game/connect");
    sync(&mut s, 1, data());
    assert!(matches!(
        s.requests.pop(),
        Some(Request::Game {
            generation: 1,
            id: Some(42)
        })
    ));
    assert!(list(&s).is_null());
    s.ui.clear();
    s.wake(1000);
    assert!(s.ui.iter().all(|f| f["kind"] == "clock"));
    let mut d = data();
    d["phase"] = json!("finished");
    d["outcome"] = json!("Resignation");
    sync(&mut s, 1, d);
    assert!(matches!(
        s.requests.pop(),
        Some(Request::Game {
            generation: 1,
            id: None
        })
    ));
    s.intent(Intent::Lobby, 3);
    assert_eq!(list(&s)["count"], 511);
    assert_eq!(s.ui.last().unwrap()["size"], 19);
    assert!(
        matches!(s.requests.as_slice(), [Request::Send {frame,..},Request::Game {generation:1,id:None},Request::Overview {generation:1,..}] if frame[0]=="game/disconnect")
    );
}
