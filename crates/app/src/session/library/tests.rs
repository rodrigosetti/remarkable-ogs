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
        "whiteRank":null,"date":"2026-01-03","source":"OGS","size":9,"result":"W+2.5"})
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
