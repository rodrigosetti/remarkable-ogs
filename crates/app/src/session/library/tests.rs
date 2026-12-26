use super::*;
use crate::session::Session;
use std::{env, fs, path::PathBuf};
use uuid::Uuid;

struct Games(PathBuf);

impl Games {
    fn new() -> Self {
        Self(env::temp_dir().join(Uuid::new_v4().to_string()))
    }

    fn seed(&self, day: usize, size: usize, played: usize, moves: &str) -> PathBuf {
        let dir = self.0.join("library");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("ogs-{day}.sgf"));
        fs::write(
            &path,
            format!(
                "(;FF[4]GM[1]CA[UTF-8]SZ[{size}]XGOBANPL[{played}]PB[Jun]BR[3d]PW[Lee]\
            DT[2026-01-{day:02}]SO[OGS]XOGSID[{day}]RU[Chinese]KM[7.5]RE[W+2.5]PL[B]{moves})"
            ),
        )
        .unwrap();
        path
    }

    fn session(&self) -> Session {
        Session::with_settings(false, Settings::in_directory(self.0.clone()))
    }
}

impl Drop for Games {
    fn drop(&mut self) {
        if self.0.exists() {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

fn send(session: &mut Session, intent: Value) -> Value {
    session.input(intent, 0);
    assert!(session.requests.is_empty());
    assert!(session.game.is_none() && session.offline.is_none());
    assert_eq!(session.delay(0), None);
    assert_eq!(session.ui.len(), 1, "only the destination status");
    let status = session.ui.pop().unwrap();
    assert_eq!(status["kind"], "status");
    assert_eq!(status["online"], false);
    assert_eq!(status["canPlay"], false);
    assert_eq!(status["canAct"], false);
    assert!(status.get("clockSystem").is_none());
    status
}

#[test]
fn duplicate_save_intents_do_not_review_or_publish_twice() {
    use crate::game::Game;
    use goban_core::BoardSize;

    let games = Games::new();
    let mut s = games.session();
    s.input(json!({"action":"offline"}), 0);
    let mut game = Game::offline(1, gtp::Engine::gnugo(0), false, BoardSize::Nine);
    game.finish_resignation(2);
    s.offline.as_mut().unwrap().game = Some(game);
    for _ in 0..2 {
        s.input(json!({"action":"savegame"}), 0);
        let status = s.ui.pop().unwrap();
        assert_eq!(status["screen"], "result");
        assert_eq!(status["resultSaved"], true);
        assert_eq!(status["note"], "");
        assert!(s.requests.is_empty());
    }
    assert_eq!(fs::read_dir(games.0.join("library")).unwrap().count(), 1);
    s.ui.clear();
    let review = send(&mut s, json!({"action":"reviewsavedgame"}));
    assert_eq!(review["screen"], "review");
    assert_eq!(review["result"], "W+R");
}

fn review_finished_ogs_game(games: &Games) -> Session {
    use crate::game::FIXTURE;
    use crate::session::{Intent, board::Origin};
    use goban_ogs::{Event, PlayerRank};

    let mut s = games.session();
    s.event(
        Event::Connected {
            generation: 1,
            id: 7,
            username: "Player".into(),
            rank: PlayerRank::default(),
        },
        0,
    );
    s.join(42, Origin::Automatch, 0);
    let mut finished: Value = serde_json::from_str(FIXTURE).unwrap();
    finished["phase"] = json!("finished");
    finished["winner"] = json!(7);
    finished["outcome"] = json!("Resignation");
    s.load(&finished, 0).unwrap();
    s.intent(Intent::SaveGame, 0);
    s.intent(Intent::ReviewSavedGame, 0);
    assert_eq!(s.ui.last().unwrap()["screen"], "review");
    assert_eq!(s.ui.last().unwrap()["online"], true);
    s
}

#[test]
fn saved_ogs_review_and_library_do_not_join_an_external_match() {
    use crate::session::Intent;
    use goban_ogs::Event;

    let games = Games::new();
    let mut s = review_finished_ogs_game(&games);
    for screen in ["review", "library"] {
        s.requests.clear();
        for frame in [
            json!(["automatch/entry", {"uuid":"external","size_speed_options":[
                {"size":"19x19","speed":"live","system":"fischer"}
            ]}]),
            json!(["automatch/start", {"uuid":"external","game_id":43}]),
        ] {
            s.event(
                Event::Frame {
                    generation: 1,
                    frame,
                },
                0,
            );
        }
        assert!(s.requests.is_empty(), "{screen} sent {:?}", s.requests);
        assert_eq!(s.ui.last().unwrap()["screen"], screen);
        assert!(s.ui.last().unwrap().get("boardToken").is_none());
        s.intent(Intent::BackToLibrary, 0);
    }
}

#[test]
fn connected_review_never_submits_trial_actions() {
    let games = Games::new();
    let mut s = review_finished_ogs_game(&games);
    s.requests.clear();
    for action in ["trialpass", "play", "pass", "savevariation", "mainline"] {
        s.input(json!({"action":action, "point":0}), 0);
        assert!(s.requests.is_empty(), "{action} submitted {:?}", s.requests);
        assert!(s.game.is_none() && s.offline.is_none());
        assert_eq!(s.ui.last().unwrap()["screen"], "review");
    }
    assert_eq!(
        s.ui.last().unwrap()["review"]["choices"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn stale_reviewer_keeps_the_trial_without_overwriting_another_branch() {
    let games = Games::new();
    let path = games.seed(1, 9, 1, ";B[aa]");
    let mut first = games.session();
    let mut second = games.session();
    for session in [&mut first, &mut second] {
        send(session, json!({"action":"library"}));
        send(session, json!({"action":"review","id":"ogs-1"}));
    }
    send(&mut first, json!({"action":"trialpass"}));
    let trial = send(&mut second, json!({"action":"trialstone","point":40}));
    send(&mut first, json!({"action":"savevariation"}));
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.ends_with(";B[aa];W[])"));
    let conflict = send(&mut second, json!({"action":"savevariation"}));
    assert!(
        conflict["note"]
            .as_str()
            .unwrap()
            .contains("changed elsewhere")
    );
    assert_eq!(conflict["review"], trial["review"]);
    assert_eq!(conflict["review"]["cells"][40], 2);
    assert_eq!(fs::read_to_string(path).unwrap(), saved);
}

#[test]
fn trial_keeps_its_origin_through_undo_discard_exit_and_failed_save() {
    let games = Games::new();
    let path = games.seed(1, 9, 2, "C[root];B[ba];W[aa]C[end]LB[aa:A]");
    let original = fs::read(&path).unwrap();
    let mut s = games.session();
    send(&mut s, json!({"action":"library"}));
    let end = send(&mut s, json!({"action":"review","id":"ogs-1"}));
    let mut act = |action| send(&mut s, json!({"action":action,"point":9,"step":"first"}));
    assert_eq!(act("trialback"), end);
    let capture = act("trialstone");
    assert_eq!(capture["review"]["cells"][0], 0);
    assert_eq!(capture["turn"], 2);
    assert_eq!(act("trialstone")["review"], capture["review"]);
    assert_eq!(act("trialpass")["review"]["vertex"], "pass");
    assert_eq!(act("trialback"), capture);
    assert_eq!(act("trialback"), end);
    assert_eq!(act("trialstone"), capture);
    for stale in [
        "navigate",
        "mainline",
        "play",
        "pass",
        "home",
        "discardandexit",
    ] {
        assert_eq!(act(stale), capture);
    }
    let prompt = act("backtolibrary");
    assert_eq!(prompt["review"]["confirmingExit"], true);
    assert_eq!(act("trialback"), prompt);
    assert_eq!(act("savevariation"), prompt);
    assert_eq!(act("keeptrying"), capture);
    assert_eq!(act("discardtrial"), end);
    assert_eq!(fs::read(&path).unwrap(), original);
    act("trialstone");
    let dir = games.0.join("library");
    let moved = games.0.join("moved");
    fs::rename(&dir, &moved).unwrap();
    let failed = act("savevariation");
    assert_eq!(failed["review"], capture["review"]);
    assert!(failed["note"].as_str().unwrap().contains("Try again"));
    fs::rename(moved, dir).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    let saved = act("savevariation");
    assert_eq!(saved["review"]["variation"], true);
    assert_eq!(saved["review"]["trialCount"], 0);
    assert_eq!(
        act("mainline")["review"]["choices"],
        json!([{"point":9,"actual":false,"selected":false}])
    );
    let updated = fs::read_to_string(&path).unwrap();
    assert!(updated.ends_with("C[root];B[ba];W[aa]C[end]LB[aa:A];B[ab])"));
    assert_eq!(act("trialstone"), saved);
    act("trialpass");
    act("backtolibrary");
    assert_eq!(act("discardandexit")["screen"], "library");
    assert_eq!(fs::read_to_string(path).unwrap(), updated);
}

#[test]
fn stone_jump_intent_never_changes_trials_annotations_or_saved_files() {
    let games = Games::new();
    let path = games.seed(1, 9, 2, ";B[aa];W[bb]");
    let original = fs::read(&path).unwrap();
    let mut s = games.session();
    send(&mut s, json!({"action":"library"}));
    let end = send(&mut s, json!({"action":"review","id":"ogs-1"}));
    let jump = json!({"action":"jumptostone","point":0});
    let trial = send(&mut s, json!({"action":"trialstone","point":20}));
    assert_eq!(trial["review"]["trialCount"], 1);
    assert_eq!(send(&mut s, jump.clone()), trial);
    assert_eq!(send(&mut s, json!({"action":"discardtrial"})), end);
    send(&mut s, json!({"action":"annotate"}));
    let draft = send(
        &mut s,
        json!({"action":"annotationmark","point":0,"tool":"circle"}),
    );
    assert_eq!(draft["review"]["marks"]["0"], "circle");
    assert_eq!(send(&mut s, jump.clone()), draft);
    assert_eq!(send(&mut s, json!({"action":"cancelannotation"})), end);
    let first = send(&mut s, jump);
    assert_eq!(first["moveNo"], 1);
    assert_eq!(first["review"]["last"], 0);
    assert_eq!(first["review"]["cells"][10], 0);
    assert_eq!(
        send(&mut s, json!({"action":"navigate","step":"next"})),
        end
    );
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn marked_moves_follow_the_selected_line_and_illegal_first_taps_stay_in_review() {
    let games = Games::new();
    let path = games.seed(1, 9, 2, ";B[aa](;W[])(;W[bb];B[cc])(;W[dd])");
    let original = fs::read(&path).unwrap();
    let mut s = games.session();
    send(&mut s, json!({"action":"library"}));
    let end = send(&mut s, json!({"action":"review","id":"ogs-1"}));
    let previous = json!({"action":"navigate","step":"previous"});
    let next = json!({"action":"navigate","step":"next"});
    let fork = send(&mut s, previous.clone());
    assert_eq!(
        fork["review"]["choices"],
        json!([
            {"point":null,"actual":true,"selected":true},
            {"point":10,"actual":false,"selected":false},
            {"point":30,"actual":false,"selected":false}
        ])
    );
    let illegal = send(&mut s, json!({"action":"trialstone","point":0}));
    assert_eq!(illegal["review"], fork["review"]);
    assert_ne!(illegal["note"], "");
    assert_eq!(send(&mut s, next.clone()), end);
    assert_eq!(send(&mut s, previous.clone()), fork);
    let branch = send(&mut s, json!({"action":"trialstone","point":10}));
    assert_eq!(branch["review"]["trialCount"], 0);
    assert_eq!(branch["review"]["variation"], true);
    assert_eq!(branch["review"]["last"], 10);
    let selected = send(&mut s, previous.clone());
    assert_eq!(selected["review"]["choices"][1]["selected"], true);
    assert_eq!(selected["review"]["choices"][0]["selected"], false);
    assert_eq!(send(&mut s, next.clone()), branch);
    assert_eq!(send(&mut s, next)["review"]["last"], 20);
    assert_eq!(send(&mut s, json!({"action":"mainline"})), fork);
    assert_eq!(send(&mut s, json!({"action":"trialpass"})), end);
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn identical_sibling_moves_and_passes_keep_distinct_destinations() {
    let games = Games::new();
    let path = games.seed(
        1,
        9,
        2,
        "(;B[aa];W[bb])(;B[];W[cc])(;B[aa];W[dd])(;B[];W[ee])",
    );
    let original = fs::read(&path).unwrap();
    let mut s = games.session();
    send(&mut s, json!({"action":"library"}));
    send(&mut s, json!({"action":"review","id":"ogs-1"}));
    for (action, points) in [("trialstone", [10, 30]), ("trialpass", [20, 40])] {
        for point in points {
            let fork = send(&mut s, json!({"action":"navigate","step":"first"}));
            assert_eq!(fork["review"]["choices"].as_array().unwrap().len(), 2);
            let branch = send(&mut s, json!({"action":action,"point":0}));
            assert_eq!(branch["moveNo"], 1);
            assert_eq!(branch["review"]["trialCount"], 0);
            let choices = &branch["review"]["choices"];
            assert_eq!(choices[0]["point"], points[0]);
            assert_eq!(choices[1]["point"], points[1]);
            assert_eq!(choices[0]["actual"], action == "trialstone");
            let leaf = send(&mut s, json!({"action":"trialstone","point":point}));
            assert_eq!(leaf["review"]["last"], point);
            assert_eq!(leaf["review"]["variation"], point != 10);
            assert_eq!(leaf["review"]["trialCount"], 0);
            send(&mut s, json!({"action":"navigate","step":"previous"}));
            assert_eq!(
                send(&mut s, json!({"action":"navigate","step":"next"})),
                leaf
            );
        }
    }
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn library_open_failure_stays_visible_during_ogs_reconnect() {
    use crate::session::Intent;
    use goban_ogs::Event;

    let games = Games::new();
    let mut s = review_finished_ogs_game(&games);
    s.intent(Intent::BackToLibrary, 0);
    s.event(Event::Disconnected, 0);
    fs::remove_file(games.0.join("library/ogs-42.sgf")).unwrap();
    s.input(json!({"action":"review","id":"ogs-42"}), 0);
    let status = s.ui.last().unwrap();
    assert_eq!(status["screen"], "library");
    assert_eq!(status["online"], false);
    assert_eq!(status["note"], OPEN_ERROR);
}

#[test]
fn empty_then_paged_same_names_recover_on_the_same_page() {
    let games = Games::new();
    let mut s = games.session();
    let empty = send(&mut s, json!({"action":"library"}));
    assert_eq!(empty["screen"], "library");
    assert_eq!(empty["library"]["rows"], json!([]));
    assert_eq!(send(&mut s, json!({"action":"home"}))["screen"], "signin");
    for day in 4..=11 {
        games.seed(day, 9, 0, "");
    }
    let broken = games.seed(3, 9, 1, ";B[aa]");
    games.seed(2, 13, 1, ";B[mm]");
    games.seed(1, 19, 1, ";B[ss]");
    let first = send(&mut s, json!({"action":"library"}));
    assert_eq!(first["library"]["pages"], 2);
    assert_eq!(first["library"]["rows"][0]["id"], "ogs-11");
    assert_eq!(first["library"]["rows"][7]["date"], "2026-01-04");
    let page = send(&mut s, json!({"action":"page","page":99}));
    let rows = &page["library"]["rows"];
    assert_eq!(page["library"]["page"], 1);
    assert_eq!(
        rows[0],
        json!({"id":"ogs-3","black":"Jun","blackRank":"3d","white":"Lee",
        "whiteRank":null,"date":"2026-01-03","source":"OGS","size":9,"result":"W+2.5","selected":false})
    );
    fs::write(broken, "truncated").unwrap();
    for id in ["ogs-3", "ogs-11", "../outside"] {
        let failed = send(&mut s, json!({"action":"review","id":id}));
        assert_eq!(failed["screen"], "library");
        assert_eq!(failed["library"], page["library"]);
        assert_eq!(failed["note"], OPEN_ERROR);
    }
    for (slot, size) in [(1, 13), (2, 19)] {
        let review = send(&mut s, json!({"action":"review","id":rows[slot]["id"]}));
        assert_eq!(review["size"], size);
        assert_eq!(review["review"]["last"], size * size - 1);
        assert_eq!(review["note"], "");
        assert_eq!(send(&mut s, json!({"action":"backtolibrary"})), page);
    }
    assert_eq!(send(&mut s, json!({"action":"page","page":0})), first);
    send(&mut s, json!({"action":"home"}));
    s.input(json!({"action":"offline"}), 1);
    assert_eq!(s.ui.last().unwrap()["screen"], "offline");
}

#[test]
fn delete_requires_confirmation_and_ignores_stale_intents() {
    let games = Games::new();
    for day in 1..=9 {
        games.seed(day, 9, 0, "");
    }
    let mut s = games.session();
    for action in [
        "library",
        "confirmdelete",
        "selectgames",
        "requestdelete",
        "confirmdelete",
    ] {
        assert_eq!(send(&mut s, json!({"action":action}))["screen"], "library");
    }
    send(&mut s, json!({"action":"toggleselection","id":"ogs-9"}));
    send(&mut s, json!({"action":"page","page":1}));
    send(&mut s, json!({"action":"toggleselection","id":"ogs-8"}));
    assert_eq!(
        send(&mut s, json!({"action":"review","id":"ogs-1"}))["screen"],
        "library"
    );
    send(&mut s, json!({"action":"requestdelete"}));
    for intent in [
        json!({"action":"toggleselection","id":"ogs-1"}),
        json!({"action":"page","page":0}),
        json!({"action":"home"}),
    ] {
        let status = send(&mut s, intent);
        assert_eq!(status["library"]["page"], 1);
        assert_eq!(status["library"]["confirmation"], "Delete Jun vs Lee?");
    }
    send(&mut s, json!({"action":"canceldelete"}));
    send(&mut s, json!({"action":"confirmdelete"}));
    assert_eq!(fs::read_dir(games.0.join("library")).unwrap().count(), 9);

    send(&mut s, json!({"action":"requestdelete"}));
    let status = send(&mut s, json!({"action":"confirmdelete"}));
    assert_eq!(status["library"]["page"], 0);
    assert_eq!(status["note"], "Deleted 1 saved game.");
    for day in 1..=9 {
        assert_eq!(
            games.0.join(format!("library/ogs-{day}.sgf")).exists(),
            day != 9
        );
    }
}

#[test]
fn one_snapshot_per_jump_restores_pass_and_capture_and_rejects_play() {
    let games = Games::new();
    games.seed(1, 9, 3, ";B[aa];W[bb];B[aa]");
    games.seed(
        2,
        9,
        13,
        ";B[ba];W[aa];B[ab];W[];B[cc];W[dd];B[ee];W[ff];B[gg];W[hh];B[ii];W[ai];B[ia];W[bc]",
    );
    let mut s = games.session();
    send(&mut s, json!({"action":"library"}));
    let illegal = send(&mut s, json!({"action":"review","id":"ogs-1"}));
    assert_eq!(illegal["note"], OPEN_ERROR);
    let end = send(&mut s, json!({"action":"review","id":"ogs-2"}));
    assert_eq!(end["screen"], "review");
    assert_eq!(end["moveNo"], 13);
    assert_eq!(end["review"]["total"], 13);
    assert_eq!(end["review"]["vertex"], "J9");
    assert_eq!(
        end["review"]["cells"][19], 0,
        "not the analysis continuation"
    );
    for action in ["play", "pass", "login", "offline", "remote", "home"] {
        assert_eq!(send(&mut s, json!({"action":action,"point":0})), end);
    }
    let mut step = |step| send(&mut s, json!({"action":"navigate","step":step}));
    assert_eq!(step("next"), end);
    let capture = step("backten");
    assert_eq!(capture["moveNo"], 3);
    assert_eq!(capture["turn"], 2);
    assert_eq!(capture["review"]["cells"][0], 0);
    assert_eq!(capture["review"]["last"], 9);
    let pass = step("next");
    assert_eq!(pass["turn"], 1);
    assert_eq!(pass["review"]["vertex"], "pass");
    assert_eq!(pass["review"]["last"], Value::Null);
    assert_eq!(step("previous"), capture);
    assert_eq!(step("previous")["review"]["cells"][0], 2);
    let first = step("first");
    assert_eq!(first["moveNo"], 0);
    assert_eq!(first["review"]["vertex"], Value::Null);
    assert_eq!(step("previous"), first);
    assert_eq!(step("forwardten")["moveNo"], 10);
    assert_eq!(step("forwardten"), end);
    assert_eq!(step("first"), first);
    assert_eq!(step("last"), end);
}

#[test]
fn annotation_save_targets_selected_node_and_rolls_back_failed_publication() {
    let games = Games::new();
    let path = games.seed(
        1,
        9,
        2,
        "C[Setup];B[bb](;W[cc]C[Played])(;W[dd]C[Before]TR[dd]LB[dd:A])(;W[ee]C[Sibling])",
    );
    let original = fs::read(&path).unwrap();
    let mut expected = goban_core::record::GameRecord::from_sgf(&original).unwrap();
    let fork = expected
        .node(goban_core::record::GameRecord::ROOT)
        .unwrap()
        .played_next()
        .unwrap();
    let branch = expected.node(fork).unwrap().review_children()[0];
    let mut s = games.session();
    let mut send = |intent| send(&mut s, intent);
    send(json!({"action":"library"}));
    send(json!({"action":"review","id":"ogs-1"}));
    send(json!({"action":"navigate","step":"previous"}));
    let position = send(json!({"action":"trialstone","point":30}));
    assert_eq!(position["review"]["comment"], "Before");
    assert_eq!(position["review"]["cells"][10], 1);
    assert_eq!(position["review"]["cells"][30], 2);
    send(json!({"action":"annotate"}));
    for (point, tool) in [(10, "circle"), (30, "square"), (40, "cross")] {
        send(json!({"action":"annotationmark","point":point,"tool":tool}));
    }
    let marks = json!({"10":"circle","30":"square","40":"cross"});
    // Navigation and stale play intents cannot change which node owns the draft.
    for intent in [
        json!({"action":"annotationmark","point":81,"tool":"circle"}),
        json!({"action":"trialstone","point":40}),
        json!({"action":"trialpass"}),
        json!({"action":"navigate","step":"first"}),
        json!({"action":"backtolibrary"}),
        json!({"action":"mainline"}),
    ] {
        let status = send(intent);
        assert_eq!(status["screen"], "review");
        assert_eq!(status["moveNo"], 2);
        assert_eq!(status["review"]["trialCount"], 0);
        assert_eq!(status["review"]["cells"], position["review"]["cells"]);
        assert_eq!(status["review"]["marks"], marks);
    }
    let failed = send(json!({"action":"saveannotation","comment":"Cannot encode \0"}));
    assert_eq!(failed["note"], ANNOTATION_ERROR);
    assert_eq!(failed["review"]["annotating"], true);
    assert_eq!(failed["review"]["marks"], marks);
    assert_eq!(fs::read(&path).unwrap(), original);
    let input = "囲碁\t[ko] \\\r\nSecond line";
    let stored = "囲碁 [ko] \\\nSecond line";
    let saved = send(json!({"action":"saveannotation","comment":input}));
    assert_eq!(saved["review"]["comment"], stored);
    assert_eq!(saved["review"]["marks"], marks);
    assert_eq!(saved["review"]["cells"], position["review"]["cells"]);
    assert_eq!(saved["review"]["variation"], true);
    let annotation = expected.annotation_mut(branch).unwrap();
    annotation.comment = Some(stored.into());
    annotation.marks = [(10, Mark::Circle), (30, Mark::Square), (40, Mark::Cross)].into();
    assert_eq!(
        goban_core::record::GameRecord::from_sgf(&fs::read(&path).unwrap()).unwrap(),
        expected
    );

    send(json!({"action":"annotate"}));
    send(json!({"action":"annotationmark","point":10,"tool":"circle"}));
    let canceled = send(json!({"action":"cancelannotation"}));
    assert_eq!(canceled["review"]["marks"], marks);
    send(json!({"action":"annotate"}));
    send(json!({"action":"annotationmark","point":10,"tool":"erase"}));
    let cleared = send(json!({"action":"saveannotation","comment":""}));
    assert_eq!(cleared["note"], "");
    assert_eq!(cleared["review"]["comment"], "");
    assert_eq!(
        cleared["review"]["marks"],
        json!({"30":"square","40":"cross"})
    );
    let annotation = expected.annotation_mut(branch).unwrap();
    annotation.comment = None;
    annotation.marks.remove(&10);
    assert_eq!(
        goban_core::record::GameRecord::from_sgf(&fs::read(&path).unwrap()).unwrap(),
        expected
    );
}
