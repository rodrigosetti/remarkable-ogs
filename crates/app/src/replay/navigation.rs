use super::correspondence::{daily, open};
use super::*;

fn status(s: &Session) -> &Value {
    s.ui.last().unwrap()
}

fn input(s: &mut Session, mut intent: Value) {
    intent["boardToken"] = status(s)["boardToken"].clone();
    s.input(intent, 1);
}

fn account() -> Session {
    let mut s = Session::with_settings(false, Settings::default());
    s.event(connected(1), 0);
    assert_eq!(on_connection(&mut s), json!(["automatch/list", {}]));
    s
}

fn list(s: &mut Session, id: u64, mut entry: Value) {
    entry["id"] = json!(id);
    s.event(event(1, json!(["active_game", entry])), 0);
}

fn select(s: &mut Session, id: u64) {
    input(s, json!({"action":"open","id":id}));
    let token = status(s)["boardToken"].as_u64().unwrap();
    assert_eq!(
        outbound(s),
        json!(["game/connect",{"game_id":id,"chat":false},token])
    );
    assert_eq!(status(s)["canPlay"], false);
}

fn routed(s: &mut Session, generation: u64, id: Option<u64>) {
    assert!(
        matches!(s.requests.as_slice(), [Request::Game { generation: g, id: game }] if *g == generation && *game == id)
    );
    s.requests.clear();
}

fn returned_to_route(s: &mut Session, generation: u64, id: u64) {
    assert!(
        matches!(s.requests.as_slice(), [Request::Send {generation:g, frame}, Request::Game { generation: route, id: None }]
        if *g == generation && *route == generation && frame == &json!(["game/disconnect",{"game_id":id}]))
    );
    s.requests.clear();
    assert!(s.game.is_none());
}

fn returned(s: &mut Session, generation: u64, id: u64) {
    returned_to_route(s, generation, id);
    let state = status(s);
    assert_eq!(state["screen"], "lobby");
    assert_eq!(state["user"], "Player");
    assert_eq!(state["size"], 19);
    assert!(state["boardToken"].is_null() && state["score"].is_null() && state["undo"].is_null());
}

fn back(s: &mut Session, generation: u64, id: u64) {
    assert_eq!(status(s)["canBackToGames"], true);
    input(s, json!({"action":"backtogames"}));
    returned(s, generation, id);
}

fn locked(s: &mut Session, uncertain: bool) {
    assert_eq!(status(s)["pending"], true);
    assert_eq!(status(s)["uncertain"], uncertain);
    assert_eq!(status(s)["canBackToGames"], false);
    assert_eq!(status(s)["canAct"], false);
    for action in ["backtogames", "home", "lobby", "pass"] {
        input(s, json!({"action":action}));
        assert!(s.game.is_some() && s.requests.is_empty());
    }
}

#[test]
fn resume_dismisses_only_outstanding_notices_for_the_confirmed_live_board() {
    let mut s = account();
    for notice in [
        json!({"type":"gameStarted","game_id":42,"id":"start"}),
        json!({"type":"gameStarted","game_id":51,"id":"other"}),
        json!({"type":"gameStarted","game_id":42,"id":"gone"}),
        json!({"type":"delete","id":"gone"}),
        json!({"type":"challenge","game_id":42,"id":"challenge"}),
    ] {
        s.event(event(1, json!(["notification", notice])), 0);
    }
    resume(&mut s, &data());
    assert_eq!(outbound(&mut s)[0], "game/connect");
    sync(&mut s, 1, data());
    let Some(Request::Send { frame, .. }) = s.requests.pop() else {
        panic!("missing start dismissal")
    };
    assert_eq!(
        frame,
        json!(["notification/delete",{"notification_id":"start"}])
    );
    routed(&mut s, 1, Some(42));

    let mut finished = data();
    finished["phase"] = json!("finished");
    finished["winner"] = json!(9);
    finished["outcome"] = json!("Resignation");
    sync(&mut s, 1, finished);
    routed(&mut s, 1, None);
    let ended = json!(["notification",{"type":"gameEnded","game_id":42,"id":"end"}]);
    s.event(event(1, ended.clone()), 2);
    assert_eq!(
        outbound(&mut s),
        json!(["notification/delete",{"notification_id":"end"}])
    );
    s.intent(Intent::Lobby, 3);
    s.requests.clear();
    s.event(event(1, ended), 4);
    assert!(s.requests.is_empty());
}

#[test]
fn live_notices_do_not_cross_connections_or_dismiss_correspondence() {
    let notice = json!(["notification",{"type":"gameStarted","game_id":42,"id":"start"}]);
    let mut s = account();
    s.event(event(1, notice.clone()), 0);
    resume(&mut s, &data());
    assert_eq!(outbound(&mut s)[0], "game/connect");
    s.event(Event::Disconnected, 1);
    s.event(connected(2), 2);
    assert_eq!(on_connection(&mut s)[0], "game/connect");
    s.event(event(1, notice.clone()), 3);
    sync(&mut s, 2, data());
    routed(&mut s, 2, Some(42));

    let mut s = open(&daily(), 7);
    s.event(event(1, notice), 0);
    s.event(
        event(
            1,
            json!(["notification",{"type":"gameEnded","game_id":42,"id":"end"}]),
        ),
        1,
    );
    assert!(s.requests.is_empty());
}

#[test]
fn late_start_notice_does_not_replace_a_pending_move() {
    let mut s = game();
    s.intent(Intent::Play { point: 79 }, 0);
    let command = outbound(&mut s);
    s.event(
        event(
            1,
            json!(["notification",{"type":"gameStarted","game_id":42,"id":"late"}]),
        ),
        1,
    );
    assert_eq!(
        outbound(&mut s),
        json!(["notification/delete",{"notification_id":"late"}])
    );
    s.event(event(1, json!([command[2],null,{"code":"denied"}])), 2);
    assert_eq!(status(&s)["pending"], false);
    assert_eq!(status(&s)["canPlay"], true);
}

#[test]
fn either_turn_back_preserves_other_rows_and_does_not_play() {
    for player in [7, 9] {
        let mut s = open(&daily(), player);
        list(&mut s, 51, daily());
        assert_eq!(status(&s)["canPlay"], player == 7);
        input(&mut s, json!({"action":"open","id":51}));
        input(&mut s, json!({"action":"find","rated":true,"size":13}));
        back(&mut s, 1, 42);
        assert_eq!(status(&s)["roster"]["count"], 2);
        input(&mut s, json!({"action":"lobby"}));
        assert_eq!(status(&s)["screen"], "lobby");
        assert!(s.requests.is_empty());
    }
}

#[test]
fn stable_selection_and_fresh_snapshots_isolate_equal_and_different_boards() {
    for size in [9, 13, 19] {
        let mut a = daily();
        a["moves"] = json!(["aa", "bb"]);
        a["phase"] = json!("stone removal");
        a["removed"] = json!("aa");
        let mut s = open(&a, 7);
        let token = status(&s)["boardToken"].clone();
        assert_eq!(status(&s)["score"]["markers"][0], 3);
        let mut b = daily();
        b["width"] = json!(size);
        b["height"] = json!(size);
        b["game_id"] = json!(51);
        b["clock"]["game_id"] = json!(51);
        b["clock"]["current_player"] = json!(9);
        list(&mut s, 51, b.clone());
        back(&mut s, 1, 42);
        let selected = status(&s)["roster"]["rows"][1]["id"].as_u64().unwrap();
        assert_eq!(selected, 51);
        list(&mut s, 42, json!({"black":{"accepted":true}}));
        list(&mut s, 51, json!({"player_to_move":7}));
        assert_eq!(status(&s)["roster"]["rows"][0]["id"], 51);
        select(&mut s, selected);
        b["clock"]["current_player"] = json!(7);
        sync(&mut s, 1, a.clone());
        assert!(s.game.is_none());
        s.ui.clear();
        s.event(event(1, json!(["game/51/gamedata", b])), 1);
        routed(&mut s, 1, Some(51));
        assert_eq!(
            s.ui[0],
            json!({"kind":"board","size":size,"cells":vec![0;size*size],"last":-1})
        );
        assert_eq!(s.ui[1]["kind"], "clock");
        assert_eq!(s.ui[2]["kind"], "clock");
        assert_eq!(status(&s)["canPlay"], true);
        assert!(status(&s)["score"].is_null());
        assert_ne!(status(&s)["boardToken"], token);
        for frame in [
            json!(["game/42/error", {}]),
            json!(["game/42/gamedata", a]),
            json!(["game/42/phase", "finished"]),
            json!(["game/42/undo_accepted", 2]),
            json!(["game/42/move",{"move_number":1,"move":"aa"}]),
            json!(["game/51/move",{"game_id":42,"move_number":1,"move":"aa"}]),
            json!(["game/42/clock", {}]),
            json!(["game/42/removed_stones",{"all_removed":"aa"}]),
            json!([token,null,{"code":"late"}]),
            json!(["ERROR", {}]),
        ] {
            s.event(event(1, frame), 2);
        }
        for action in ["play", "pass", "resign", "backtogames"] {
            s.input(
                json!({"action":action,"boardToken":token,"point":0,"confirmed":true}),
                2,
            );
        }
        s.input(json!({"action":"pass"}), 2);
        assert_eq!(status(&s)["moveNo"], 0);
        assert_eq!(status(&s)["canPlay"], true);
        back(&mut s, 1, 51);
        select(&mut s, 42);
        sync(&mut s, 1, a);
        routed(&mut s, 1, Some(42));
        assert_eq!(status(&s)["screen"], "scoring");
        s.input(
            json!({"action":"accept","proposal":"aa","boardToken":token}),
            3,
        );
        back(&mut s, 1, 42);
    }
}

#[test]
fn invalid_removed_or_rejected_opens_never_expose_a_board() {
    let mut s = account();
    assert!(serde_json::from_value::<Intent>(json!({"action":"join","id":42})).is_err());
    input(&mut s, json!({"action":"find","rated":true,"size":9}));
    for patch in [
        json!({"players":{"black":{"id":99},"white":{"id":9}}}),
        json!({"rules":"nz"}),
        json!({"rengo":true}),
        json!({"bot_game":true}),
        json!({"height":13}),
        json!({"time_control":{"speed":"live","system":"byoyomi"}}),
        json!({"phase":"finished"}),
    ] {
        let mut bad = daily();
        bad.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        list(&mut s, 42, bad);
        input(&mut s, json!({"action":"open","id":42}));
        assert!(s.requests.is_empty());
    }
    for patch in [
        json!({"ranked":true}),
        json!({"width":13,"height":13}),
        json!({"rules":"chinese"}),
        json!({"bot_game":true}),
        json!({"players":{"black":{"id":88},"white":{"id":9}}}),
        json!({"time_control":{"speed":"live","system":"byoyomi"}}),
    ] {
        list(&mut s, 42, daily());
        select(&mut s, 42);
        let mut d = daily();
        d.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        sync(&mut s, 1, d);
        returned(&mut s, 1, 42);
    }
    list(&mut s, 42, daily());
    select(&mut s, 42);
    list(&mut s, 42, json!({"phase":"finished"}));
    returned(&mut s, 1, 42);
    sync(&mut s, 1, daily());
    assert_eq!(status(&s)["roster"]["count"], 0);
    list(&mut s, 42, daily());
    select(&mut s, 42);
    s.event(event(1, json!(["game/42/error", {}])), 2);
    returned(&mut s, 1, 42);
    assert!(!s.ui.iter().any(|m| m["kind"] == "board"));
}

#[test]
fn offline_back_clears_routing_during_open_or_play_without_rejoining() {
    for loaded in [false, true] {
        let mut s = account();
        list(&mut s, 42, daily());
        select(&mut s, 42);
        if loaded {
            sync(&mut s, 1, daily());
            routed(&mut s, 1, Some(42));
        }
        s.event(Event::Disconnected, 1);
        assert_eq!(status(&s)["canBackToGames"], true);
        input(&mut s, json!({"action":"backtogames"}));
        routed(&mut s, 1, None);
        assert_eq!(status(&s)["roster"]["state"], "stale");
        input(&mut s, json!({"action":"open","id":42}));
        s.event(connected(2), 2);
        assert_eq!(on_connection(&mut s), json!(["automatch/list", {}]));
        sync(&mut s, 1, daily());
        sync(&mut s, 2, daily());
        assert_eq!(status(&s)["screen"], "lobby");
        assert!(s.game.is_none() && s.requests.is_empty());
    }
}

#[test]
fn resume_live_by_row_is_live_only_and_cannot_abandon_even_during_reconnect() {
    let mut s = account();
    list(&mut s, 42, data());
    list(&mut s, 51, daily());
    input(&mut s, json!({"action":"live"}));
    assert_eq!(status(&s)["screen"], "live");
    let row = &status(&s)["roster"]["rows"][0];
    assert_eq!(row["opponent"], "Practice");
    let id = row["id"].as_u64().unwrap();
    input(&mut s, json!({"action":"find","rated":true,"size":9}));
    input(&mut s, json!({"action":"open","id":51}));
    select(&mut s, id);
    sync(&mut s, 1, data());
    routed(&mut s, 1, Some(42));
    s.event(Event::Disconnected, 2);
    for action in ["lobby", "backtogames", "home"] {
        input(&mut s, json!({"action":action}));
    }
    s.event(connected(2), 3);
    assert_eq!(
        on_connection(&mut s),
        json!(["game/connect",{"game_id":42,"chat":false},4])
    );
    sync(&mut s, 2, daily());
    assert_eq!(status(&s)["syncFailed"], true);
    assert_eq!(status(&s)["canAct"], false);
    input(&mut s, json!({"action":"backtogames"}));
    input(&mut s, json!({"action":"reconnect"}));
    assert_eq!(
        outbound(&mut s),
        json!(["game/connect",{"game_id":42,"chat":false},6])
    );
    sync(&mut s, 2, data());
    routed(&mut s, 2, Some(42));
    assert_eq!(status(&s)["canPlay"], true);
    assert_eq!(status(&s)["canBackToGames"], false);
}

#[test]
fn ack_duplicate_snapshot_and_unrelated_events_cannot_release_a_submission() {
    for (intent, point) in [
        (json!({"action":"play","point":0}), "aa"),
        (json!({"action":"pass"}), ".."),
    ] {
        let mut s = open(&daily(), 7);
        input(&mut s, intent);
        assert_eq!(
            outbound(&mut s),
            json!(["game/move",{"game_id":42,"move":point},4])
        );
        s.event(event(1, json!([4, null])), 2);
        sync(&mut s, 1, daily());
        s.event(event(1, json!(["game/51/error", {}])), 3);
        s.event(event(1, json!([3,null,{"code":"late"}])), 3);
        locked(&mut s, false);
        s.event(
            event(1, json!(["game/42/move",{"move_number":1,"move":point}])),
            4,
        );
        s.event(
            event(1, json!(["game/42/move",{"move_number":2,"move":"bb"}])),
            5,
        );
        assert_eq!(status(&s)["moveNo"], 2);
        assert_eq!(status(&s)["canPlay"], true);
        back(&mut s, 1, 42);
    }
    let mut s = open(&daily(), 7);
    input(&mut s, json!({"action":"pass"}));
    outbound(&mut s);
    s.event(event(1, json!([4,null,{"code":"invalid_move"}])), 2);
    assert!(status(&s)["note"].as_str().unwrap().contains("rejected"));
    assert_eq!(status(&s)["pending"], false);
    assert_eq!(status(&s)["canPlay"], true);
    back(&mut s, 1, 42);
}

fn auto_advance_game() -> (Session, u64) {
    let dir = std::env::temp_dir().join(format!("goban-{}", uuid::Uuid::new_v4()));
    let settings = Settings::in_directory(dir.clone());
    settings
        .save_preferences(&[("auto-advance".into(), true)].into())
        .unwrap();
    let mut s = Session::with_settings(false, settings);
    std::fs::remove_dir_all(dir).unwrap();
    s.event(connected(1), 0);
    let request = roster::request(&mut s, 1);
    assert_eq!(outbound(&mut s)[0], "automatch/list");
    list(&mut s, 42, daily());
    select(&mut s, 42);
    sync(&mut s, 1, daily());
    routed(&mut s, 1, Some(42));
    (s, request)
}

fn submit_move(s: &mut Session, intent: Value) -> Value {
    input(s, intent);
    let mut sent = outbound(s);
    s.event(event(1, json!([sent[2], null])), 2);
    locked(s, false);
    sent[1]["move"].take()
}

fn next_subscription(s: &mut Session, generation: u64) -> Value {
    let Some(Request::Send { frame, .. }) = s.requests.pop() else {
        panic!("expected next subscription");
    };
    returned_to_route(s, generation, 42);
    frame
}

#[test]
fn auto_advance_requires_a_confirmed_correspondence_stone() {
    for (intent, next) in [
        (json!({"action":"pass"}), true),
        (json!({"action":"play","point":0}), true),
        (json!({"action":"play","point":0}), false),
    ] {
        let (mut s, request) = auto_advance_game();
        let games = next.then(|| roster::snapshot(51)).into_iter().collect();
        roster::overview(&mut s, 1, request, games);
        let pass = intent["action"] == "pass";
        let played = submit_move(&mut s, intent);
        s.event(
            event(1, json!(["game/42/move",{"move_number":1,"move":played}])),
            3,
        );
        if pass {
            assert_eq!(status(&s)["moveNo"], 1);
            assert_eq!(status(&s)["canBackToGames"], true);
            input(&mut s, json!({"action":"backtogames"}));
        }
        if pass || !next {
            roster::request(&mut s, 1);
            returned(&mut s, 1, 42);
        } else {
            assert_eq!(
                next_subscription(&mut s, 1),
                json!(["game/connect",{"game_id":51,"chat":false},status(&s)["boardToken"]])
            );
        }
    }
}

#[test]
fn final_confirmation_does_not_auto_advance_past_the_result() {
    let (mut s, request) = auto_advance_game();
    roster::overview(&mut s, 1, request, vec![roster::snapshot(51)]);
    submit_move(&mut s, json!({"action":"play","point":0}));
    assert!(s.finished_record().unwrap().is_none());
    let mut d = daily();
    d["moves"] = json!(["aa"]);
    d["phase"] = json!("finished");
    d["winner"] = json!(7);
    d["outcome"] = json!("Timeout");
    sync(&mut s, 1, d);
    routed(&mut s, 1, None);
    let record = s.assert_record(goban_core::record::GameResult::Timeout {
        winner: goban_core::record::Color::Black,
    });
    assert_eq!(record.played_len(), 1);
    assert_eq!(
        record.metadata().source,
        goban_core::record::Source::Ogs { game_id: 42 }
    );
}

#[test]
fn reconnect_advances_only_after_both_confirmation_and_a_fresh_overview() {
    for (confirmed, overview_first) in [(false, false), (true, false), (true, true)] {
        let (mut s, request) = auto_advance_game();
        roster::overview(&mut s, 1, request, vec![roster::snapshot(51)]);
        submit_move(&mut s, json!({"action":"play","point":0}));
        s.event(Event::Disconnected, 3);
        s.event(connected(2), 4);
        let request = roster::request(&mut s, 2);
        assert_eq!(outbound(&mut s)[0], "game/connect");
        locked(&mut s, true);
        // Game 51 disappeared during the disconnect.
        let refresh = |s: &mut Session| roster::overview(s, 2, request, vec![roster::snapshot(52)]);
        if overview_first {
            refresh(&mut s);
            locked(&mut s, true);
        }
        let mut d = daily();
        if confirmed {
            d["moves"] = json!(["aa", "bb"]);
        }
        sync(&mut s, 2, d);
        if !confirmed {
            routed(&mut s, 2, Some(42));
            refresh(&mut s);
            assert!(s.requests.is_empty());
            assert_eq!(status(&s)["canPlay"], true);
            continue;
        }
        let connect = if overview_first {
            next_subscription(&mut s, 2)
        } else {
            returned(&mut s, 2, 42);
            assert_eq!(status(&s)["roster"]["refreshing"], true);
            refresh(&mut s);
            outbound(&mut s)
        };
        assert_eq!(
            connect,
            json!(["game/connect",{"game_id":52,"chat":false},status(&s)["boardToken"]])
        );
    }
}

#[test]
fn delayed_overview_cannot_advance_on_failure_partial_data_or_manual_navigation() {
    use goban_ogs::{Overview, OverviewError};

    for (manual, skipped, failed) in [(false, 0, true), (false, 1, false), (true, 0, false)] {
        let (mut s, request_id) = auto_advance_game();
        list(&mut s, 51, daily());
        let played = submit_move(&mut s, json!({"action":"play","point":0}));
        s.event(
            event(1, json!(["game/42/move",{"move_number":1,"move":played}])),
            3,
        );
        returned(&mut s, 1, 42);
        if manual {
            live(&mut s);
        }
        let result = if failed {
            Err(OverviewError::Unavailable)
        } else {
            Ok(Overview {
                games: vec![roster::snapshot(52)],
                skipped,
            })
        };
        s.event(
            Event::Overview {
                generation: 1,
                request_id,
                result,
            },
            4,
        );
        assert!(s.requests.is_empty());
        assert_eq!(status(&s)["screen"], if manual { "live" } else { "lobby" });
        if !manual {
            assert_eq!(status(&s)["roster"]["state"], "stale");
        }
    }
}

#[test]
fn lost_move_reply_reconciles_at_submitted_ply_even_after_conditional_reply() {
    for moves in [
        json!([]),
        json!(["aa"]),
        json!(["aa", "bb"]),
        json!(["bb", "aa"]),
    ] {
        let mut s = open(&daily(), 7);
        input(&mut s, json!({"action":"play","point":0}));
        assert_eq!(
            outbound(&mut s),
            json!(["game/move",{"game_id":42,"move":"aa"},4])
        );
        s.event(Event::Disconnected, 3);
        locked(&mut s, true);
        s.event(connected(2), 4);
        assert_eq!(
            on_connection(&mut s),
            json!(["game/connect",{"game_id":42,"chat":false},5])
        );
        sync(&mut s, 1, daily());
        s.event(event(1, json!([4,null,{"code":"late"}])), 5);
        locked(&mut s, true);
        let mut d = daily();
        d["moves"] = moves.clone();
        if moves.as_array().unwrap().len() == 1 {
            d["clock"]["current_player"] = json!(9);
        }
        sync(&mut s, 2, d);
        routed(&mut s, 2, Some(42));
        assert_eq!(status(&s)["moveNo"], moves.as_array().unwrap().len());
        assert_eq!(
            status(&s)["note"]
                .as_str()
                .unwrap()
                .contains("not confirmed"),
            moves[0] != "aa"
        );
        assert_eq!(status(&s)["uncertain"], false);
        back(&mut s, 2, 42);
    }
}

#[test]
fn conflicting_broadcast_stays_uncertain_until_the_new_socket_restores_history() {
    let mut s = open(&daily(), 7);
    input(&mut s, json!({"action":"play","point":0}));
    outbound(&mut s);
    s.event(
        event(1, json!(["game/42/move",{"move_number":1,"move":"bb"}])),
        2,
    );
    assert!(matches!(s.requests.pop(), Some(Request::Reconnect(1))));
    locked(&mut s, true);
    assert_eq!(status(&s)["moveNo"], 0);
    s.event(connected(2), 3);
    assert_eq!(on_connection(&mut s)[0], "game/connect");
    let mut d = daily();
    d["moves"] = json!(["bb"]);
    d["clock"]["current_player"] = json!(9);
    sync(&mut s, 2, d);
    routed(&mut s, 2, Some(42));
    assert_eq!(s.game.as_ref().unwrap().board.cells()[10], 1);
    assert!(
        status(&s)["note"]
            .as_str()
            .unwrap()
            .contains("not confirmed")
    );
    back(&mut s, 2, 42);
}

#[test]
fn failed_resync_does_not_reject_a_pass_or_resend_it() {
    let mut s = open(&daily(), 7);
    input(&mut s, json!({"action":"pass"}));
    outbound(&mut s);
    s.wake(12001);
    assert!(matches!(s.requests.pop(), Some(Request::Reconnect(1))));
    locked(&mut s, true);
    s.event(connected(2), 12002);
    assert_eq!(on_connection(&mut s)[0], "game/connect");
    s.event(event(2, json!([5,null,{"code":"unavailable"}])), 12003);
    locked(&mut s, true);
    input(&mut s, json!({"action":"reconnect"}));
    assert_eq!(
        outbound(&mut s),
        json!(["game/connect",{"game_id":42,"chat":false},7])
    );
    let mut d = daily();
    d["moves"] = json!(["..", ".."]);
    d["phase"] = json!("stone removal");
    sync(&mut s, 2, d);
    routed(&mut s, 2, Some(42));
    assert_eq!(status(&s)["screen"], "scoring");
    assert_eq!(status(&s)["note"], "Last move confirmed by OGS.");
    back(&mut s, 2, 42);
}

#[test]
fn undo_mark_accept_reject_and_resign_stay_locked_until_effect_or_resync() {
    let mut d = daily();
    d["moves"] = json!(["aa", "bb"]);
    let mut s = open(&d, 7);
    input(&mut s, json!({"action":"requestundo","number":2}));
    assert_eq!(
        outbound(&mut s),
        json!(["game/undo/request",{"game_id":42,"move_number":2},4])
    );
    locked(&mut s, false);
    s.event(
        event(
            1,
            json!(["game/42/undo_requested",{"move_number":2,"requested_by":7}]),
        ),
        2,
    );
    assert_eq!(status(&s)["undo"]["mine"], true);
    back(&mut s, 1, 42);
    d["undo_requested"] = json!(2);
    d["undo_requested_by"] = json!(9);
    let mut s = open(&d, 7);
    input(&mut s, json!({"action":"acceptundo","number":2,"count":1}));
    assert_eq!(
        outbound(&mut s),
        json!(["game/undo/accept",{"game_id":42,"move_number":2},4])
    );
    s.event(event(1, json!(["game/42/undo_accepted", 2])), 2);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    locked(&mut s, true);
    sync(&mut s, 1, daily());
    routed(&mut s, 1, Some(42));
    back(&mut s, 1, 42);

    d["phase"] = json!("stone removal");
    let mut s = open(&d, 7);
    input(&mut s, json!({"action":"mark","point":0}));
    assert_eq!(
        outbound(&mut s),
        json!(["game/removed_stones/set",{"game_id":42,"stones":"aa","removed":true},4])
    );
    s.event(
        event(1, json!(["game/42/removed_stones",{"all_removed":"bb"}])),
        2,
    );
    locked(&mut s, false);
    s.event(
        event(1, json!(["game/42/removed_stones",{"all_removed":"aabb"}])),
        3,
    );
    input(&mut s, json!({"action":"accept","proposal":"aabb"}));
    assert_eq!(
        outbound(&mut s),
        json!(["game/removed_stones/accept",{"game_id":42,"stones":"aabb","strict_seki_mode":false},5])
    );
    s.event(
        event(
            1,
            json!(["game/42/removed_stones_accepted",{"player_id":9,"stones":"aabb"}]),
        ),
        4,
    );
    locked(&mut s, false);
    s.event(Event::Disconnected, 5);
    locked(&mut s, true);
    s.event(connected(2), 6);
    assert_eq!(on_connection(&mut s)[0], "game/connect");
    d["removed"] = json!("bb");
    sync(&mut s, 2, d);
    routed(&mut s, 2, Some(42));
    assert_eq!(status(&s)["accepted"], false);
    input(&mut s, json!({"action":"reject"}));
    assert_eq!(
        outbound(&mut s),
        json!(["game/removed_stones/reject",{"game_id":42},8])
    );
    s.event(event(2, json!(["game/42/phase", "play"])), 7);
    assert!(matches!(s.requests.pop(), Some(Request::Reconnect(2))));
    locked(&mut s, true);
    s.event(connected(3), 8);
    assert_eq!(on_connection(&mut s)[0], "game/connect");
    sync(&mut s, 3, daily());
    routed(&mut s, 3, Some(42));
    input(&mut s, json!({"action":"resign","confirmed":true}));
    assert_eq!(outbound(&mut s), json!(["game/resign",{"game_id":42},11]));
    s.event(event(3, json!([11, null])), 9);
    locked(&mut s, false);
    s.event(event(3, json!(["game/42/phase", "finished"])), 10);
    assert_eq!(outbound(&mut s)[0], "game/connect");
    sync(&mut s, 3, daily());
    locked(&mut s, true);
    let mut result = daily();
    result["phase"] = json!("finished");
    result["winner"] = json!(9);
    result["outcome"] = json!("Resignation");
    sync(&mut s, 3, result);
    routed(&mut s, 3, None);
    assert_eq!(status(&s)["result"], "White wins · Resignation");
    back(&mut s, 3, 42);
    assert_eq!(status(&s)["roster"]["count"], 0);
}
