use goban_core::{Clock, Display};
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
        increment: None,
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
    wire["start_mode"] = json!(true);
    wire["expiration"] = json!(SERVER + 60_000);
    let mut start = clock(&wire, SERVER, 5);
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
    assert_eq!(clock.display(1, 1000).increment, Some(10));
    clock.played(2, 2000);
    assert_eq!(clock.display(1, 5000).text, "04:00:00");
    clock.played(1, 22000);
    assert_eq!(clock.display(2, 22000).text, "03:59:40");
    clock.played(2, 42000);
    assert_eq!(clock.display(1, 42000).text, "03:59:50");
    let expired = clock.display(2, 15000000);
    assert_eq!(expired.text, "00:00");
    assert!(!expired.overtime);
    assert_eq!(clock.next_ms(15000000), None);
}

#[test]
fn malformed_clocks_cannot_select_an_arbitrary_player_or_period() {
    let tc = json!({"system":"byoyomi", "period_time":5});
    let mut wire = snapshot();
    wire["current_player"] = json!(88);
    assert!(Clock::from_wire(&wire, &tc, SERVER, 0).is_err());
    for bad in [
        json!({"system":"fischer"}),
        json!({"system":"byoyomi", "period_time":0}),
    ] {
        assert!(Clock::from_wire(&snapshot(), &bad, SERVER, 0).is_err());
    }
}
