use goban_core::record::{
    Color, GameRecord, GameResult, Mark, Metadata, Move, NodeId, Player, Setup, Source,
};
use goban_core::{BoardSize, Rules};

const ROOT: NodeId = GameRecord::ROOT;

fn metadata(size: BoardSize, result: GameResult) -> Metadata {
    Metadata {
        black: Player {
            name: r"黒 ] \ 星".into(),
            rank: Some("3d".into()),
        },
        white: Player {
            name: "白 é".into(),
            rank: None,
        },
        played_date: "2024-02-29".into(),
        source: Source::Ogs { game_id: 987_654 },
        engine_settings: None,
        size,
        rules: Rules::Aga,
        komi: 7.5,
        handicap: 2,
        result,
    }
}

const fn play(color: Color, point: usize) -> Move {
    Move {
        color,
        point: Some(point),
    }
}

const fn pass(color: Color) -> Move {
    Move { color, point: None }
}

fn empty_setup() -> Setup {
    Setup {
        black: [].into(),
        white: [].into(),
        to_play: Color::Black,
    }
}

#[test]
fn finished_games_round_trip_on_each_size() {
    for (size, last, result, result_sgf, rules, rules_sgf, source, source_sgf) in [
        (
            BoardSize::Nine,
            "ii",
            GameResult::Points {
                winner: Color::White,
                margin: 2.5,
            },
            "W+2.5",
            Rules::Aga,
            "AGA",
            Source::Ogs { game_id: 987_654 },
            "SO[OGS]XOGSID[987654]",
        ),
        (
            BoardSize::Thirteen,
            "mm",
            GameResult::Resignation {
                winner: Color::Black,
            },
            "B+R",
            Rules::Chinese,
            "Chinese",
            Source::Offline,
            "SO[Goban Offline]",
        ),
        (
            BoardSize::Nineteen,
            "ss",
            GameResult::Timeout {
                winner: Color::White,
            },
            "W+T",
            Rules::Japanese,
            "Japanese",
            Source::Remote,
            "SO[Goban Remote]",
        ),
        (
            BoardSize::Nineteen,
            "ss",
            GameResult::Draw,
            "0",
            Rules::Aga,
            "AGA",
            Source::Ogs { game_id: 987_654 },
            "SO[OGS]XOGSID[987654]",
        ),
    ] {
        let mut meta = metadata(size, result);
        meta.rules = rules;
        meta.source = source;
        let setup = Setup {
            black: [size.point(1, 2).unwrap(), size.point(3, 2).unwrap()].into(),
            white: [size.point(2, 1).unwrap()].into(),
            to_play: Color::White,
        };
        let moves = [
            play(Color::White, size.area() - 1),
            play(Color::Black, 8),
            pass(Color::White),
            pass(Color::Black),
        ];
        let original = GameRecord::new(meta.clone(), setup.clone(), moves).unwrap();
        let output = original.to_sgf().unwrap();
        let side = size.side();
        assert_eq!(
            output,
            format!(
                r"(;FF[4]GM[1]CA[UTF-8]SZ[{side}]XGOBANPL[4]PB[黒 \] \\ 星]BR[3d]PW[白 é]DT[2024-02-29]{source_sgf}RU[{rules_sgf}]KM[7.5]HA[2]RE[{result_sgf}]PL[W]AB[bc][dc]AW[cb];W[{last}];B[ia];W[];B[])"
            )
        );
        let read = GameRecord::from_sgf(output.as_bytes()).unwrap();
        assert_eq!(read.metadata(), &meta);
        assert_eq!(read.setup(), &setup);
        assert_eq!(read.played_moves().collect::<Vec<_>>(), moves);
        assert_eq!(read.played_len(), 4);
        assert_eq!(
            read.node(read.played_end()).unwrap().movement(),
            Some(pass(Color::Black))
        );
        assert_eq!(
            GameRecord::from_sgf(read.to_sgf().unwrap().as_bytes()).unwrap(),
            read
        );
    }
}

const FINISHED: &str = concat!(
    "(;FF[4]GM[1]CA[UTF-8]SZ[9]XGOBANPL[2]PB[A]PW[B]DT[2025-12-31]SO[Goban Offline]RU[Chinese]KM[7.5]RE[B+R]PL[B]",
    r"C[開始 \] \\]CR[bc]LB[bc:角\:1\]\\]",
    "(;B[aa]C[played];W[bb]C[終局]TR[dd])",
    "(;B[ab]C[review]SQ[fg](;W[ba]MA[cb])(;W[cc]SL[ii])))",
);

#[test]
fn review_edits_and_nested_siblings_do_not_extend_the_played_line() {
    let mut record = GameRecord::from_sgf(FINISHED.as_bytes()).unwrap();
    let played = [play(Color::Black, 0), play(Color::White, 10)];
    assert_eq!(record.played_moves().collect::<Vec<_>>(), played);
    let end = record.played_end();
    let root = record.node(ROOT).unwrap();
    assert_eq!(root.annotation().comment.as_deref(), Some(r"開始 ] \"));
    assert_eq!(root.annotation().marks[&19], Mark::Circle);
    assert_eq!(root.annotation().labels[&19], r"角:1]\");
    let review = root.review_children()[0];
    assert_eq!(
        record.node(review).unwrap().movement(),
        Some(play(Color::Black, 9))
    );
    let [first, second] = record.node(review).unwrap().review_children() else {
        panic!("expected two ordered siblings")
    };
    assert_eq!(
        record.node(*first).unwrap().movement(),
        Some(play(Color::White, 1))
    );
    assert_eq!(
        record.node(*second).unwrap().movement(),
        Some(play(Color::White, 20))
    );
    let second = *second;
    let nested = record.add_review_move(second, pass(Color::Black)).unwrap();
    record.annotation_mut(nested).unwrap().comment = Some("nested\nline".into());
    let continuation = record.add_review_move(end, play(Color::Black, 80)).unwrap();
    record
        .annotation_mut(continuation)
        .unwrap()
        .marks
        .insert(80, Mark::Circle);
    record.add_review_move(end, play(Color::Black, 79)).unwrap();
    record.add_review_move(ROOT, pass(Color::Black)).unwrap();

    let output = record.to_sgf().unwrap();
    assert!(output.contains("XGOBANPL[2]"));
    assert!(output.contains("RE[B+R]"));
    assert!(output.contains(r"C[開始 \] \\]CR[bc]LB[bc:角\:1\]\\]"));
    assert!(output.ends_with(concat!(
        "(;B[aa]C[played];W[bb]C[終局]TR[dd](;B[ii]CR[ii])(;B[hi]))",
        "(;B[ab]C[review]SQ[fg](;W[ba]MA[cb])(;W[cc]SL[ii];B[]C[nested\nline]))",
        "(;B[]))",
    )));
    let restored = GameRecord::from_sgf(output.as_bytes()).unwrap();
    assert_eq!(restored, record);
    assert_eq!(restored.played_moves().collect::<Vec<_>>(), played);
    assert_eq!(restored.played_len(), 2);
    assert_eq!(
        restored.metadata().result,
        GameResult::Resignation {
            winner: Color::Black
        }
    );
    let end = restored.node(restored.played_end()).unwrap();
    assert_eq!(end.movement(), Some(played[1]));
    assert_eq!(end.played_next(), None);
    assert_eq!(end.review_children().len(), 2);
    assert_eq!(
        restored.node(end.review_children()[0]).unwrap().movement(),
        Some(play(Color::Black, 80))
    );
}

#[test]
fn root_and_final_move_can_each_have_a_sole_review_continuation() {
    for played in [vec![], vec![pass(Color::Black)]] {
        let mut record = GameRecord::new(
            metadata(BoardSize::Nine, GameResult::Draw),
            empty_setup(),
            played.iter().copied(),
        )
        .unwrap();
        record
            .add_review_move(record.played_end(), play(Color::White, 0))
            .unwrap();
        let output = record.to_sgf().unwrap();
        assert!(output.ends_with(if played.is_empty() {
            ";W[aa])"
        } else {
            ";B[];W[aa])"
        }));
        let read = GameRecord::from_sgf(output.as_bytes()).unwrap();
        assert_eq!(read, record);
        assert_eq!(read.played_moves().collect::<Vec<_>>(), played);
        let end = read.node(read.played_end()).unwrap();
        assert_eq!(end.played_next(), None);
        assert_eq!(end.review_children().len(), 1);
    }
}

#[test]
fn reads_ff4_text_and_point_lists() {
    let input = concat!(
        "( ; FF [4] GM[1] CA[UTF-8] SZ[13] XGOBANPL[1] PB[A\r\nB] PW[C\tD] ",
        "DT[2025-01-02] SO[Goban Remote] RU[Japanese] KM[-0.5] RE[W+Time] PL[W] ",
        "AB[ba:cb] C[hard\r\nline soft\\\njoin\t日本] ; W[ii] CR[ab:ac] )\n",
    );
    let record = GameRecord::from_sgf(input.as_bytes()).unwrap();
    assert_eq!(record.metadata().black.name, "A B");
    assert_eq!(record.metadata().white.name, "C D");
    assert_eq!(record.setup().black, [1, 2, 14, 15].into());
    assert_eq!(
        record.node(ROOT).unwrap().annotation().comment.as_deref(),
        Some("hard\nline softjoin 日本")
    );
    assert_eq!(
        record.node(record.played_end()).unwrap().annotation().marks,
        [(13, Mark::Circle), (26, Mark::Circle)].into()
    );
    let canonical = record.to_sgf().unwrap();
    assert!(canonical.contains("AB[ba][ca][bb][cb]"));
    assert!(canonical.contains("RE[W+T]"));
    assert_eq!(GameRecord::from_sgf(canonical.as_bytes()).unwrap(), record);
}

#[test]
fn broken_records_return_errors() {
    for (old, new) in [
        ("SZ[9]", "SZ[11]"),
        ("SZ[9]", "SZ[9:13]"),
        ("FF[4]", "FF[3]"),
        ("GM[1]", "GM[2]"),
        ("CA[UTF-8]", "CA[ISO-8859-1]"),
        ("XGOBANPL[2]", ""),
        ("XGOBANPL[2]", "XGOBANPL[3]"),
        ("XGOBANPL[2]", "XGOBANPL[-1]"),
        ("DT[2025-12-31]", "DT[2025-02-29]"),
        ("KM[7.5]", "KM[NaN]"),
        ("RE[B+R]", "RE[B+0]"),
        ("RE[B+R]", ""),
        ("PL[B]", "PL[B]AB[aa]AW[aa]"),
        ("PL[B]", "PL[B]AB[aj]"),
        ("PL[B]", "PL[B]AB[aa][aa]"),
        ("PL[B]", "PL[B]AB[cc:aa]"),
        ("PL[B]", "PL[B]XOGSID[123]"),
        ("B[aa]", "B[aa]W[ab]"),
        ("B[aa]", "B[aa]B[aa]"),
        ("B[aa]", "B[aa][ab]"),
        ("B[aa]", "AB[aa]"),
        ("B[aa]", "B[..]"),
        ("W[cc]", "W[ja]"),
        ("TR[dd]", "TR[jj]"),
        ("TR[dd]", "TR[dd]SQ[dd]"),
        ("CR[bc]", "CR[]"),
        ("(;W[ba]MA[cb])", "()"),
        ("(;W[ba]MA[cb])", "(;W[ba];B[cc]"),
        ("(;W[cc]SL[ii])", ";W[cc]SL[ii]"),
        ("SL[ii])))", "SL[ii]C[unterminated)))"),
    ] {
        assert!(
            GameRecord::from_sgf(FINISHED.replacen(old, new, 1).as_bytes()).is_err(),
            "accepted {new:?} instead of {old:?}"
        );
    }
    assert!(GameRecord::from_sgf(&[0xff]).is_err());
    for suffix in [FINISHED, ";B[aa]", "NUL\0"] {
        assert!(GameRecord::from_sgf(format!("{FINISHED}{suffix}").as_bytes()).is_err());
    }
}

#[test]
fn invalid_points_cannot_be_exported() {
    let size = BoardSize::Nine;
    let meta = metadata(size, GameResult::Draw);
    let invalid = play(Color::Black, size.area());
    assert!(GameRecord::new(meta.clone(), empty_setup(), [invalid]).is_err());
    let mut invalid_setup = empty_setup();
    invalid_setup.white.insert(size.area());
    assert!(GameRecord::new(meta.clone(), invalid_setup, []).is_err());
    let mut record = GameRecord::new(meta, empty_setup(), []).unwrap();
    assert!(record.add_review_move(ROOT, invalid).is_err());
    record
        .annotation_mut(ROOT)
        .unwrap()
        .marks
        .insert(size.area(), Mark::Cross);
    assert!(record.to_sgf().is_err());
    record.annotation_mut(ROOT).unwrap().marks.clear();
    record
        .annotation_mut(ROOT)
        .unwrap()
        .labels
        .insert(size.area(), "outside".into());
    assert!(record.to_sgf().is_err());
}
