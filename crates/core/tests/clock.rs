use goban_core::{Clock, Display, PauseReason, duration};
use serde_json::{Value, json};

const SERVER: i64 = 1_700_000_000_000;

fn snapshot() -> Value {
    json!({
        "black_player_id":17, "white_player_id":34, "current_player":17,
        "last_move":SERVER, "expiration":SERVER+16002,
        "black_time":{"thinking_time":1.002,"periods":3,"period_time":5},
        "white_time":{"thinking_time":3661,"periods":2,"period_time":5}
    })
}

fn clock(wire: &Value, server: i64, mono: u64) -> Clock {
    let tc = json!({"system":"byoyomi","main_time":3661,"period_time":5,"periods":3});
    Clock::from_wire(wire, &tc, server, mono).unwrap()
}

fn face(text: &str, periods: u32, overtime: bool) -> Display {
    Display {
        text: text.into(),
        periods,
        overtime,
        moves_left: None,
    }
}

#[test]
fn rounding_and_wakeups_cross_main_time_and_each_period() {
    let clock = clock(&snapshot(), SERVER, 0);
    assert_eq!(clock.active(), 1);
    assert_eq!(clock.display(1, 0), face("00:02", 3, false));
    assert_eq!(clock.next_ms(0), Some(1));
    assert_eq!(clock.display(1, 1), face("00:01", 3, false));
    assert_eq!(clock.next_ms(1), Some(1000));
    assert_eq!(clock.display(1, 1001), face("00:00", 3, false));
    assert_eq!(clock.next_ms(1001), Some(1));
    assert_eq!(clock.display(1, 1002), face("00:05", 3, true));
    assert_eq!(clock.next_ms(1002), Some(999));
    assert_eq!(clock.display(1, 6001), face("00:00", 3, true));
    assert_eq!(clock.next_ms(6001), Some(1));
    assert_eq!(clock.display(1, 6002), face("00:05", 2, true));
    assert_eq!(clock.display(1, 11002), face("00:05", 1, true));
    assert_eq!(clock.display(1, 16002), face("00:00", 0, true));
    assert_eq!(clock.next_ms(16002), None);
    assert_eq!(clock.display(2, 16002), face("01:01:01", 2, false));
}

#[test]
fn turn_switch_keeps_main_time_and_only_resets_partial_period() {
    let mut clock = clock(&snapshot(), SERVER + 1002, 100);
    assert_eq!(clock.display(1, 7100), face("00:03", 2, true));
    clock.played(2, 7100);
    assert_eq!(clock.active(), 2);
    assert_eq!(clock.display(1, 9100), face("00:05", 2, true));
    clock.played(1, 9100);
    assert_eq!(clock.display(1, 10100), face("00:04", 2, true));
    assert_eq!(clock.display(2, 10100), face("01:00:59", 2, false));
}

#[test]
fn paused_until_a_resumed_snapshot() {
    let mut wire = snapshot();
    wire["pause"] = json!({"paused":true, "paused_since":SERVER+3002});
    let mut paused = clock(&wire, SERVER + 10_000, 50);
    assert_eq!(paused.active(), 0);
    assert_eq!(paused.next_ms(50), None);
    assert_eq!(paused.display(1, 50), face("00:03", 3, true));
    paused.correct(SERVER + 50_000, 10_000);
    assert_eq!(paused.display(1, 30_000), face("00:03", 3, true));
    wire["pause"]["paused"] = json!(false);
    wire["last_move"] = json!(SERVER + 50_000 - 3002);
    let resumed = clock(&wire, SERVER + 50_000, 10_000);
    assert_eq!(resumed.active(), 1);
    assert_eq!(resumed.display(1, 11_000), face("00:02", 3, true));
}

#[test]
fn start_deadline_is_separate_from_thinking_time() {
    let mut wire = snapshot();
    let mut start = clock(&wire, SERVER, 0);
    wire["start_mode"] = json!(true);
    wire["expiration"] = json!(SERVER + 60_000);
    start.refresh(&wire, SERVER, 5).unwrap();
    assert_eq!(start.active(), 0);
    assert_eq!(start.display(1, 20_005), face("00:40", 3, false));
    assert_eq!(start.next_ms(20_005), Some(999));
    start.played(2, 20_005);
    assert_eq!(start.active(), 2);
    assert_eq!(start.display(1, 90_000), face("00:02", 3, false));
}

#[test]
fn offset_correction_and_sleep_do_not_accumulate_ticks() {
    let mut clock = clock(&snapshot(), SERVER - 100, 100);
    assert_eq!(clock.next_ms(100), Some(101));
    clock.correct(SERVER + 3002, 300);
    assert_eq!(clock.display(1, 300), face("00:03", 3, true));
    clock.correct(SERVER + 2002, 500);
    assert_eq!(clock.display(1, 500), face("00:04", 3, true));
    assert_eq!(clock.display(1, 86_400_500), face("00:00", 0, true));
    assert_eq!(clock.next_ms(86_400_500), None);
    assert_eq!(clock.display(2, 86_400_500), face("01:01:01", 2, false));
    clock.correct(SERVER + 12_002, 86_400_500);
    assert_eq!(clock.display(1, 86_400_500), face("00:04", 1, true));
}

#[test]
fn fischer_uses_snapshot_banks_and_caps_each_increment_without_overtime() {
    let mut wire = snapshot();
    wire["black_time"] = json!({"thinking_time":14399.8585,"skip_bonus":false});
    wire["white_time"] = json!({"thinking_time":14400,"skip_bonus":true});
    let tc = json!({"system":"fischer","initial_time":14400,"time_increment":10,"max_time":14400});
    let mut clock = Clock::from_wire(&wire, &tc, SERVER, 0).unwrap();
    assert_eq!(clock.display(1, 1000).text, "03:59:59");
    clock.played(2, 2000);
    assert_eq!(clock.display(1, 5000).text, "04:00:00");
    clock.played(1, 22000);
    assert_eq!(clock.display(2, 22000).text, "03:59:40");
    clock.played(2, 42000);
    assert_eq!(clock.display(1, 42000).text, "03:59:50");
    let expired = clock.display(2, 15_000_000);
    assert_eq!(expired.text, "00:00");
    assert!(!expired.overtime);
    assert_eq!(clock.next_ms(15_000_000), None);
}

#[test]
fn malformed_clocks_cannot_select_an_arbitrary_player_or_period() {
    let tc = json!({"system":"byoyomi", "main_time":3661, "period_time":5, "periods":3});
    let mut wire = snapshot();
    wire["current_player"] = json!(88);
    assert!(Clock::from_wire(&wire, &tc, SERVER, 0).is_err());
    for bad in [
        json!({"system":"fischer"}),
        json!({"system":"byoyomi", "main_time":30, "period_time":0, "periods":2}),
    ] {
        assert!(Clock::from_wire(&snapshot(), &bad, SERVER, 0).is_err());
    }
}

const DAY: u64 = 86_400_000;

fn banks(black: Value, white: Value) -> Value {
    let mut wire = snapshot();
    wire["black_time"] = black;
    wire["white_time"] = white;
    wire
}

fn daily() -> Value {
    json!({"speed":"correspondence","system":"fischer",
           "initial_time":259_200,"time_increment":86_400,"max_time":604_800})
}

#[test]
fn daily_fischer_increments_caps_skips_once_and_reanchors_after_sleep() {
    let wire = banks(
        json!({"thinking_time":259_200}),
        json!({"thinking_time":604_800,"skip_bonus":true}),
    );
    let mut c = Clock::from_wire(&wire, &daily(), SERVER, 0).unwrap();
    assert_eq!(c.display(1, 0).text, "3d 00h");
    c.played(2, DAY / 2);
    assert_eq!(c.project(1, DAY).total_ms, Some(3 * DAY + DAY / 2));
    c.played(1, DAY);
    assert_eq!(c.project(2, DAY).total_ms, Some(6 * DAY + DAY / 2));
    c.played(2, DAY + 1000);
    c.played(1, DAY + 2000);
    assert_eq!(c.project(2, DAY + 2000).total_ms, Some(7 * DAY));

    // A new snapshot supersedes the speculative bonus and turn.
    let mut wire = wire;
    wire["current_player"] = json!(34);
    wire["white_time"] = json!({"thinking_time":259_200});
    c.refresh(&wire, SERVER, 500).unwrap();
    assert_eq!(c.project(2, 10 * DAY).left_ms, Some(0));
    c.correct(SERVER.strict_add_unsigned(DAY), 10 * DAY);
    assert_eq!(c.turn(), 2);
    assert_eq!(c.display(2, 10 * DAY).text, "2d 00h");
    assert_eq!(c.next_ms(10 * DAY), Some(3_599_999));
}

#[test]
fn clock_rounds_fractional_milliseconds_and_rejects_out_of_range_banks() {
    let tc = json!({"system":"simple","per_move":30});
    let wire = banks(json!(1.5), json!({"thinking_time":0.0014}));
    let c = Clock::from_wire(&wire, &tc, SERVER, 0).unwrap();
    assert_eq!(c.project(1, 0).left_ms, Some(2));
    assert_eq!(c.project(2, 0).left_ms, Some(1));

    for invalid in [json!(-0.1), json!(2.0_f64.powi(64))] {
        assert!(Clock::from_wire(&banks(invalid, json!(0)), &tc, SERVER, 0).is_err());
    }
}

#[test]
fn simple_uses_millisecond_or_structured_banks_then_resets_per_move() {
    let tc = json!({"system":"simple","per_move":30});
    let wire = banks(json!(12500), json!({"thinking_time":30}));
    let mut c = Clock::from_wire(&wire, &tc, SERVER + 500, 0).unwrap();
    assert_eq!(c.project(1, 0).left_ms, Some(12_000));
    assert_eq!(c.display(1, 0).text, "00:12");
    c.played(2, 9000);
    assert_eq!(c.project(1, 10_000).left_ms, Some(30_000));
    assert_eq!(c.project(2, 10_000).left_ms, Some(29_000));
    c.played(1, 11_000);
    assert_eq!(c.project(1, 11_500).left_ms, Some(29_500));
}

#[test]
fn absolute_depletion_never_changes_the_turn_or_adds_time() {
    let tc = json!({"system":"absolute","total_time":300});
    let wire = banks(json!({"thinking_time":2.25}), json!({"thinking_time":100}));
    let mut c = Clock::from_wire(&wire, &tc, SERVER, 0).unwrap();
    assert_eq!(c.next_ms(0), Some(249));
    assert_eq!(c.next_ms(2249), None);
    assert_eq!(c.project(1, DAY).total_ms, Some(0));
    assert_eq!(c.turn(), 1);
    assert!(!c.display(1, DAY).overtime);
    c.played(2, 1500);
    assert_eq!(c.project(1, 5000).left_ms, Some(750));
    assert_eq!(c.project(2, 5000).left_ms, Some(96_500));
}

fn canadian() -> Value {
    json!({"system":"canadian","main_time":20,"period_time":60,"stones_per_period":5})
}

#[test]
fn canadian_carries_a_partial_block_across_turns_then_replenishes_it() {
    let wire = banks(
        json!({"thinking_time":2,"moves_left":2,"block_time":12.5}),
        json!({"thinking_time":20,"moves_left":5,"block_time":60}),
    );
    let mut c = Clock::from_wire(&wire, &canadian(), SERVER, 0).unwrap();
    assert_eq!(c.project(1, 0).total_ms, Some(14_500));
    assert_eq!(c.next_ms(1999), Some(1));
    assert!(c.display(1, 2000).overtime);
    assert_eq!(c.display(1, 2000).moves_left, Some(2));
    assert_eq!(c.project(1, 2000).left_ms, Some(12_500));
    c.played(2, 4500);
    assert_eq!(c.display(1, 6500).moves_left, Some(1));
    assert_eq!(c.project(1, 6500).total_ms, Some(10_000));
    c.played(1, 6500);
    assert_eq!(c.project(2, 9000).moves_left, Some(5));
    assert_eq!(c.project(2, 9000).left_ms, Some(18_000));
    assert_eq!(c.project(1, 16_500).total_ms, Some(0));
    assert_eq!(c.next_ms(16_500), None);
    c.played(2, 9000);
    assert_eq!(c.display(1, 9000).moves_left, Some(5));
    assert_eq!(c.display(1, 9000).text, "01:00");
    assert_eq!(c.project(1, 9000).total_ms, Some(60_000));
}

#[test]
fn sorting_includes_all_byoyomi_periods_not_just_the_current_digits() {
    let c = clock(&snapshot(), SERVER, 0);
    for now in [0, 1002, 6001, 6002, 15_500, 16_002, DAY] {
        assert_eq!(
            c.project(1, now).total_ms,
            Some(16_002_u64.saturating_sub(now))
        );
    }
}

#[test]
fn untimed_needs_neither_banks_nor_timestamp_and_has_no_deadline() {
    let tc = json!({"system":"none","speed":"correspondence"});
    let wire = json!({"black_player_id":17,"white_player_id":34,"current_player":34});
    let mut c = Clock::from_wire(&wire, &tc, SERVER, 0).unwrap();
    assert_eq!((c.turn(), c.active()), (2, 0));
    assert_eq!(c.pause_reasons(), &[]);
    assert_eq!(c.project(2, DAY).total_ms, None);
    assert_eq!(c.display(2, DAY).text, "Untimed");
    c.played(1, DAY);
    assert_eq!(c.turn(), 1);
    assert_eq!(c.next_ms(DAY), None);
    let absent = Clock::from_wire(&Value::Null, &tc, SERVER, 0).unwrap();
    assert_eq!(absent.project(1, 0).left_ms, None);
    assert_eq!(absent.next_ms(0), None);
}

#[test]
fn historical_pause_timestamps_without_an_active_pause_leave_the_clock_running() {
    let timestamp = SERVER - 2000;
    let mut wire = snapshot();
    wire["paused_since"] = json!(timestamp);
    let running = clock(&wire, SERVER, 0);
    assert_eq!(running.active(), 1);
    assert_eq!(running.pause_reasons(), &[]);
    assert_eq!(running.project(1, 1000).left_ms, Some(2));

    let mut game = json!({
        "clock": snapshot(),
        "time_control": daily(),
        "paused_since": timestamp,
        "pauses_left_17": 1
    });
    for control in [Value::Null, json!({}), json!({"weekend":false})] {
        game["pause_control"] = control;
        let running = Clock::from_game(&game, SERVER, 0).unwrap();
        assert_eq!(running.active(), 1);
        assert_eq!(running.pause_reasons(), &[]);
        assert!(running.next_ms(0).is_some());
    }
}

#[test]
fn full_and_incremental_pauses_preserve_combined_reasons_until_resume() {
    use PauseReason::*;
    let mut wire = snapshot();
    let game = json!({
        "clock": wire,
        "time_control": {"system":"byoyomi","main_time":3661,"period_time":5,"periods":3},
        "pause_control": {
            "weekend":true, "vacation-17":true, "vacation-34":true,
            "paused":{"pausing_player_id":34,"pauses_left":1},
            "moderator_paused":{"moderator_id":42}, "system":true, "server":true
        },
        "paused_since": SERVER / 1000 + 2
    });
    let mut c = Clock::from_game(&game, SERVER + 10_000, 0).unwrap();
    assert_eq!((c.turn(), c.active()), (1, 0));
    for reason in [
        Weekend,
        Vacation(17),
        Vacation(34),
        Player(Some(34)),
        Moderator(Some(42)),
        System,
        Server,
    ] {
        assert!(c.pause_reasons().contains(&reason));
    }
    c.correct(SERVER.strict_add_unsigned(DAY), DAY);
    assert_eq!(c.project(1, DAY).left_ms, Some(4002));
    assert_eq!(c.next_ms(DAY), None);

    wire["pause"] = json!({"paused":true, "paused_since":SERVER+3002,
                            "pause_control":{"weekend":true,"vacation-17":true}});
    c.refresh(&wire, SERVER + 60_000, 0).unwrap();
    assert_eq!(c.pause_reasons().len(), 2);
    assert!(c.pause_reasons().contains(&Vacation(17)));
    assert!(c.pause_reasons().contains(&Weekend));
    assert_eq!(c.project(1, DAY).left_ms, Some(3000));
    wire["pause"] = json!({"paused_since":SERVER+3002});
    wire["last_move"] = json!(SERVER + 60_000 - 3002);
    c.refresh(&wire, SERVER + 60_000, 0).unwrap();
    assert_eq!(c.pause_reasons(), &[]);
    assert_eq!(c.active(), 1);
    assert_eq!(c.project(1, 1000).left_ms, Some(2000));
}

#[test]
fn scoring_freezes_banks_but_a_start_deadline_never_consumes_them() {
    let mut wire = snapshot();
    wire["stone_removal_mode"] = json!(true);
    wire["stone_removal_expiration"] = json!(SERVER + 30_000);
    let c = clock(&wire, SERVER + 3002, 0);
    assert_eq!(c.pause_reasons(), &[PauseReason::StoneRemoval]);
    assert_eq!(c.project(1, DAY).left_ms, Some(3000));
    assert_eq!(c.next_ms(0), None);
    wire["stone_removal_mode"] = json!(false);
    wire["pause_control"] = json!({"stone-removal":true,"system":true});
    wire["paused_since"] = json!(SERVER + 1002);
    let c = clock(&wire, SERVER + 60_000, 0);
    assert!(c.pause_reasons().contains(&PauseReason::StoneRemoval));
    assert!(c.pause_reasons().contains(&PauseReason::System));
    assert_eq!(c.project(1, DAY).left_ms, Some(5000));
    wire["pause_control"] = json!({});
    wire["start_mode"] = json!(true);
    let mut c = clock(&wire, SERVER, 0);
    assert!(c.starting());
    assert_eq!(c.project(1, 1).total_ms, Some(16_001));
    assert_eq!(c.next_ms(16_001), None);
    c.played(2, 5000);
    assert!(!c.starting());
    assert_eq!(c.project(1, 6000).left_ms, Some(1002));
}

#[test]
fn correspondence_wakes_exactly_when_the_visible_bucket_changes() {
    let wire = banks(
        json!({"thinking_time":259_200}),
        json!({"thinking_time":259_200}),
    );
    let c = Clock::from_wire(&wire, &daily(), SERVER, 0).unwrap();
    for (left, text, delay, next) in [
        (3 * DAY, "3d 00h", 3_599_999, "2d 23h"),
        (DAY + 2, "1d 01h", 1, "1d 00h"),
        (DAY, "1d 00h", 59_999, "23h 59m"),
        (DAY - 60_000, "23h 59m", 59_999, "23h 58m"),
        (3_600_002, "1h 01m", 1, "1h 00m"),
        (3_600_000, "1h 00m", 999, "59:59"),
        (60_000, "01:00", 999, "00:59"),
        (1002, "00:02", 1, "00:01"),
        (1000, "00:01", 999, "00:00"),
    ] {
        let now = 3 * DAY - left;
        assert_eq!(c.display(1, now).text, text);
        assert_eq!(c.next_ms(now), Some(delay));
        assert_eq!(c.display(1, now + delay - 1).text, text);
        assert_eq!(c.display(1, now + delay).text, next);
    }
    assert_eq!(c.next_ms(3 * DAY), None);
    for (s, label) in [
        (0, "0s"),
        (15, "15s"),
        (90, "90s"),
        (2400, "40m"),
        (3600, "1h"),
        (86400, "1d"),
        (604_800, "7d"),
    ] {
        assert_eq!(duration(s), label);
    }
}

#[test]
fn missing_speed_infers_compact_display_from_each_snapshot() {
    let tc = json!({"system":"absolute","total_time":86400});
    let mut wire = banks(
        json!({"thinking_time":86400}),
        json!({"thinking_time":3600}),
    );
    let mut c = Clock::from_wire(&wire, &tc, SERVER, 0).unwrap();
    assert_eq!(c.display(1, 0).text, "1d 00h");
    assert_eq!(c.next_ms(0), Some(59_999));
    wire["black_time"]["thinking_time"] = json!(3600);
    c.refresh(&wire, SERVER, 0).unwrap();
    assert_eq!(c.display(1, 0).text, "01:00:00");
    assert_eq!(c.next_ms(0), Some(999));

    wire["black_time"]["thinking_time"] = json!(-1);
    assert_eq!(
        c.refresh(&wire, SERVER, 0),
        Err("Invalid clock duration".into())
    );
    assert_eq!(c.display(1, 0).text, "01:00:00");
}

#[test]
fn malformed_controls_banks_and_untimed_players_are_rejected() {
    let mut bad = snapshot();
    bad["black_time"]["thinking_time"] = json!(-1);
    let mut unknown = snapshot();
    unknown["current_player"] = json!(999);
    let simple = json!({"system":"simple","per_move":30});
    let absolute = json!({"system":"absolute","total_time":60});
    let byo = json!({"system":"byoyomi","main_time":0,"period_time":30,"periods":5});
    for (tc, wire) in [
        (daily(), bad),
        (
            daily(),
            banks(
                json!({"thinking_time":1,"skip_bonus":"no"}),
                json!({"thinking_time":1}),
            ),
        ),
        (
            byo,
            banks(
                json!({"thinking_time":0,"periods":1.5}),
                snapshot()["white_time"].clone(),
            ),
        ),
        (simple, banks(json!(-1000), json!(30000))),
        (json!({"system":"simple","per_move":0}), snapshot()),
        (absolute, banks(json!(30000), json!(30000))),
        (
            json!({"system":"absolute","total_time":u64::MAX}),
            snapshot(),
        ),
        (canadian(), snapshot()),
        (json!({"system":"none"}), unknown),
        (json!({"system":"other"}), snapshot()),
    ] {
        assert!(
            Clock::from_wire(&wire, &tc, SERVER, 0).is_err(),
            "{tc} {wire}"
        );
    }
    for (moves, block) in [(0, 30), (6, 30), (1, -1)] {
        let bank = json!({"thinking_time":0,"moves_left":moves,"block_time":block});
        assert!(Clock::from_wire(&banks(bank.clone(), bank), &canadian(), SERVER, 0).is_err());
    }
}
