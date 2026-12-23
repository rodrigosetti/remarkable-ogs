use goban_core::{Board, BoardSize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const SIDES: [usize; 3] = [9, 13, 19];

fn setup(n: usize, black: &str, white: &str) -> Value {
    json!({
        "rules":"japanese", "width":n, "height":n,
        "initial_state":{"black":black,"white":white}
    })
}

#[test]
fn reject_invalid_or_rectangular_dimensions() {
    for n in [0, 1, 8, 10, 12, 14, 18, 20, usize::MAX] {
        assert!(BoardSize::new(n).is_err());
        assert!(Board::from_data(&setup(n, "", "")).is_err());
    }
    for n in SIDES {
        for m in SIDES.into_iter().filter(|&m| m != n) {
            assert!(BoardSize::from_dimensions(n, m).is_err());
            let mut data = setup(n, "", "");
            data["height"] = json!(m);
            assert!(Board::from_data(&data).is_err());
        }
    }
    for bad in [
        json!(-1),
        json!(9.5),
        json!("9"),
        Value::Null,
        json!(4_294_967_305_u64),
    ] {
        assert!(Board::from_data(&json!({"rules":"aga", "width":bad, "height":bad})).is_err());
    }
    assert!(Board::from_data(&json!({"rules":"aga", "width":9})).is_err());
}

#[test]
fn wire_coordinates_and_pass() {
    for (n, last) in [(9, 'i'), (13, 'm'), (19, 's')] {
        let size = BoardSize::new(n).unwrap();
        assert_eq!(size.side(), n);
        assert_eq!(size.area(), n * n);
        for (x, y, wire) in [
            (0, 0, "aa".to_owned()),
            (n - 1, 0, format!("{last}a")),
            (0, n - 1, format!("a{last}")),
            (n - 1, n - 1, format!("{last}{last}")),
            (8, 1, "ib".to_owned()),
        ] {
            let point = y * n + x;
            assert_eq!(size.point(x, y).unwrap(), point);
            assert_eq!(size.encode(Some(point)).unwrap(), wire);
            assert_eq!(size.decode(&wire).unwrap(), Some(point));
            assert_eq!(size.unpack(&json!(wire)).unwrap(), Some(point));
            assert_eq!(
                size.unpack(&json!([x,y,65,null,{"played_by":7}])).unwrap(),
                Some(point)
            );
            assert_eq!(size.unpack(&json!({"x":x,"y":y})).unwrap(), Some(point));
        }
        assert_eq!(size.encode(None).unwrap(), "..");
        assert_eq!(size.decode("..").unwrap(), None);
        assert_eq!(size.unpack(&json!([-1, -1, 57])).unwrap(), None);
        let proposal = size.encode_points([0, n * n - 1]).unwrap();
        assert_eq!(proposal, format!("aa{last}{last}"));
        assert_eq!(
            size.decode_points(&proposal).unwrap(),
            [0, n * n - 1].into()
        );
        assert!(size.decode_points("aa..").is_err());
    }
}

#[test]
fn off_board_points_are_rejected_before_indexing_or_wrapping() {
    for n in SIDES {
        let size = BoardSize::new(n).unwrap();
        let mut board = Board::aga(size);
        assert_eq!(board.cells().len(), n * n);
        for p in [n * n, usize::MAX] {
            assert!(size.encode(Some(p)).is_err());
            assert!(size.point(p, 0).is_err());
            assert!(size.point(0, p).is_err());
            assert!(board.check(Some(p)).is_err());
            assert!(board.play(Some(p)).is_err());
            assert!(board.replay(&[Some(p)]).is_err());
            assert_eq!(board.group(p), Vec::<usize>::new());
            assert!(board.count(&[0, p].into()).is_err());
        }
        assert_eq!(board.history(), &[]);
        assert_eq!(board.play(Some(n * n - 1)).unwrap(), [(n * n - 1, 1)]);
        let outside = char::from(b'a' + u8::try_from(n).unwrap());
        for invalid in [
            json!([0, -1]),
            json!([-1, 0]),
            json!([n, 0]),
            json!([0, n]),
            json!({"x":n,"y":0}),
            json!([4_294_967_296_u64, 0]),
            json!([0]),
            json!([0,0,0,null,{"edited":true}]),
            json!(".a"),
            json!("aa.."),
            json!(format!("{outside}a")),
            json!(format!("a{outside}")),
            json!("é"),
        ] {
            assert!(size.unpack(&invalid).is_err(), "{n}: {invalid}");
        }
        let bad = format!("{outside}a");
        assert!(Board::from_data(&setup(n, &bad, "")).is_err());
        for moves in [json!(bad), json!([[n, 0]]), json!("aaa"), json!("aéa")] {
            let mut data = setup(n, "", "");
            data["moves"] = moves;
            assert!(Board::from_data(&data).is_err());
        }
    }
}

#[test]
fn territory_excludes_dame_and_marked_empty_points_but_counts_dead_stones() {
    for n in SIDES {
        let size = BoardSize::new(n).unwrap();
        let mut board = Board::chinese(size);
        assert_eq!(board.count(&BTreeSet::new()).unwrap().territory, [0, 0]);
        let end = n * n - 1;
        // Black surrounds the top left, White the bottom right. The rest is shared.
        board
            .replay(&[Some(1), Some(end - 1), Some(n), Some(end - n)])
            .unwrap();
        let count = board.count(&BTreeSet::new()).unwrap();
        assert_eq!(count.owners.len(), n * n);
        assert_eq!(count.territory, [1, 1]);
        assert_eq!(count.stones, [2, 2]);
        assert_eq!(
            (count.owners[0], count.owners[end], count.owners[end / 2]),
            (1, 2, 0)
        );
        let neutral = board.count(&[0].into()).unwrap();
        assert_eq!(neutral.territory, [0, 1]);
        assert_eq!(neutral.owners[0], 0);
        let dead = board.count(&[end - 1, end - n].into()).unwrap();
        assert_eq!(dead.territory, [n * n - 2, 0]);
        assert_eq!(dead.stones, [2, 0]);
        assert_eq!(dead.prisoners, [2, 0]);
        assert_eq!((dead.owners[end - 1], dead.owners[end]), (0, 1));
        assert_eq!(board.cells()[end - 1], 2);
    }
}

#[test]
fn undo_eligibility_counts_placements_and_passes_but_not_setup() {
    let mut data = setup(19, "dd", "");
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
fn replay_initial_player_corner_capture_pass_and_occupied() {
    for n in SIDES {
        let mut data = setup(n, "aa", "ba");
        data["initial_player"] = json!("white");
        let last = char::from(b'a' + u8::try_from(n).unwrap() - 1);
        for moves in [
            json!([[0,1,32], [-1,-1,10], {"x":n-1,"y":0}]),
            json!(format!("ab..{last}a")),
        ] {
            data["moves"] = moves;
            let mut board = Board::from_data(&data).unwrap();
            assert_eq!(board.size().side(), n);
            assert_eq!(board.cells().len(), n * n);
            assert_eq!(board.history(), &[Some(n), None, Some(n - 1)]);
            assert_eq!(board.cells()[0], 0);
            assert_eq!(board.cells()[n - 1], 2);
            assert_eq!(board.cells()[n], 2);
            assert_eq!(board.group(n - 1), [n - 1]);
            assert!(board.play(Some(n - 1)).is_err());
            assert_eq!(board.turn(), 1);
            assert_eq!(board.play(Some(n * n - 1)).unwrap(), [(n * n - 1, 1)]);
            assert_eq!(board.history().len(), 4);
        }
    }
}

#[test]
fn edge_capture_does_not_connect_to_the_next_row() {
    for n in SIDES {
        let mut board = Board::aga(BoardSize::new(n).unwrap());
        let right = 2 * n - 1;
        let left = right + 1;
        board
            .replay(&[Some(right - n), Some(right), Some(right - 1), Some(left)])
            .unwrap();
        assert_eq!(board.group(left), [left]);
        assert_eq!(
            board.play(Some(right + n)).unwrap(),
            [(right + n, 1), (right, 0)]
        );
        assert_eq!(board.cells()[left], 2);
    }
}

#[test]
fn capture_multiple_groups_only_once() {
    for n in SIDES {
        let mut board = Board::from_data(&setup(n, "accadbcc", "aabaabcb")).unwrap();
        let mut group = board.group(1);
        group.sort_unstable();
        assert_eq!(group, [0, 1, n]);
        board.check(Some(n + 1)).unwrap();
        assert_eq!(board.cells()[1], 2);
        let mut changes = board.play(Some(n + 1)).unwrap();
        changes.sort_unstable();
        assert_eq!(changes, [(0, 0), (1, 0), (n, 0), (n + 1, 1), (n + 2, 0)]);
        assert_eq!(board.group(1), Vec::<usize>::new());
        assert_eq!(board.count(&BTreeSet::new()).unwrap().prisoners, [4, 0]);
    }
}

#[test]
fn suicide_cannot_remove_existing_chain() {
    for n in SIDES {
        let mut board = Board::from_data(&setup(n, "aa", "abcabb")).unwrap();
        assert!(board.check(Some(1)).is_err());
        assert!(board.play(Some(1)).is_err());
        assert_eq!(&board.cells()[..2], &[1, 0]);
        assert_eq!(board.turn(), 1);
        assert_eq!(board.history(), &[]);
    }
}

#[test]
fn simple_ko_survives_failed_moves_but_not_passes() {
    for n in SIDES {
        let mut data = setup(n, "ab", "aacabb");
        data["moves"] = json!("ba");
        let mut board = Board::from_data(&data).unwrap();
        assert!(board.check(Some(0)).is_err());
        assert!(board.play(Some(1)).is_err());
        assert!(board.play(Some(0)).is_err());
        assert_eq!(board.history(), &[Some(1)]);
        assert_eq!(board.play(None).unwrap(), []);
        board.play(None).unwrap();
        assert_eq!(board.play(Some(0)).unwrap(), [(0, 2), (1, 0)]);
        assert!(board.check(Some(1)).is_err());
    }
}

#[test]
fn chinese_superko_includes_setup_and_replayed_captures_but_allows_passes() {
    for n in SIDES {
        let mut data = setup(n, "ab", "aacabb");
        data["rules"] = json!("chinese");
        data["allow_superko"] = json!(false);
        data["superko_algorithm"] = json!("csk");
        data["moves"] = json!("ba....");
        let mut board = Board::from_data(&data).unwrap();
        assert!(board.check(Some(0)).unwrap_err().contains("Superko"));
        assert!(board.play(Some(0)).is_err());
        assert_eq!(&board.cells()[..2], &[0, 1]);
        assert_eq!(board.turn(), 2);
        board.play(Some(n * n - 1)).unwrap();
        board.play(None).unwrap();
        assert_eq!(board.play(Some(0)).unwrap(), [(0, 2), (1, 0)]);
        data["moves"] = json!("ba....aa");
        assert!(Board::from_data(&data).is_err());
        data["superko_algorithm"] = json!("ssk");
        data["moves"] = json!([]);
        assert!(Board::from_data(&data).is_err());
    }
}

#[test]
fn aga_allows_the_same_stones_with_the_other_player_to_move() {
    for n in SIDES {
        // Sending two, returning one: White captures aa and ba, Black retakes ca.
        let mut data = setup(n, "badacb", "abbb");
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
}

#[test]
fn aga_rejects_same_turn_repetition_even_after_passes() {
    for n in SIDES {
        let mut data = setup(n, "ab", "aacabb");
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
}

#[test]
fn snapback_is_not_ko() {
    for n in SIDES {
        let mut board = Board::from_data(&setup(n, "abca", "aacbdabb")).unwrap();
        assert_eq!(board.play(Some(1)).unwrap(), [(1, 1), (0, 0)]);
        assert_eq!(board.play(Some(0)).unwrap(), [(0, 2), (1, 0), (2, 0)]);
    }
}

#[test]
fn fixed_handicap_uses_ogs_layout_unless_server_supplies_stones() {
    for (n, low, mid, high) in [(9_usize, 2, 4, 6), (13, 3, 6, 9), (19, 3, 9, 15)] {
        let mut data = json!({"width":n,"height":n,"rules":"japanese","handicap":3});
        let board = Board::from_data(&data).unwrap();
        assert_eq!(board.turn(), 2);
        assert_eq!(board.history(), &[]);
        for p in [low * n + high, high * n + low, high * n + high] {
            assert_eq!(board.cells()[p], 1);
        }
        assert_eq!(board.cells()[low * n + low], 0);
        let center = mid * n + mid;
        for handicap in 2..=9 {
            data["handicap"] = json!(handicap);
            let fixed = Board::from_data(&data).unwrap();
            assert!(fixed.cells().iter().all(|&stone| stone <= 1));
            assert_eq!(
                fixed
                    .cells()
                    .iter()
                    .copied()
                    .map(usize::from)
                    .sum::<usize>(),
                handicap
            );
            assert_eq!(
                fixed.cells()[center],
                u8::from(matches!(handicap, 5 | 7 | 9))
            );
            assert_eq!(fixed.cells()[mid * n + low], u8::from(handicap >= 6));
            assert_eq!(fixed.cells()[low * n + mid], u8::from(handicap >= 8));
        }
        data["handicap"] = json!(7);
        data["initial_state"] = json!({"black":"aabacadaeafaga", "white":""});
        data["initial_player"] = json!("white");
        data["moves"] = json!([[mid, mid]]);
        let explicit = Board::from_data(&data).unwrap();
        assert_eq!(explicit.cells()[center], 2);
        assert_eq!(explicit.cells()[0], 1);
        assert_eq!(explicit.cells()[mid * n + low], 0);
    }
}

#[test]
fn free_handicap_counts_placements_not_alternating_moves() {
    for n in SIDES {
        let mut data = setup(n, "", "");
        data["handicap"] = json!(3);
        data["free_handicap_placement"] = json!(true);
        data["moves"] = json!([[0, 0], [n - 1, n - 1]]);
        let mut board = Board::from_data(&data).unwrap();
        assert_eq!(board.turn(), 1);
        assert!(board.play(None).is_err());
        assert_eq!(board.handicap_left(), 1);
        board.play(Some(n)).unwrap();
        for p in [0, n, n * n - 1] {
            assert_eq!(board.cells()[p], 1);
        }
        assert_eq!(board.handicap_left(), 0);
        assert_eq!(board.turn(), 2);
        board.play(None).unwrap();
        assert_eq!(board.turn(), 1);
    }
}

#[test]
fn reject_incompatible_rules_and_corrupt_positions() {
    for (key, value) in [
        ("rules", json!("ing")),
        ("allow_superko", json!(false)),
        ("allow_ko", json!(true)),
        ("allow_self_capture", json!(true)),
        ("moves", json!("aaaa")),
    ] {
        let mut data = setup(19, "", "");
        data[key] = value;
        assert!(Board::from_data(&data).is_err());
    }
    assert!(Board::from_data(&setup(19, "ss", "ss")).is_err());
    assert!(Board::from_data(&setup(19, "aaa", "")).is_err());
    assert!(Board::from_data(&setup(19, "..", "")).is_err());
}
