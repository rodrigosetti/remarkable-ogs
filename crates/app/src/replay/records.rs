use super::*;
use goban_core::record::{Color, GameResult, Source};

#[test]
fn live_resume_keeps_captured_setup_and_metadata_but_not_an_uncertain_move() {
    let mut d = data();
    d["initial_state"] = json!({"black":"aa","white":"ba"});
    d["initial_player"] = json!("white");
    d["moves"] = json!(["ab", "..", "cc"]);
    d["players"]["black"]["rank"] = json!(27);
    d["players"]["white"]["username"] = json!("Wei");
    d["players"]["white"]["ratings"] = json!({"overall":{"deviation":200}});
    d["game_date"] = json!("2024-02-29");
    d["auth"] = json!("synthetic-private-value");
    d["players"]["black"]["access_token"] = json!("synthetic-token");
    d["game_name"] = json!("not public metadata");
    let mut s = Session::with_settings(false, Settings::default());
    s.event(connected(1), 0);
    resume(&mut s, &d);
    sync(&mut s, 1, d.clone());
    assert_eq!(s.game.as_ref().unwrap().board.cells()[0], 0);
    s.requests.clear();
    s.intent(Intent::Play { point: 60 }, 1);
    assert_eq!(outbound(&mut s)[1]["move"], "dd");
    assert!(s.finished_record().unwrap().is_none());
    s.event(Event::Disconnected, 2);
    s.event(connected(2), 3);
    assert_eq!(on_connection(&mut s)[0], "game/connect");
    assert!(s.finished_record().unwrap().is_none());
    d.as_object_mut().unwrap().remove("game_date");
    d["players"]["black"]
        .as_object_mut()
        .unwrap()
        .remove("rank");
    d["players"]["white"]
        .as_object_mut()
        .unwrap()
        .remove("username");
    d["phase"] = json!("finished");
    d["winner"] = json!(9);
    d["outcome"] = json!("Timeout");
    sync(&mut s, 2, d);
    let record = s.assert_record(GameResult::Timeout {
        winner: Color::White,
    });
    let meta = record.metadata();
    assert_eq!(meta.source, Source::Ogs { game_id: 42 });
    assert_eq!(meta.played_date, "2024-02-29");
    assert_eq!(meta.black.rank.as_deref(), Some("3k"));
    assert_eq!(meta.white.name, "Wei");
    assert_eq!(meta.white.rank, None);
    assert_eq!(meta.engine_settings, None);
    let sgf = record.to_sgf().unwrap();
    assert!(sgf.ends_with("RE[W+T]PL[W]AB[aa]AW[ba];W[ab];B[];W[cc])"));
    for private in [
        "synthetic-",
        "access_token",
        "not public metadata",
        "clock",
        "WR[",
    ] {
        assert!(!sgf.contains(private));
    }
}

#[test]
fn fixed_and_preplaced_handicap_have_one_root_and_an_authoritative_margin() {
    for preplaced in [false, true] {
        let mut d = correspondence::daily();
        d["handicap"] = json!(2);
        d["komi"] = json!(0.5);
        d["start_time"] = json!(if preplaced {
            1_704_067_200_000_i64
        } else {
            1_704_067_200
        });
        d["free_handicap_placement"] = json!(preplaced);
        if preplaced {
            d["initial_state"] = json!({"black":"gccg"});
            d["initial_player"] = json!("white");
        } else {
            d.as_object_mut().unwrap().remove("initial_state");
            d.as_object_mut().unwrap().remove("initial_player");
        }
        d["moves"] = json!(["aa", "bb", "..", ".."]);
        d["phase"] = json!("stone removal");
        let mut s = correspondence::open(&d, 7);
        assert!(s.finished_record().unwrap().is_none());
        s.intent(
            Intent::Accept {
                proposal: String::new(),
            },
            1,
        );
        assert_eq!(outbound(&mut s)[0], "game/removed_stones/accept");
        s.event(event(1, json!(["game/42/phase", "finished"])), 2);
        assert!(s.finished_record().unwrap().is_none());
        d["phase"] = json!("finished");
        d["winner"] = json!("white");
        d["outcome"] = json!("25.5 points");
        sync(&mut s, 1, d);
        let record = s.assert_record(GameResult::Points {
            winner: Color::White,
            margin: 25.5,
        });
        assert_eq!(record.metadata().played_date, "2024-01-01");
        assert_eq!(record.metadata().handicap, 2);
        assert_eq!(record.played_len(), 4);
        assert!(
            record
                .to_sgf()
                .unwrap()
                .ends_with("KM[0.5]HA[2]RE[W+25.5]PL[W]AB[gc][cg];W[aa];B[bb];W[];B[])")
        );
    }
}

#[test]
fn a_sparse_final_refresh_does_not_erase_the_confirmed_result() {
    let mut s = game();
    s.event(
        event(
            1,
            json!(["game/42/removed_stones_accepted", {
                "phase":"finished", "winner":7, "outcome":"1 point"
            }]),
        ),
        1,
    );
    let expected = GameResult::Points {
        winner: Color::Black,
        margin: 1.0,
    };
    let record = s.assert_record(expected);
    let mut update = data();
    update["phase"] = json!("finished");
    sync(&mut s, 1, update);
    assert_eq!(s.assert_record(expected), record);
}

#[test]
fn resignation_refresh_fills_only_compatible_missing_fields() {
    for (patch, retained) in [
        (json!({"outcome":"Resignation"}), true),
        (json!({"winner":"white"}), true),
        (json!({"winner":7}), false),
        (json!({"outcome":"Timeout"}), false),
        (json!({"outcome":"Cancellation"}), false),
        (json!({"outcome":"No Result"}), false),
    ] {
        let mut s = game();
        let mut update = data();
        update["phase"] = json!("finished");
        let mut complete = update.clone();
        complete["winner"] = json!(9);
        complete["outcome"] = json!("Resignation");
        sync(&mut s, 1, complete);
        let expected = GameResult::Resignation {
            winner: Color::White,
        };
        let original = s.assert_record(expected);
        update
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        sync(&mut s, 1, update);
        if retained {
            assert_eq!(s.assert_record(expected), original);
            assert_eq!(s.ui.last().unwrap()["result"], "White wins · Resignation");
        } else {
            assert!(s.finished_record().unwrap().is_none(), "{patch}");
        }
    }
}

#[test]
fn terminal_events_require_a_result_and_never_use_the_local_estimate() {
    for (payload, expected) in [
        (
            json!({"winner":"tie","outcome":"Jigo"}),
            Some(GameResult::Draw),
        ),
        (
            json!({"winner":7,"score":{"black":{"total":65},"white":{"total":62.5}}}),
            Some(GameResult::Points {
                winner: Color::Black,
                margin: 2.5,
            }),
        ),
        (
            json!({"winner":9,"outcome":"Resignation"}),
            Some(GameResult::Resignation {
                winner: Color::White,
            }),
        ),
        (
            json!({"winner":7,"outcome":"Stone Removal Timeout"}),
            Some(GameResult::Timeout {
                winner: Color::Black,
            }),
        ),
        (json!({"outcome":"Stone Removal Timeout"}), None),
        (json!({"winner":0,"outcome":"Cancellation"}), None),
        (json!({"outcome":"No Result"}), None),
        (json!({"winner":7}), None),
    ] {
        let mut s = game();
        s.event(event(1, json!(["game/42/phase", "stone removal"])), 1);
        assert!(s.finished_record().unwrap().is_none());
        let mut result = payload;
        result["phase"] = json!("finished");
        s.event(
            event(1, json!(["game/42/removed_stones_accepted", result])),
            2,
        );
        if let Some(expected) = expected {
            s.assert_record(expected);
        } else {
            assert!(s.finished_record().unwrap().is_none());
        }
    }
}
