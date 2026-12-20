use goban_core::{Board, decode, encode, unpack};
use serde_json::{Value, json};

fn setup(black: &str, white: &str) -> Value {
    json!({
        "rules":"japanese", "width":19, "height":19,
        "initial_state":{"black":black,"white":white}
    })
}

#[test]
fn territory_excludes_dame_and_marked_empty_points_but_counts_dead_stones() {
    let mut board = Board::chinese();
    assert_eq!(board.count(&Default::default()).territory, [0, 0]);
    // Black surrounds A19, White surrounds T1. Everything else is shared.
    board
        .replay(&[Some(1), Some(359), Some(19), Some(341)])
        .unwrap();
    let count = board.count(&Default::default());
    assert_eq!(count.territory, [1, 1]);
    assert_eq!(count.stones, [2, 2]);
    assert_eq!(
        (count.owners[0], count.owners[360], count.owners[180]),
        (1, 2, 0)
    );
    let neutral = board.count(&[0].into());
    assert_eq!(neutral.territory, [0, 1]);
    assert_eq!(neutral.owners[0], 0);
    let dead = board.count(&[359, 341].into());
    assert_eq!(dead.territory, [359, 0]);
    assert_eq!(dead.stones, [2, 0]);
    assert_eq!(dead.prisoners, [2, 0]);
    assert_eq!((dead.owners[359], dead.owners[360]), (0, 1));
    assert_eq!(board.cells()[359], 2);
}

#[test]
fn wire_coordinates_and_pass() {
    for (point, wire) in [(0, "aa"), (18, "sa"), (342, "as"), (360, "ss"), (27, "ib")] {
        assert_eq!(encode(Some(point)), wire);
        assert_eq!(decode(wire).unwrap(), Some(point));
    }
    assert_eq!(encode(None), "..");
    assert_eq!(decode("..").unwrap(), None);
    assert_eq!(unpack(&json!([-1, -1, 57])).unwrap(), None);
    assert_eq!(
        unpack(&json!([18,0,65,null,{"played_by":7}])).unwrap(),
        Some(18)
    );
    assert_eq!(unpack(&json!({"x":0,"y":18})).unwrap(), Some(342));
    for invalid in [
        json!([0, -1]),
        json!([19, 0]),
        json!([0]),
        json!(".a"),
        json!("aa.."),
        json!("tt"),
        json!("é"),
    ] {
        assert!(unpack(&invalid).is_err());
    }
}

#[test]
fn undo_eligibility_counts_placements_and_passes_but_not_setup() {
    let mut data = setup("dd", "");
    let setup_board = Board::from_data(&data).unwrap();
    assert_eq!(setup_board.last_move_number(1), 0);
    data["free_handicap_placement"] = json!(true);
    data["handicap"] = json!(2);
    data["moves"] = json!("pp");
    let mut board = Board::from_data(&data).unwrap();
    assert_eq!(board.last_move_number(1), 1);
    assert_eq!(board.last_move_number(2), 0);
    board.play(Some(72)).unwrap();
    assert_eq!(board.last_move_number(1), 2);
    assert_eq!(board.last_move_number(2), 0);
    board.play(None).unwrap();
    assert_eq!(board.last_move_number(2), 3);
}

#[test]
fn replay_initial_player_capture_pass_and_occupied() {
    let mut data = setup("aa", "ba");
    data["initial_player"] = json!("white");
    data["moves"] = json!([[0,1,32], [-1,-1,10], {"x":18,"y":0}]);
    let mut board = Board::from_data(&data).unwrap();
    assert_eq!(board.history(), &[Some(19), None, Some(18)]);
    assert_eq!(board.cells()[0], 0);
    assert_eq!(board.cells()[18], 2);
    assert_eq!(board.cells()[19], 2);
    assert_eq!(board.group(18), [18]); // no wrap at the right edge
    assert!(board.play(Some(18)).is_err());
    assert!(board.check(Some(361)).is_err());
    assert_eq!(board.turn(), 1);
    assert_eq!(board.play(Some(360)).unwrap(), [(360, 1)]);
    assert_eq!(board.history().len(), 4);
}

#[test]
fn capture_multiple_groups_only_once() {
    let mut board = Board::from_data(&setup("accadbcc", "aabaabcb")).unwrap();
    let mut group = board.group(1);
    group.sort_unstable();
    assert_eq!(group, [0, 1, 19]);
    board.check(Some(20)).unwrap();
    assert_eq!(board.cells()[1], 2);
    let mut changes = board.play(Some(20)).unwrap();
    changes.sort_unstable();
    assert_eq!(changes, [(0, 0), (1, 0), (19, 0), (20, 1), (21, 0)]);
    assert!(board.group(1).is_empty());
    assert_eq!(board.count(&Default::default()).prisoners, [4, 0]);
}

#[test]
fn suicide_cannot_remove_existing_chain() {
    let mut board = Board::from_data(&setup("aa", "abcabb")).unwrap();
    assert!(board.check(Some(1)).is_err());
    assert!(board.play(Some(1)).is_err());
    assert_eq!(&board.cells()[..2], &[1, 0]);
    assert_eq!(board.turn(), 1);
    assert!(board.history().is_empty());
}

#[test]
fn simple_ko_survives_failed_moves_but_not_passes() {
    let mut data = setup("ab", "aacabb");
    data["moves"] = json!("ba");
    let mut board = Board::from_data(&data).unwrap();
    assert!(board.check(Some(0)).is_err());
    assert!(board.play(Some(1)).is_err());
    assert!(board.play(Some(0)).is_err());
    assert_eq!(board.history(), &[Some(1)]);
    assert!(board.play(None).unwrap().is_empty());
    board.play(None).unwrap();
    assert_eq!(board.play(Some(0)).unwrap(), [(0, 2), (1, 0)]);
    assert!(board.check(Some(1)).is_err());
}

#[test]
fn chinese_superko_includes_setup_and_replayed_captures_but_allows_passes() {
    let mut data = setup("ab", "aacabb");
    data["rules"] = json!("chinese");
    data["allow_superko"] = json!(false);
    data["superko_algorithm"] = json!("csk");
    data["moves"] = json!("ba....");
    let mut board = Board::from_data(&data).unwrap();
    assert!(board.check(Some(0)).unwrap_err().contains("Superko"));
    assert!(board.play(Some(0)).is_err());
    assert_eq!(&board.cells()[..2], &[0, 1]);
    assert_eq!(board.turn(), 2);
    board.play(Some(360)).unwrap();
    board.play(None).unwrap();
    assert_eq!(board.play(Some(0)).unwrap(), [(0, 2), (1, 0)]);
    data["moves"] = json!("ba....aa");
    assert!(Board::from_data(&data).is_err());
    data["superko_algorithm"] = json!("ssk");
    data["moves"] = json!([]);
    assert!(Board::from_data(&data).is_err());
}

#[test]
fn aga_allows_the_same_stones_with_the_other_player_to_move() {
    // Sending two, returning one: White captures aa and ba, Black retakes ca.
    let mut data = setup("badacb", "abbb");
    data["rules"] = json!("aga");
    data["superko_algorithm"] = json!("ssk");
    let initial = Board::from_data(&data).unwrap();
    data["moves"] = json!("aaca");
    let mut board = Board::from_data(&data).unwrap();
    board.check(Some(1)).unwrap();
    board.play(Some(1)).unwrap();
    assert_eq!(board.cells(), initial.cells());
    assert_eq!(board.turn(), 2);
    data["moves"] = json!("aacaba");
    assert_eq!(Board::from_data(&data).unwrap().cells(), initial.cells());
    data["superko_algorithm"] = json!("csk");
    assert!(Board::from_data(&data).is_err());
    data["rules"] = json!("chinese");
    assert!(Board::from_data(&data).unwrap_err().contains("Superko"));
}

#[test]
fn aga_rejects_same_turn_repetition_even_after_passes() {
    let mut data = setup("ab", "aacabb");
    data["rules"] = json!("aga");
    data["allow_superko"] = json!(false);
    for (player, moves) in [("black", "ba...."), ("white", "..ba....")] {
        data["initial_player"] = json!(player);
        data["moves"] = json!(moves);
        let mut board = Board::from_data(&data).unwrap();
        assert!(board.check(Some(0)).unwrap_err().contains("Superko"));
        assert!(board.play(Some(0)).unwrap_err().contains("Superko"));
        assert_eq!(board.turn(), 2);
        board.play(None).unwrap();
        data["moves"] = json!(format!("{moves}aa"));
        assert!(Board::from_data(&data).unwrap_err().contains("Superko"));
    }
}

#[test]
fn snapback_is_not_ko() {
    let mut board = Board::from_data(&setup("abca", "aacbdabb")).unwrap();
    assert_eq!(board.play(Some(1)).unwrap(), [(1, 1), (0, 0)]);
    assert_eq!(board.play(Some(0)).unwrap(), [(0, 2), (1, 0), (2, 0)]);
}

#[test]
fn fixed_handicap_uses_ogs_layout_unless_server_supplies_stones() {
    let mut data = json!({"width":19,"height":19,"rules":"japanese","handicap":3});
    let board = Board::from_data(&data).unwrap();
    assert_eq!(board.turn(), 2);
    assert!(board.history().is_empty());
    for p in [3 * 19 + 15, 15 * 19 + 3, 15 * 19 + 15] {
        assert_eq!(board.cells()[p], 1);
    }
    assert_eq!(board.cells()[3 * 19 + 3], 0);
    data["handicap"] = json!(7);
    let seven = Board::from_data(&data).unwrap();
    assert_eq!(seven.cells()[180], 1);
    assert_eq!(seven.cells()[9 * 19 + 3], 1);
    assert_eq!(seven.cells()[3 * 19 + 9], 0);
    data["initial_state"] = json!({"black":"aabacadaeafaga", "white":""});
    data["initial_player"] = json!("white");
    data["moves"] = json!("jj");
    let explicit = Board::from_data(&data).unwrap();
    assert_eq!(explicit.cells()[180], 2);
    assert_eq!(explicit.cells()[0], 1);
    assert_eq!(explicit.cells()[9 * 19 + 3], 0);
}

#[test]
fn free_handicap_counts_placements_not_alternating_moves() {
    let mut data = setup("", "");
    data["handicap"] = json!(3);
    data["free_handicap_placement"] = json!(true);
    data["moves"] = json!([[0, 0], [1, 0]]);
    let mut board = Board::from_data(&data).unwrap();
    assert_eq!(board.turn(), 1);
    assert!(board.play(None).is_err());
    board.play(Some(2)).unwrap();
    assert_eq!(&board.cells()[..3], &[1, 1, 1]);
    assert_eq!(board.turn(), 2);
    board.play(None).unwrap();
    assert_eq!(board.turn(), 1);
}

#[test]
fn reject_incompatible_rules_and_corrupt_positions() {
    for (key, value) in [
        ("rules", json!("ing")),
        ("height", json!(13)),
        ("allow_superko", json!(false)),
        ("allow_ko", json!(true)),
        ("allow_self_capture", json!(true)),
        ("moves", json!("aaaa")),
    ] {
        let mut data = setup("", "");
        data[key] = value;
        assert!(Board::from_data(&data).is_err());
    }
    assert!(Board::from_data(&setup("ss", "ss")).is_err());
    assert!(Board::from_data(&setup("aaa", "")).is_err());
}
