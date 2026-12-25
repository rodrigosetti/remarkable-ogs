use super::*;
use crate::gtp::Engine;
use goban_core::{
    Board, Rules,
    record::{Color, GameRecord, GameResult, Source},
};
use std::collections::BTreeSet;

impl Session {
    /// Replay the serialized line from its root, independently of live move numbering.
    pub(crate) fn assert_record(&self, expected: GameResult) -> GameRecord {
        let original = self.finished_record().unwrap().unwrap();
        let sgf = original.to_sgf().unwrap();
        let record = GameRecord::from_sgf(sgf.as_bytes()).unwrap();
        assert_eq!(record, original);
        let meta = record.metadata();
        let game = self.current_game().unwrap();
        assert_eq!(meta.result, expected);
        assert_eq!(meta.rules, game.board.rules());
        assert_eq!(meta.size, game.board.size());
        let setup = record.setup();
        let size = meta.size;
        let mut board = Board::from_data(&json!({
            "width": size.side(), "height": size.side(),
            "rules": match meta.rules {
                Rules::Aga => "aga", Rules::Chinese => "chinese", Rules::Japanese => "japanese",
                Rules::Unsupported => unreachable!(),
            },
            "initial_state": {
                "black": size.encode_points(setup.black.iter().copied()).unwrap(),
                "white": size.encode_points(setup.white.iter().copied()).unwrap(),
            },
            "initial_player": if setup.to_play == Color::Black { "black" } else { "white" },
        }))
        .unwrap();
        for mv in record.played_moves() {
            assert_eq!(board.turn(), if mv.color == Color::Black { 1 } else { 2 });
            board.play(mv.point).unwrap();
        }
        assert_eq!(board.cells(), game.board.cells());
        assert_eq!(board.turn(), game.board.turn());
        let marks = BTreeSet::new();
        assert_eq!(
            board.count(&marks).unwrap().prisoners,
            game.board.count(&marks).unwrap().prisoners
        );
        record
    }
}

#[test]
fn gnugo_capture_and_passes_only_save_the_accepted_score() {
    let mut s = Session::with_settings(false, Settings::default());
    s.intent(Intent::Offline, 0);
    let mut game = Game::offline(2, Engine::gnugo(7), false, BoardSize::Nine);
    // A local fixture replaces the engine's nondeterministic search. Black captures A9.
    game.board
        .replay(&[Some(1), Some(0), Some(9), None, None])
        .unwrap();
    assert_eq!(game.board.cells()[0], 0);
    s.offline.as_mut().unwrap().game = Some(game);
    assert!(s.finished_record().unwrap().is_none());
    s.offline
        .as_mut()
        .unwrap()
        .game
        .as_mut()
        .unwrap()
        .begin_scoring()
        .unwrap();
    assert!(s.finished_record().unwrap().is_none());
    s.intent(Intent::Reject, 1);
    assert!(s.finished_record().unwrap().is_none());
    let game = s.offline.as_mut().unwrap().game.as_mut().unwrap();
    game.board.replay(&[Some(80), None, None]).unwrap();
    game.begin_scoring().unwrap();
    s.intent(
        Intent::Accept {
            proposal: String::new(),
        },
        2,
    );
    let record = s.assert_record(GameResult::Points {
        winner: Color::White,
        margin: 5.5,
    });
    let meta = record.metadata();
    assert_eq!(meta.source, Source::Offline);
    assert_eq!(meta.black.name, "GNU Go");
    assert_eq!(meta.white.name, "You");
    assert_eq!(meta.black.rank, None);
    assert_eq!(meta.engine_settings.as_deref(), Some("Level 7"));
    assert_eq!(meta.rules, Rules::Chinese);
    assert_eq!(meta.handicap, 0);
    assert_eq!(record.played_len(), 8);
    let sgf = record.to_sgf().unwrap();
    assert!(sgf.contains("GC[Level 7]") && sgf.contains("KM[7.5]"));
    assert!(!sgf.contains("BR["));
    assert!(sgf.ends_with(";B[ba];W[aa];B[ab];W[];B[];W[ii];B[];W[])"));
}

#[test]
fn remote_name_cannot_export_an_engine_endpoint() {
    let mut s = Session::with_settings(false, Settings::default());
    s.intent(Intent::Remote, 0);
    for name in [
        "guest@192.168.0.1:19190",
        "GNU Go on 192.168.0.1.",
        "...192.168.0.1...",
    ] {
        let engine = Engine {
            name: name.into(),
            settings: None,
        };
        s.offline.as_mut().unwrap().game = Some(Game::offline(1, engine, true, BoardSize::Nine));
        s.intent(Intent::Resign { confirmed: true }, 0);
        let record = s.assert_record(GameResult::Resignation {
            winner: Color::White,
        });
        let sgf = record.to_sgf().unwrap();
        for private in ["guest", "192.168.0.1", "19190"] {
            assert!(!sgf.contains(private), "{name}");
        }
    }
}

#[test]
fn human_resignation_requires_confirmation_and_does_not_play_the_preview() {
    let mut s = Session::with_settings(false, Settings::default());
    s.intent(Intent::Offline, 0);
    let game = Game::offline(1, Engine::gnugo(3), false, BoardSize::Nineteen);
    game.board.check(Some(60)).unwrap();
    s.offline.as_mut().unwrap().game = Some(game);
    s.intent(Intent::Resign { confirmed: false }, 0);
    assert!(s.finished_record().unwrap().is_none());
    s.intent(Intent::Resign { confirmed: true }, 1);
    let record = s.assert_record(GameResult::Resignation {
        winner: Color::White,
    });
    assert_eq!(record.played_len(), 0);
    assert_eq!(record.metadata().white.name, "GNU Go");
    s.intent(Intent::Lobby, 2);
    assert!(s.finished_record().unwrap().is_none());
}
