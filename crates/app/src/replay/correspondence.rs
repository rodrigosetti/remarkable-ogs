use super::*;

pub(super) fn daily() -> Value {
    let mut d = data();
    d["width"] = json!(9);
    d["height"] = json!(9);
    d["moves"] = json!([]);
    d["bot_game"] = json!(false);
    d["rengo"] = json!(false);
    d["time_control"] = json!({"speed":"correspondence", "system":"fischer",
        "initial_time":259_200, "time_increment":86_400, "max_time":604_800});
    for side in ["black_time", "white_time"] {
        d["clock"][side] = json!({"thinking_time":223_200});
    }
    d
}

pub(super) fn open(d: &Value, id: u64) -> Session {
    let mut s = Session::with_settings(false, Settings::default());
    s.event(
        Event::Connected {
            generation: 1,
            id,
            username: "Player".into(),
            rank: PlayerRank::default(),
        },
        0,
    );
    s.event(
        Event::Time {
            generation: 1,
            server_ms: d["paused_since"].as_i64().unwrap_or(0),
        },
        0,
    );
    assert_eq!(on_connection(&mut s), json!(["automatch/list", {}]));
    let mut entry = d.clone();
    entry["id"] = json!(42);
    s.event(event(1, json!(["active_game", entry])), 0);
    s.input(json!({"action":"open","id":42}), 0);
    assert_eq!(
        outbound(&mut s),
        json!(["game/connect",{"game_id":42,"chat":false},3])
    );
    sync(&mut s, 1, d.clone());
    assert!(matches!(
        s.requests.as_slice(),
        [Request::Game {
            generation: 1,
            id: Some(42)
        }]
    ));
    s.requests.clear();
    s
}

fn face(s: &Session, color: u8) -> &Value {
    &s.ui
        .iter()
        .rev()
        .find(|m| m["kind"] == "clock" && m["color"] == color)
        .unwrap()["value"]
}

fn frame(s: &mut Session, kind: &str, payload: &Value, now: u64) {
    s.event(event(1, json!([format!("game/42/{kind}"), payload])), now);
}

#[test]
fn both_colors_can_open_each_clock_but_only_move_on_their_turn() {
    for (control, bank, digits, term) in [
        (
            daily()["time_control"].clone(),
            json!({"thinking_time":223_200}),
            "2d 14h",
            "Fischer 3d + 1d (max 7d)",
        ),
        (
            json!({"system":"byoyomi","main_time":86400,"periods":5,"period_time":3600}),
            json!({"thinking_time":0,"periods":3}),
            "1h 00m",
            "1d + 5 × 1h",
        ),
        (
            json!({"system":"simple","per_move":86400}),
            json!(86_400_000),
            "1d 00h",
            "1d per move",
        ),
        (
            json!({"system":"absolute","total_time":604_800}),
            json!({"thinking_time":36000}),
            "10h 00m",
            "Absolute 7d",
        ),
        (
            json!({"system":"canadian","main_time":0,"period_time":86400,"stones_per_period":10}),
            json!({"thinking_time":0,"moves_left":4,"block_time":14400}),
            "4h 00m",
            "Canadian 0s + 10 stones / 1d",
        ),
        (json!({"system":"none"}), Value::Null, "Untimed", "Untimed"),
    ] {
        let mut d = daily();
        d["time_control"] = control;
        d["time_control"]["speed"] = json!("correspondence");
        if bank.is_null() {
            d["clock"] = Value::Null;
        } else {
            d["clock"]["black_time"] = bank.clone();
            d["clock"]["white_time"] = bank;
        }
        for (id, side) in [(7, 1), (9, 2)] {
            let mut s = open(&d, id);
            let status = s.ui.last().unwrap();
            assert_eq!(status["size"], 9);
            assert_eq!(status["mine"], side);
            assert_eq!(status["local"], false);
            assert_eq!(status["untimed"], digits == "Untimed");
            assert_eq!(status["clockSystem"], d["time_control"]["system"]);
            assert!(status["terms"].as_str().unwrap().contains(term));
            assert_eq!(status["canPlay"], side == 1);
            assert_eq!(face(&s, side)["text"], digits);
            match status["clockSystem"].as_str().unwrap() {
                "fischer" => assert_eq!(s.delay(0), Some(3_599_999)),
                "byoyomi" => assert_eq!(face(&s, side)["periods"], 3),
                "canadian" => assert_eq!(face(&s, side)["moves_left"], 4),
                "none" => assert_eq!(s.delay(0), None),
                _ => (),
            }
            s.intent(Intent::Play { point: 80 }, 1);
            if side == 1 {
                assert_eq!(outbound(&mut s)[1], json!({"game_id":42,"move":"ii"}));
            } else {
                s.intent(Intent::Pass, 1);
                assert!(s.requests.is_empty());
            }
            frame(&mut s, "move", &json!({"move_number":1,"move":"ii"}), 2);
            assert_eq!(s.ui.last().unwrap()["canPlay"], side == 2);
            assert!(s.requests.is_empty());
            s.intent(Intent::Pass, 3);
            if side == 2 {
                assert_eq!(outbound(&mut s)[1], json!({"game_id":42,"move":".."}));
            } else {
                assert!(s.requests.is_empty());
            }
        }
    }
}

#[test]
fn historical_pause_metadata_does_not_lock_either_turn() {
    let mut d = daily();
    d["paused_since"] = json!(3_600_000);
    d["pauses_left_7"] = json!(1);
    for (id, playable) in [(7, true), (9, false)] {
        let mut s = open(&d, id);
        assert_eq!(s.ui.last().unwrap()["canPlay"], playable);
        assert!(s.ui.last().unwrap()["pause"].is_null());
        assert!(s.delay(0).is_some());

        let mut clock = d["clock"].clone();
        clock["paused_since"] = d["paused_since"].clone();
        frame(&mut s, "clock", &clock, 1);
        assert_eq!(s.ui.last().unwrap()["canPlay"], playable);
        assert!(s.ui.last().unwrap()["pause"].is_null());
        assert!(s.requests.is_empty());
    }
}

#[test]
fn frozen_banks_do_not_grant_or_revoke_turns_and_resume_replaces_all_reasons() {
    for (control, reason, locked) in [
        (json!({"weekend":true}), "Weekend", false),
        (json!({"vacation-7":true}), "Vacation", false),
        (json!({"paused":{"pausing_player_id":9}}), "Player", false),
        (
            json!({"vacation-9":true,"weekend":true,"paused":true}),
            "Weekend",
            false,
        ),
        (
            json!({"weekend":true,"moderator_paused":true}),
            "Moderator",
            true,
        ),
        (json!({"vacation-7":true,"system":true}), "System", true),
        (json!({"paused":true,"server":true}), "System", true),
        (json!({"weekend":true,"unexpected":true}), "Unknown", true),
        (json!({"stone-removal":true}), "Stone removal", true),
    ] {
        let mut d = daily();
        d["pause_control"] = control;
        d["paused_since"] = json!(3_600_000);
        let mut s = open(&d, 7);
        let status = s.ui.last().unwrap();
        assert_eq!(status["pause"], reason);
        assert_eq!(status["playLocked"], locked);
        assert_eq!(status["canPlay"], !locked);
        assert_eq!(s.delay(0), None);
        assert_eq!(face(&s, 1)["text"], "2d 13h");
        s.intent(Intent::Play { point: 0 }, 10);
        if locked {
            s.intent(Intent::Pass, 11);
            assert!(s.requests.is_empty());
        } else {
            let request = outbound(&mut s);
            assert_eq!(request[0], "game/move");
            assert_eq!(request[1], json!({"game_id":42,"move":"aa"}));
            frame(&mut s, "move", &json!({"move_number":1,"move":"aa"}), 12);
            assert_eq!(s.ui.last().unwrap()["canPlay"], false);
            assert_eq!(s.delay(12), None);
            assert!(s.requests.is_empty());
        }
        let mut clock = d["clock"].clone();
        clock["current_player"] = json!(if locked { 7 } else { 9 });
        clock["pause"] =
            json!({"paused":false,"paused_since":3_600_000,"pause_control":d["pause_control"]});
        clock["last_move"] = json!(3_600_000);
        clock["black_time"]["thinking_time"] = json!(7200);
        frame(&mut s, "clock", &clock, 20);
        assert!(s.ui.last().unwrap()["pause"].is_null());
        assert_eq!(s.ui.last().unwrap()["canPlay"], locked);
        assert_eq!(face(&s, 1)["text"], "2h 00m");
        assert!(s.delay(20).is_some());
        assert!(s.requests.is_empty());
    }
    let mut d = data();
    d["clock"]["pause_control"] = json!({"paused":true});
    assert!(!Game::new(&d, 7, Speed::Live, 0, 0).unwrap().my_turn());
}

#[test]
fn untimed_clock_updates_need_no_timestamp_and_depletion_never_claims_timeout() {
    let mut d = daily();
    d["time_control"] = json!({"speed":"correspondence","system":"none"});
    d["clock"] = json!({"black_player_id":7,"white_player_id":9,"current_player":7});
    let mut s = open(&d, 7);
    d["clock"]["pause"] = json!({"paused":true});
    frame(&mut s, "clock", &d["clock"], 1);
    assert_eq!(s.ui.last().unwrap()["canPlay"], false);
    assert_eq!(s.ui.last().unwrap()["pause"], "Unknown");
    d["clock"]["pause"]["paused"] = json!(false);
    frame(&mut s, "clock", &d["clock"], 2);
    assert_eq!(s.ui.last().unwrap()["canPlay"], true);
    assert_eq!(s.delay(2), None);
    assert!(s.requests.is_empty());

    let mut d = daily();
    d["time_control"] = json!({"speed":"correspondence","system":"absolute","total_time":86400});
    d["clock"]["black_time"]["thinking_time"] = json!(1);
    let mut s = open(&d, 7);
    s.wake(1000);
    assert_eq!(face(&s, 1)["text"], "00:00");
    assert_eq!(s.delay(1000), None);
    assert!(s.requests.is_empty());
    assert_eq!(s.game.as_ref().unwrap().phase, Phase::Play);
}

#[test]
fn authoritative_clocks_before_and_after_rapid_moves_win_over_projection() {
    let d = daily();
    let mut s = open(&d, 7);
    s.intent(Intent::Play { point: 0 }, 0);
    outbound(&mut s);
    let mut clock = d["clock"].clone();
    clock["last_move"] = json!(10);
    clock["current_player"] = json!(9);
    clock["black_time"]["thinking_time"] = json!(345_600);
    frame(&mut s, "clock", &clock, 10);
    assert_eq!(s.ui.last().unwrap()["clockUncertain"], true);
    frame(&mut s, "move", &json!({"move_number":1,"move":"aa"}), 11);
    assert_eq!(face(&s, 1)["text"], "4d 00h");
    assert_eq!(s.ui.last().unwrap()["clockUncertain"], false);
    frame(&mut s, "move", &json!({"move_number":2,"move":"bb"}), 12);
    assert_eq!(s.ui.last().unwrap()["canPlay"], true);
    assert_eq!(face(&s, 2)["text"], "3d 14h");
    clock["last_move"] = json!(12);
    clock["current_player"] = json!(7);
    clock["white_time"]["thinking_time"] = json!(432_000);
    clock["pause"] = json!({"paused":true,"pause_control":{"weekend":true,"system":true}});
    frame(&mut s, "clock", &clock, 13);
    frame(&mut s, "clock", &d["clock"], 14);
    assert_eq!(s.ui.last().unwrap()["canPlay"], false);
    assert_eq!(face(&s, 2)["text"], "5d 00h");
    assert_eq!(s.delay(14), None);
    clock["pause"]["paused"] = json!(false);
    frame(&mut s, "clock", &clock, 15);
    assert_eq!(s.ui.last().unwrap()["canPlay"], true);
    s.event(Event::Disconnected, 16);
    assert_eq!(s.ui.last().unwrap()["canPlay"], false);
    assert_eq!(s.ui.last().unwrap()["clockUncertain"], true);
    assert_eq!(s.delay(16), None);
    assert!(s.requests.is_empty());
}

#[test]
fn handicap_undo_scoring_and_server_result_survive_untimed_replacement() {
    let mut d = daily();
    d["rules"] = json!("chinese");
    d["width"] = json!(13);
    d["height"] = json!(13);
    d["handicap"] = json!(2);
    d["free_handicap_placement"] = json!(true);
    d["moves"] = json!(["dd"]);
    d["time_control"] = json!({"speed":"correspondence","system":"none"});
    d["clock"] = Value::Null;
    let mut s = open(&d, 7);
    assert_eq!(s.ui.last().unwrap()["handicapLeft"], 1);
    s.intent(Intent::Pass, 0);
    assert!(s.requests.is_empty());
    s.intent(Intent::Play { point: 168 }, 1);
    assert_eq!(outbound(&mut s)[1]["move"], "mm");
    frame(&mut s, "move", &json!({"move_number":2,"move":"mm"}), 2);
    assert_eq!(s.ui.last().unwrap()["turn"], 2);
    s.intent(Intent::RequestUndo { number: 2 }, 3);
    assert_eq!(outbound(&mut s)[0], "game/undo/request");
    frame(&mut s, "undo_accepted", &json!(2), 4);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    sync(&mut s, 1, d.clone());
    assert_eq!(s.ui.last().unwrap()["handicapLeft"], 1);
    assert_eq!(s.game.as_ref().unwrap().board.cells()[168], 0);
    d["moves"] = json!(["dd", "jj", "..", ".."]);
    d["phase"] = json!("stone removal");
    d["pause_control"] = json!({"stone-removal":true});
    sync(&mut s, 1, d);
    s.requests.clear();
    assert_eq!(s.ui.last().unwrap()["screen"], "scoring");
    assert_eq!(s.ui.last().unwrap()["canPlay"], false);
    assert_eq!(s.ui.last().unwrap()["canAct"], true);
    s.intent(Intent::Pass, 5);
    s.intent(Intent::Mark { point: 42 }, 6);
    assert_eq!(outbound(&mut s)[0], "game/removed_stones/set");
    frame(&mut s, "removed_stones", &json!({"all_removed":"dd"}), 7);
    assert_eq!(s.ui.last().unwrap()["score"]["markers"][42], 3);
    frame(
        &mut s,
        "removed_stones_accepted",
        &json!({"phase":"finished","winner":9,"outcome":"Resignation"}),
        8,
    );
    assert_eq!(s.ui.last().unwrap()["result"], "White wins · Resignation");
    assert_eq!(s.ui.last().unwrap()["canAct"], false);
    let record = s.assert_record(goban_core::record::GameResult::Resignation {
        winner: goban_core::record::Color::White,
    });
    assert_eq!(record.setup().black, [42, 126].into());
    assert_eq!(record.setup().to_play, goban_core::record::Color::White);
    assert_eq!(record.metadata().handicap, 2);
    assert_eq!(record.played_len(), 2);
    assert!(record.played_moves().all(|mv| mv.point.is_none()));
    assert!(matches!(
        s.requests.as_slice(),
        [Request::Game {
            generation: 1,
            id: None
        }]
    ));
    s.intent(Intent::Lobby, 9);
    assert_eq!(s.ui.last().unwrap()["size"], 19);
}

#[test]
fn scoring_board_distinguishes_missing_and_empty_proposals_and_honors_flags() {
    for (removed, stones, flag, accepted) in [
        (None, "", None, false),
        (None, "", Some(false), false),
        (None, "aa", Some(true), true),
        (Some(""), "", None, true),
        (Some("aa"), "", Some(true), false),
    ] {
        let mut d = daily();
        d["phase"] = json!("stone removal");
        if let Some(proposal) = removed {
            d["removed"] = json!(proposal);
        }
        d["players"]["black"]["accepted_stones"] = json!(stones);
        d["players"]["black"]["accepted"] = json!(flag);
        let mut s = open(&d, 7);
        assert_eq!(s.ui.last().unwrap()["accepted"], accepted);
        s.intent(Intent::BackToGames, 2);
        let roster = &s.ui.last().unwrap()["roster"];
        assert_eq!(roster["attention"], usize::from(!accepted));
    }
}

#[test]
fn correspondence_requires_supported_human_positions_and_matching_clocks() {
    let mut d = daily();
    d["width"] = json!(19);
    d["height"] = json!(19);
    d["rules"] = json!("aga");
    d["superko_algorithm"] = json!("ssk");
    assert!(
        Game::new(&d, 7, Speed::Correspondence, 0, 0)
            .unwrap()
            .my_turn()
    );
    assert!(Game::new(&d, 99, Speed::Correspondence, 0, 0).is_err());
    assert!(Game::new(&data(), 7, Speed::Correspondence, 0, 0).is_err());
    for patch in [
        json!({"height":13}),
        json!({"height":11,"width":11}),
        json!({"rengo":true}),
        json!({"rules":"nz"}),
        json!({"superko_algorithm":"psk"}),
        json!({"allow_ko":true}),
        json!({"bot_game":true}),
        json!({"players":{"black":{"id":7},"white":{"id":9,"bot":true}}}),
        json!({"players":{"black":{"id":7},"white":{"id":7}}}),
        json!({"time_control":{"speed":"correspondence","system":"other"}}),
        json!({"clock":null}),
        json!({"phase":"review"}),
        json!({"removed":"zz"}),
    ] {
        let mut invalid = d.clone();
        invalid
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(
            Game::new(&invalid, 7, Speed::Correspondence, 0, 0).is_err(),
            "{patch}"
        );
    }
    d["clock"]["white_player_id"] = json!(55);
    assert!(Game::new(&d, 7, Speed::Correspondence, 0, 0).is_err());
}
