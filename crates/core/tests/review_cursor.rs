use goban_core::record::{Color, GameRecord, Mark, Move, ReviewCursor};
use goban_core::{Board, BoardSize};
use std::collections::BTreeSet;

const ROOT: goban_core::record::NodeId = GameRecord::ROOT;
const KO_SETUP: &str = "AB[bc][cb][dc]AW[cc][bd][dd][ce]PL[B]";
const CAPTURE: usize = 3 * 9 + 2;
const RECAPTURE: usize = 2 * 9 + 2;

fn saved(size: usize, rules: &str, played: usize, body: &str) -> GameRecord {
    let sgf = format!(
        "(;FF[4]GM[1]CA[UTF-8]SZ[{size}]XGOBANPL[{played}]PB[B]PW[W]\
         DT[2026-01-01]SO[Goban Offline]RU[{rules}]KM[6.5]RE[B+R]{body})"
    );
    GameRecord::from_sgf(sgf.as_bytes()).unwrap()
}

fn prisoners(cursor: &ReviewCursor<'_>) -> [usize; 2] {
    cursor.position().count(&BTreeSet::new()).unwrap().prisoners
}

#[test]
fn starts_and_ends_on_all_sizes_with_handicap_and_pass() {
    for (size, far_corner) in [(9, "ii"), (13, "mm"), (19, "ss")] {
        let game = saved(
            size,
            "AGA",
            2,
            &format!("HA[2]AB[cc][gg]PL[W]C[setup];W[{far_corner}];B[]"),
        );
        let mut cursor = ReviewCursor::new(&game).unwrap();
        let initial = cursor.position().cells().to_vec();
        assert_eq!(cursor.position().size().side(), size);
        assert_eq!(cursor.position().handicap(), 2);
        assert_eq!(initial[2 * size + 2], 1);
        assert_eq!(initial[6 * size + 6], 1);
        assert_eq!(cursor.to_play(), Color::White);
        assert_eq!(cursor.current_node(), ROOT);
        assert_eq!(cursor.last_move(), None);
        assert_eq!(cursor.line_total(), 2);
        cursor.step_back();
        assert_eq!(cursor.move_number(), 0);
        assert_eq!(cursor.position().cells(), initial);

        cursor.step_forward();
        let corner = size * size - 1;
        assert_eq!(cursor.position().cells()[corner], 2);
        assert_eq!(cursor.to_play(), Color::Black);
        assert_eq!(
            cursor.last_move(),
            Some(Move {
                color: Color::White,
                point: Some(corner)
            })
        );
        let after_play = cursor.position().cells().to_vec();
        cursor.end();
        cursor.step_forward();
        assert_eq!(cursor.current_node(), game.played_end());
        assert_eq!(cursor.position().cells(), after_play);
        assert_eq!(
            cursor.last_move(),
            Some(Move {
                color: Color::Black,
                point: None
            })
        );
        assert_eq!(cursor.to_play(), Color::White);
        cursor.start();
        assert_eq!(cursor.position().cells(), initial);
        assert_eq!(cursor.to_play(), Color::White);
    }
}

#[test]
fn zero_played_moves_do_not_enter_a_saved_continuation() {
    for body in ["PL[B]C[finished]", "PL[B]C[finished];B[ii]C[analysis]"] {
        let game = saved(9, "Japanese", 0, body);
        let mut cursor = ReviewCursor::new(&game).unwrap();
        cursor.forward_ten();
        cursor.step_forward();
        cursor.back_ten();
        cursor.end();
        assert_eq!(cursor.current_node(), ROOT);
        assert_eq!(cursor.line_total(), 0);
        assert_eq!(cursor.last_move(), None);
        assert_eq!(cursor.position().cells(), &[0; 81]);
        assert!(!cursor.select_continuation(ROOT));
        if let Some(variation) = game.node(ROOT).unwrap().review_children().first().copied() {
            assert!(cursor.select_continuation(variation));
            assert_eq!(cursor.position().cells()[80], 1);
            cursor.return_to_played();
            assert_eq!(cursor.current_node(), ROOT);
            assert_eq!(cursor.position().cells(), &[0; 81]);
        }
    }
}

#[test]
fn jumps_replay_exact_prefixes_and_clamp_to_both_boundaries() {
    use std::fmt::Write as _;

    let mut body = String::from("PL[B]");
    let mut expected = vec![[0; 361]];
    for ply in 0..23u8 {
        let color = if ply % 2 == 0 { 'B' } else { 'W' };
        let mut position = *expected.last().unwrap();
        if ply == 9 {
            body.push_str(";W[]");
        } else {
            let x = ply / 2;
            let y = if color == 'B' { 0 } else { 18 };
            write!(
                body,
                ";{color}[{}{}]",
                char::from(b'a' + x),
                char::from(b'a' + y)
            )
            .unwrap();
            position[usize::from(y) * 19 + usize::from(x)] = if color == 'B' { 1 } else { 2 };
        }
        expected.push(position);
    }
    let game = saved(19, "AGA", 23, &body);
    let mut cursor = ReviewCursor::new(&game).unwrap();
    cursor.forward_ten();
    assert_eq!(cursor.move_number(), 10);
    assert_eq!(cursor.position().cells(), &expected[10]);
    assert_eq!(cursor.last_move().unwrap().point, None);
    cursor.forward_ten();
    assert_eq!(cursor.move_number(), 20);
    assert_eq!(cursor.position().cells(), &expected[20]);
    cursor.forward_ten();
    assert_eq!(cursor.position().cells(), &expected[23]);
    cursor.back_ten();
    assert_eq!(cursor.move_number(), 13);
    assert_eq!(cursor.position().cells(), &expected[13]);
    cursor.back_ten();
    assert_eq!(cursor.position().cells(), &expected[3]);
    cursor.back_ten();
    assert_eq!(cursor.position().cells(), &expected[0]);
    cursor.seek(17);
    assert_eq!(cursor.position().cells(), &expected[17]);
    cursor.seek(usize::MAX);
    assert_eq!(cursor.position().cells(), &expected[23]);
}

#[test]
fn nested_siblings_keep_captures_repetitions_and_annotations_local() {
    let game = saved(
        9,
        "Chinese",
        2,
        &format!(
            "{KO_SETUP}(;B[ii]C[played](;W[hi]C[end];B[gi]C[extra])(;W[hh]C[late fork]))\
         (;B[cd]C[capture]TR[cd](;W[]C[pass];B[aa])(;W[hh]C[nested]SQ[hh];B[aa]))\
         (;B[aa]C[sibling];W[hh];B[cd]C[sibling capture])"
        ),
    );
    let mut cursor = ReviewCursor::new(&game).unwrap();
    let choices: Vec<_> = cursor.continuations().collect();
    let [played, capture, sibling] = choices[..] else {
        panic!("expected three ordered choices")
    };
    assert_eq!(
        game.node(played).unwrap().annotation().comment.as_deref(),
        Some("played")
    );
    assert_eq!(
        game.node(capture).unwrap().annotation().marks[&CAPTURE],
        Mark::Triangle
    );
    assert_eq!(
        game.node(sibling).unwrap().annotation().comment.as_deref(),
        Some("sibling")
    );
    cursor.end();
    let played_end_cells = cursor.position().cells().to_vec();
    cursor.forward_ten();
    assert_eq!(cursor.current_node(), game.played_end());
    assert_eq!(cursor.position().cells()[78], 0);
    let extra = cursor.continuations().next().unwrap();
    assert!(cursor.select_continuation(extra));
    assert_eq!(cursor.position().cells()[78], 1);
    cursor.return_to_played();
    assert_eq!(cursor.current_node(), game.played_end());
    assert_eq!(cursor.position().cells(), played_end_cells);

    cursor.start();
    assert!(cursor.select_continuation(capture));
    assert_eq!(cursor.position().cells()[RECAPTURE], 0);
    assert_eq!(prisoners(&cursor), [1, 0]);
    cursor.step_forward();
    assert_eq!(cursor.last_move().unwrap().point, None);
    cursor.step_back();
    assert_eq!(cursor.current_node(), capture);
    let next: Vec<_> = cursor.continuations().collect();
    assert!(!cursor.select_continuation(sibling));
    assert_eq!(cursor.current_node(), capture);
    assert!(cursor.select_continuation(next[1]));
    let nested = cursor.current_node();
    assert_eq!(
        game.node(nested).unwrap().annotation().marks[&70],
        Mark::Square
    );
    cursor.end();
    let nested_cells = cursor.position().cells().to_vec();
    cursor.return_to_played();
    assert_eq!(cursor.current_node(), ROOT);
    assert_eq!(cursor.position().cells()[RECAPTURE], 2);
    assert_eq!(prisoners(&cursor), [0, 0]);
    assert!(cursor.select_continuation(sibling));
    assert_eq!(cursor.current_node(), sibling);
    assert_eq!(cursor.position().cells()[RECAPTURE], 2);
    assert_eq!(prisoners(&cursor), [0, 0]);
    cursor.end();
    // The same position in separate branches is legal and has distinct targets.
    assert_eq!(cursor.position().cells(), nested_cells);
    let sibling_end = cursor.current_node();
    assert_eq!(
        game.node(sibling_end)
            .unwrap()
            .annotation()
            .comment
            .as_deref(),
        Some("sibling capture")
    );
    cursor.back_ten();
    cursor.forward_ten();
    assert_eq!(cursor.current_node(), sibling_end);
    assert_eq!(cursor.position().cells(), nested_cells);
    cursor.start();
    assert!(cursor.select_continuation(capture));
    assert!(cursor.select_continuation(next[1]));
    assert_eq!(cursor.current_node(), nested);
    assert_eq!(cursor.position().cells()[70], 2);

    cursor.return_to_played();
    cursor.step_forward();
    let late_fork = cursor.continuations().last().unwrap();
    assert!(cursor.select_continuation(late_fork));
    assert_eq!(cursor.position().cells()[70], 2);
    cursor.return_to_played();
    assert_eq!(cursor.current_node(), played);
    assert_eq!(cursor.position().cells()[70], 0);
    cursor.step_forward();
    assert_eq!(cursor.position().cells(), played_end_cells);
}

#[test]
fn trial_reuses_annotated_prefix_and_rolls_back_illegal_or_unpublished_moves() {
    let game = saved(
        9,
        "Chinese",
        2,
        &format!("{KO_SETUP};B[ii]C[first](;W[hi]C[end])(;W[]C[pass]TR[cc])"),
    );
    let mut cursor = ReviewCursor::new(&game).unwrap();
    let prefix = [Some(80), None];
    cursor
        .save_variation(&prefix, |_| panic!("existing moves need no write"))
        .unwrap();
    assert_eq!(cursor.record(), &game);
    assert!(cursor.variation_selected());
    let branch = cursor.current_node();
    cursor.start();
    for illegal in [
        vec![Some(80), Some(80)],
        vec![Some(80), Some(81)],
        vec![Some(CAPTURE), Some(RECAPTURE)],
        vec![Some(CAPTURE), None, None, Some(RECAPTURE)],
    ] {
        cursor
            .save_variation(&illegal, |_| panic!("illegal move reached storage"))
            .unwrap_err();
        assert_eq!(cursor.move_number(), 0);
        assert_eq!(cursor.position().cells()[RECAPTURE], 2);
        assert_eq!(prisoners(&cursor), [0, 0]);
    }
    let attempt = [Some(80), None, Some(CAPTURE), None];
    cursor
        .save_variation(&attempt, |record| {
            assert_eq!(record.node(branch).unwrap().review_children().len(), 1);
            Err("no space".into())
        })
        .unwrap_err();
    assert_eq!(cursor.record(), &game);
    cursor.end();
    assert_eq!(cursor.current_node(), branch);
    cursor.start();
    cursor.save_variation(&attempt, |_| Ok(())).unwrap();
    assert_eq!(cursor.move_number(), 4);
    assert_eq!(prisoners(&cursor), [1, 0]);
    assert_eq!(cursor.last_move().unwrap().point, None);
    cursor.return_to_played();
    assert_eq!(cursor.move_number(), 1);
    assert_eq!(cursor.continuations().count(), 2);
    assert_eq!(prisoners(&cursor), [0, 0]);
    cursor.end();
    assert_eq!(cursor.current_node(), game.played_end());
    assert_eq!(cursor.record().metadata(), game.metadata());
    assert_eq!(
        cursor.record().node(branch).unwrap().annotation(),
        game.node(branch).unwrap().annotation()
    );
}

#[test]
fn shared_moves_and_passes_diverge_only_at_the_first_different_move() {
    let game = saved(
        9,
        "Chinese",
        3,
        "PL[B](;B[aa]C[played];W[];B[bb])(;B[aa]C[other];W[]TR[aa];B[cc])(;B[aa];W[];B[cc]C[third];W[dd])",
    );
    let mut cursor = ReviewCursor::new(&game).unwrap();
    assert_eq!(cursor.continuations().count(), 1);
    cursor.step_forward();
    assert_eq!(cursor.continuations().count(), 1);
    cursor.step_forward();
    let fork = cursor.current_node();
    let choices: Vec<_> = cursor.continuations().collect();
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[0], game.played_end());
    assert!(cursor.select_continuation(choices[1]));
    assert_eq!(cursor.position().history(), &[Some(0), None, Some(20)]);
    cursor.end();
    assert_eq!(cursor.last_move().unwrap().point, Some(30));
    cursor.return_to_played();
    assert_eq!(cursor.current_node(), fork);
    assert_eq!(cursor.move_number(), 2);
    cursor.start();
    cursor
        .save_variation(&[Some(0), None, Some(20), Some(30)], |_| {
            panic!("existing line")
        })
        .unwrap();
    assert_eq!(cursor.record(), &game);
    cursor.return_to_played();
    assert_eq!(cursor.current_node(), fork);

    cursor
        .save_variation(&[Some(40)], |_| Err("full".into()))
        .unwrap_err();
    assert_eq!(cursor.record(), &game);
    assert_eq!(cursor.continuations().collect::<Vec<_>>(), choices);
    cursor.save_variation(&[Some(40)], |_| Ok(())).unwrap();
    cursor.return_to_played();
    let positions = |c: &ReviewCursor<'_>| {
        c.continuations()
            .map(|id| c.record().node(id).unwrap().movement().unwrap().point)
            .collect::<Vec<_>>()
    };
    assert_eq!(positions(&cursor), [Some(10), Some(20), Some(40)]);
    let sgf = cursor.record().to_sgf().unwrap();
    assert!(sgf.contains("(;B[aa]C[played];W[];B[bb])(;B[aa]C[other];W[]TR[aa];B[cc])"));
    assert!(sgf.contains("(;B[aa];W[](;B[cc]C[third];W[dd])(;B[ee]))"));
    let reopened = GameRecord::from_sgf(sgf.as_bytes()).unwrap();
    assert_eq!(reopened.played_len(), 3);
    assert!(reopened.played_moves().eq(game.played_moves()));
    let mut after = ReviewCursor::new(&reopened).unwrap();
    after.seek(2);
    assert_eq!(positions(&after), positions(&cursor));
    after.end();
    assert_eq!(after.last_move().unwrap().point, Some(10));
}

#[test]
fn shared_prefix_can_continue_beyond_the_recorded_end() {
    let game = saved(
        9,
        "Chinese",
        1,
        "PL[B](;B[aa]C[end])(;B[aa]C[extra];W[];B[bb])",
    );
    let mut cursor = ReviewCursor::new(&game).unwrap();
    cursor.end();
    assert_eq!(cursor.current_node(), game.played_end());
    assert_eq!(cursor.selected_continuation(), None);
    let pass = cursor.continuations().next().unwrap();
    assert!(cursor.select_continuation(pass));
    cursor.end();
    assert_eq!(cursor.position().history(), &[Some(0), None, Some(10)]);
    cursor.return_to_played();
    assert_eq!(cursor.current_node(), game.played_end());
    assert_eq!(cursor.line_total(), 1);
}

#[test]
fn variation_at_setup_only_result_never_becomes_played() {
    let game = saved(13, "AGA", 0, "AB[dd][jj]PL[W]");
    let mut cursor = ReviewCursor::new(&game).unwrap();
    cursor.save_variation(&[None, Some(0)], |_| Ok(())).unwrap();
    assert_eq!(cursor.position().cells()[0], 1);
    let reopened = GameRecord::from_sgf(cursor.record().to_sgf().unwrap().as_bytes()).unwrap();
    assert_eq!(reopened.played_len(), 0);
    assert_eq!(reopened.played_end(), ROOT);
    assert_eq!(reopened.setup(), game.setup());
    let mut cursor = ReviewCursor::new(&reopened).unwrap();
    cursor.end();
    assert_eq!(cursor.move_number(), 0);
    let extra = cursor.continuations().next().unwrap();
    assert!(cursor.select_continuation(extra));
    assert_eq!(cursor.last_move().unwrap().color, Color::White);
    cursor.end();
    assert_eq!(cursor.position().cells()[0], 1);
}

#[test]
fn stone_jumps_use_only_visible_placements_on_the_selected_prefix() {
    for size in [9, 13, 19] {
        let game = saved(
            size,
            "Japanese",
            4,
            &format!(
                "{KO_SETUP};B[ia];W[ha](;B[ii];W[hi])\
                 (;B[cd];W[](;B[ee];W[ff])(;B[];W[cc];B[];W[];B[cd];W[hh]))"
            ),
        );
        let black = 3 * size + 2; // cd
        let white = 2 * size + 2; // cc
        let mut cursor = ReviewCursor::new(&game).unwrap();
        cursor.end();
        for point in [white, black, 8 * size + 7, usize::MAX] {
            cursor.jump_to_stone(point);
            assert_eq!(cursor.current_node(), game.played_end());
        }
        cursor.jump_to_stone(8);
        assert_eq!(cursor.move_number(), 1);
        assert_eq!(cursor.position().cells()[7], 0);
        cursor.step_forward();

        let saved_capture = cursor.continuations().last().unwrap();
        assert!(cursor.select_continuation(saved_capture));
        cursor.step_forward();
        let saved_pass = cursor.continuations().last().unwrap();
        assert!(cursor.select_continuation(saved_pass));
        cursor.end();
        let end = cursor.current_node();

        cursor.jump_to_stone(black);
        assert_eq!(cursor.move_number(), 9);
        assert_eq!(cursor.last_move().unwrap().point, Some(black));
        assert_eq!(cursor.position().cells()[white], 0);
        cursor.jump_to_stone(white); // Captured; do not jump to its former placement.
        assert_eq!(cursor.move_number(), 9);
        cursor.step_back();
        cursor.jump_to_stone(white);
        assert_eq!(cursor.move_number(), 6);
        assert_eq!(cursor.last_move().unwrap().color, Color::White);
        assert_eq!(cursor.position().cells()[black], 0);

        cursor.seek(4);
        cursor.jump_to_stone(black); // The replay at move 9 is still in the future.
        assert_eq!(cursor.current_node(), saved_capture);
        assert_eq!(cursor.position().cells()[white], 0);
        cursor.jump_to_stone(8);
        assert_eq!(cursor.move_number(), 1);
        assert_eq!(cursor.position().cells()[white], 2); // Setup restored.
        cursor.jump_to_stone(white);
        assert_eq!(cursor.move_number(), 1);

        cursor.step_forward();
        assert_eq!(cursor.selected_continuation(), Some(saved_capture));
        cursor.step_forward();
        cursor.step_forward();
        assert_eq!(cursor.selected_continuation(), Some(saved_pass));
        cursor.step_forward();
        assert_eq!(cursor.last_move().unwrap().point, None);
        cursor.end();
        assert_eq!(cursor.current_node(), end);
        assert!(cursor.variation_selected());
    }
}

#[test]
fn reverse_restores_simple_ko_and_prisoners_across_passes() {
    let game = saved(9, "Japanese", 4, &format!("{KO_SETUP};B[cd];W[];B[];W[cc]"));
    let mut cursor = ReviewCursor::new(&game).unwrap();
    let initial = cursor.position().cells().to_vec();
    cursor.end();
    assert_eq!(cursor.position().cells(), initial);
    assert_eq!(prisoners(&cursor), [1, 1]);
    cursor.step_back();
    assert_eq!(cursor.position().cells()[CAPTURE], 1);
    assert_eq!(cursor.position().cells()[RECAPTURE], 0);
    assert_eq!(prisoners(&cursor), [1, 0]);
    assert!(cursor.position().check(Some(RECAPTURE)).is_ok());
    cursor.seek(1);
    assert!(
        cursor
            .position()
            .check(Some(RECAPTURE))
            .unwrap_err()
            .contains("Ko")
    );
    cursor.step_back();
    assert_eq!(cursor.position().cells(), initial);
    assert_eq!(prisoners(&cursor), [0, 0]);
    cursor.step_forward();
    assert!(cursor.position().check(Some(RECAPTURE)).is_err());
}

#[test]
fn invalid_records_report_the_offending_node_without_changing_live_play() {
    let mut live = Board::aga(BoardSize::Thirteen);
    live.replay(&[Some(0), Some(12)]).unwrap();
    for (rules, branch, reason) in [
        ("Japanese", "B[cd];W[cc]", "Ko"),
        ("Chinese", "B[cd];W[];B[];W[cc]", "Superko"),
        ("AGA", "B[cd];W[];B[];W[cc]", "Superko"),
        ("Japanese", "W[ii]", "color"),
        ("Japanese", "B[bc]", "occupied"),
    ] {
        let game = saved(
            9,
            rules,
            1,
            &format!("{KO_SETUP}(;B[ii])(;{branch}C[invalid])"),
        );
        let error = ReviewCursor::new(&game).unwrap_err();
        assert!(error.reason.contains(reason), "{error}");
        assert_eq!(
            game.node(error.node)
                .unwrap()
                .annotation()
                .comment
                .as_deref(),
            Some("invalid")
        );
        assert_eq!(live.history(), &[Some(0), Some(12)]);
        assert_eq!(live.cells()[0], 1);
        assert_eq!(live.cells()[12], 2);
        assert_eq!(live.turn(), 1);
    }
    live.replay(&[Some(1)]).unwrap();
    assert_eq!(live.cells()[1], 1);
}
