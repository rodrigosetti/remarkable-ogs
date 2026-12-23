//! Borrow one overview row at a time. Replay one move at a time and retain
//! only the list fields and compact correspondence position.
use std::fmt;

use goban_core::{Board, GameTerms, Speed, score_accepted};
use serde::{
    Deserialize, Deserializer,
    de::{Error, IgnoredAny, SeqAccess, Visitor},
};
use serde_json::{Value, json, value::RawValue};

use crate::PlayerRank;

const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_GAMES: usize = 512;

#[derive(Debug, PartialEq, Eq)]
pub enum OverviewError {
    Unauthorized,
    Unavailable,
    Invalid,
    TooLarge,
    Busy,
}

pub struct Overview {
    pub games: Vec<ActiveGame>,
    /// A partial list is not authoritative for removals.
    pub skipped: usize,
}

impl fmt::Debug for Overview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Overview")
            .field("games", &self.games.len())
            .field("skipped", &self.skipped)
            .finish()
    }
}

#[derive(Deserialize)]
pub struct Player {
    pub id: u64,
    pub username: String,
    #[serde(flatten)]
    pub rank: PlayerRank,
    pub bot: Option<bool>,
    pub accepted: Option<bool>,
}

pub struct ActiveGame {
    pub id: u64,
    pub black: Player,
    pub white: Player,
    pub width: u32,
    pub height: u32,
    pub phase: String,
    pub terms: GameTerms,
    pub ranked: Option<bool>,
    pub private: Option<bool>,
    pub rengo: Option<bool>,
    pub bot_game: Option<bool>,
    pub move_number: Option<u32>,
    pub preview: Option<String>,
    // Only clock inputs, in the wire shape consumed by goban_core.
    pub time_control: Value,
    pub clock: Value,
    pub pause_control: Value,
    pub paused_since: Option<f64>,
}

#[derive(Deserialize)]
struct Row<'a> {
    id: u64,
    black: Player,
    white: Player,
    width: u32,
    height: u32,
    speed: Option<String>,
    time_per_move: Option<f64>,
    ranked: Option<bool>,
    private: Option<bool>,
    rengo: Option<bool>,
    bot_game: Option<bool>,
    #[serde(borrow)]
    json: Data<'a>,
}

#[derive(Deserialize)]
struct Data<'a> {
    phase: String,
    rules: Option<String>,
    speed: Option<String>,
    ranked: Option<bool>,
    private: Option<bool>,
    rengo: Option<bool>,
    bot_game: Option<bool>,
    players: Option<Players>,
    removed: Option<String>,
    #[serde(borrow)]
    moves: Option<&'a RawValue>,
    width: Option<&'a RawValue>,
    height: Option<&'a RawValue>,
    #[serde(default, deserialize_with = "present_raw")]
    handicap: Option<&'a RawValue>,
    free_handicap_placement: Option<&'a RawValue>,
    #[serde(default, deserialize_with = "present_raw")]
    initial_player: Option<&'a RawValue>,
    #[serde(default, deserialize_with = "present_raw")]
    initial_state: Option<&'a RawValue>,
    allow_self_capture: Option<&'a RawValue>,
    allow_ko: Option<&'a RawValue>,
    allow_superko: Option<&'a RawValue>,
    #[serde(default, deserialize_with = "present_raw")]
    superko_algorithm: Option<&'a RawValue>,
    #[serde(default, deserialize_with = "clock_object")]
    time_control: Value,
    #[serde(default, deserialize_with = "clock_object")]
    clock: Value,
    #[serde(default, deserialize_with = "clock_object")]
    pause_control: Value,
    paused_since: Option<f64>,
}

#[derive(Deserialize)]
struct Players {
    black: Option<State>,
    white: Option<State>,
}

#[derive(Deserialize)]
struct State {
    bot: Option<bool>,
    accepted: Option<bool>,
    accepted_stones: Option<String>,
}

// Keep explicit nulls where Board distinguishes them from absent fields.
fn present_raw<'de, D: Deserializer<'de>>(d: D) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(d).map(Some)
}

fn replay(moves: Option<&RawValue>, board: Option<Board>) -> (Option<u32>, Option<String>) {
    struct Moves(Option<Board>);
    impl<'de> Visitor<'de> for Moves {
        type Value = (Option<u32>, Option<String>);
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a move array or packed coordinates")
        }
        fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut count = 0;
            while let Some(board) = &mut self.0 {
                let Some(mv) = seq.next_element::<Value>()? else {
                    return Ok((Some(count), Some(board.thumbnail())));
                };
                count += 1;
                if board
                    .size()
                    .unpack(&mv)
                    .and_then(|p| board.replay(&[p]))
                    .is_err()
                {
                    self.0 = None;
                }
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {
                count += 1;
            }
            Ok((Some(count), None))
        }
        fn visit_str<E: Error>(self, moves: &str) -> Result<Self::Value, E> {
            if !moves.len().is_multiple_of(2) || !moves.is_ascii() {
                return Ok((None, None));
            }
            let preview = self.0.and_then(|mut board| {
                for offset in (0..moves.len()).step_by(2) {
                    let p = board.size().decode(&moves[offset..offset + 2]).ok()?;
                    board.replay(&[p]).ok()?;
                }
                Some(board.thumbnail())
            });
            Ok((u32::try_from(moves.len() / 2).ok(), preview))
        }
    }

    moves
        .and_then(|moves| {
            serde_json::Deserializer::from_str(moves.get())
                .deserialize_any(Moves(board))
                .ok()
        })
        .unwrap_or_default()
}

impl Data<'_> {
    fn setup(&self, width: u32, height: u32, terms: GameTerms) -> Option<Board> {
        if terms.speed() != Some(Speed::Correspondence)
            || !matches!(self.phase.as_str(), "play" | "stone removal")
        {
            return None;
        }
        let mut setup = json!({"rules": self.rules, "width": width, "height": height});
        for (key, raw) in [
            ("handicap", self.handicap),
            ("free_handicap_placement", self.free_handicap_placement),
            ("initial_player", self.initial_player),
            ("initial_state", self.initial_state),
            ("allow_self_capture", self.allow_self_capture),
            ("allow_ko", self.allow_ko),
            ("allow_superko", self.allow_superko),
            ("superko_algorithm", self.superko_algorithm),
        ] {
            if let Some(raw) = raw {
                setup[key] = serde_json::from_str(raw.get()).ok()?;
            }
        }
        for (key, raw) in [("width", self.width), ("height", self.height)] {
            if let Some(raw) = raw
                && serde_json::from_str::<Value>(raw.get()).ok()? != setup[key]
            {
                return None;
            }
        }
        Board::from_data(&setup).ok()
    }
}

// Bound even transient allocations for extensible clock objects. Never
// retain unrecognized fields, arbitrary nested values or free-form text.
fn clock_object<'de, D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
    let raw = <&RawValue>::deserialize(d)?.get();
    if raw.len() > 8192 {
        return Err(D::Error::custom("oversize clock"));
    }
    match serde_json::from_str(raw) {
        Ok(v @ (Value::Null | Value::Object(_))) => Ok(v),
        _ => Err(D::Error::custom("invalid clock")),
    }
}

fn project(v: &mut Value, keep: impl FnMut(&String, &mut Value) -> bool) {
    if let Some(fields) = v.as_object_mut() {
        fields.retain(keep);
    }
}

fn pause_control(v: &mut Value) {
    project(v, |key, value| match key.as_str() {
        "paused" | "moderator_paused" if value.is_object() => {
            project(value, |k, v| {
                matches!(
                    k.as_str(),
                    "pausing_player_id" | "pauses_left" | "moderator_id"
                ) && v.is_u64()
            });
            true
        }
        "paused" | "moderator_paused" | "system" | "server" | "weekend" | "stone-removal" => {
            value.is_boolean()
        }
        _ => {
            key.strip_prefix("vacation-")
                .is_some_and(|id| id.parse::<u64>().is_ok())
                && value.is_boolean()
        }
    });
}

fn clock(v: &mut Value) {
    project(v, |key, value| match key.as_str() {
        "black_time" | "white_time" if value.is_object() => {
            project(value, |k, v| match k.as_str() {
                "thinking_time" | "periods" | "period_time" | "moves_left" | "block_time" => {
                    v.is_number()
                }
                "skip_bonus" => v.is_boolean(),
                _ => false,
            });
            true
        }
        "pause" if value.is_object() => {
            project(value, |k, v| match k.as_str() {
                "paused" => v.is_boolean(),
                "paused_since" => v.is_number(),
                "pause_control" if v.is_object() => {
                    pause_control(v);
                    true
                }
                _ => false,
            });
            true
        }
        "current_player"
        | "black_player_id"
        | "white_player_id"
        | "last_move"
        | "expiration"
        | "stone_removal_expiration"
        | "paused_since"
        | "black_time"
        | "white_time" => value.is_number(),
        "start_mode" | "stone_removal_mode" | "paused" => value.is_boolean(),
        _ => false,
    });
}

impl Row<'_> {
    fn summary(mut self) -> Option<ActiveGame> {
        let mut data = self.json;
        if self.id == 0
            || self.width == 0
            || self.height == 0
            || data.phase.is_empty()
            || data.phase.len() > 64
            || data.rules.as_ref().is_some_and(|s| s.len() > 64)
        {
            return None;
        }
        let players = data.players.as_ref();
        for (player, state) in [
            (&mut self.black, players.and_then(|p| p.black.as_ref())),
            (&mut self.white, players.and_then(|p| p.white.as_ref())),
        ] {
            if player.id == 0 || player.username.is_empty() || player.username.len() > 256 {
                return None;
            }
            if let Some(state) = state {
                player.bot = state.bot.or(player.bot);
                player.accepted = score_accepted(
                    state.accepted_stones.as_deref(),
                    data.removed.as_deref(),
                    state.accepted.or(player.accepted),
                );
            }
        }
        // Interpret names before bounding the clock projection: an oversized
        // unknown speed must not become an absent speed eligible for fallback.
        let terms = GameTerms::discovery(
            data.rules.as_deref(),
            &data.time_control,
            data.speed.as_deref().or(self.speed.as_deref()),
            self.time_per_move,
        );
        project(&mut data.time_control, |key, value| match key.as_str() {
            "system" | "time_control" | "speed" => value.as_str().is_some_and(|v| v.len() <= 32),
            "initial_time" | "time_increment" | "max_time" | "main_time" | "period_time"
            | "periods" | "block_time" | "stones_per_period" | "per_move" | "total_time" => {
                value.is_number()
            }
            _ => false,
        });
        clock(&mut data.clock);
        pause_control(&mut data.pause_control);
        let (move_number, preview) = replay(
            data.moves,
            data.moves
                .and_then(|_| data.setup(self.width, self.height, terms)),
        );
        Some(ActiveGame {
            id: self.id,
            black: self.black,
            white: self.white,
            width: self.width,
            height: self.height,
            phase: data.phase,
            terms,
            ranked: data.ranked.or(self.ranked),
            private: data.private.or(self.private),
            rengo: data.rengo.or(self.rengo),
            bot_game: data.bot_game.or(self.bot_game),
            move_number,
            preview,
            time_control: data.time_control,
            clock: data.clock,
            pause_control: data.pause_control,
            paused_since: data.paused_since,
        })
    }
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(deserialize_with = "games")]
    active_games: Overview,
}

fn games<'de, D: Deserializer<'de>>(d: D) -> Result<Overview, D::Error> {
    struct Rows;
    impl<'de> Visitor<'de> for Rows {
        type Value = Overview;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("active games")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Overview, A::Error> {
            let mut games = Vec::new();
            let mut skipped = 0;
            while let Some(raw) = seq.next_element::<&RawValue>()? {
                if games.len() + skipped == MAX_GAMES {
                    return Err(A::Error::custom("too many games"));
                }
                match serde_json::from_str::<Row>(raw.get())
                    .ok()
                    .and_then(Row::summary)
                {
                    Some(game) => games.push(game),
                    None => skipped += 1,
                }
            }
            if games.is_empty() && skipped != 0 {
                return Err(A::Error::custom("no valid rows"));
            }
            Ok(Overview { games, skipped })
        }
    }
    d.deserialize_seq(Rows)
}

fn parse(body: &[u8]) -> Result<Overview, OverviewError> {
    // Serde also accepts a positional array for a struct. The API does not.
    if !body.trim_ascii_start().starts_with(b"{") {
        return Err(OverviewError::Invalid);
    }
    serde_json::from_slice::<Envelope>(body)
        .map(|envelope| envelope.active_games)
        .map_err(|_| OverviewError::Invalid)
}

pub(super) async fn fetch(request: reqwest::RequestBuilder) -> Result<Overview, OverviewError> {
    let mut response =
        super::session::checked(request.send().await).map_err(|error| match error {
            super::Failure::Unauthorized => OverviewError::Unauthorized,
            _ => OverviewError::Unavailable,
        })?;
    let length = usize::try_from(response.content_length().unwrap_or(0))
        .map_err(|_| OverviewError::TooLarge)?;
    if length > MAX_BYTES {
        return Err(OverviewError::TooLarge);
    }
    let mut body = Vec::with_capacity(length);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| OverviewError::Unavailable)?
    {
        if chunk.len() > MAX_BYTES - body.len() {
            return Err(OverviewError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    // Goban runs Tokio on a single thread shared with IPC and the socket.
    tokio::task::spawn_blocking(move || parse(&body))
        .await
        .map_err(|_| OverviewError::Unavailable)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mixed_rows_keep_clock_inputs_and_scoring_not_private_payloads() {
        let public = json!({
            "id": 1, "black": {"id": 7, "username": "A"}, "white": {"id": 9, "username": "B"},
            "width": 9, "height": 9, "time_per_move": 3600, "extra": "discard",
            "json": {"phase": "play", "private": false, "moves": [], "ranked": true,
                     "time_control": {"speed": "live", "system": "simple", "per_move": 30},
                     "clock": {"current_player": 9, "black_time": 30000, "paused":true}}
        });
        let private = json!({
            "id": 2, "black": {"id": 9, "username": "B"}, "white": {"id": 7, "username": "A"},
            "width": 19, "height": 19, "name": "discard", "time_per_move": 0,
            "json": {"phase": "stone removal", "private": true, "ranked": false, "rules": "aga",
                "players": {"black": {"accepted_stones": "aa"}, "white": {"accepted_stones": ""}},
                "removed": "aa", "moves": [[1,2,{"comment":"discard"}],[-1,-1]],
                "time_control": {"speed": "correspondence", "system": "fischer", "access_token": "discard"},
                "clock": {"current_player": 7, "title": "discard", "white_time": {"thinking_time": 3600, "jwt": "discard"}},
                "pause_control": {"weekend": true, "vacation-7": true, "unknown": "discard"},
                "paused_since": 1234.5, "auth": "discard"}
        });
        let mut broken = private.clone();
        broken["id"] = json!(3);
        broken["json"]["moves"] = json!("bad");
        let body =
            json!({"active_games": [public, null, private, broken], "messages": ["discard"]});
        let list = parse(&serde_json::to_vec(&body).unwrap()).unwrap();
        assert_eq!((list.games.len(), list.skipped), (3, 1));
        assert_eq!(list.games[2].move_number, None);
        assert_eq!(list.games[2].preview, None);
        let a = &list.games[0];
        assert_eq!((a.id, a.private, a.move_number), (1, Some(false), Some(0)));
        assert_eq!(a.clock["black_time"], 30000);
        assert_eq!(a.clock["paused"], true);
        assert_eq!(a.terms.time_per_move, Some(3600.0));
        assert_eq!(a.preview, None);
        let b = &list.games[1];
        assert_eq!((b.id, b.private, b.move_number), (2, Some(true), Some(2)));
        assert_eq!(
            (b.black.accepted, b.white.accepted),
            (Some(true), Some(false))
        );
        assert_eq!(
            b.time_control,
            json!({"speed":"correspondence","system":"fischer"})
        );
        assert_eq!(
            b.clock,
            json!({"current_player":7,"white_time":{"thinking_time":3600}})
        );
        assert_eq!(b.pause_control, json!({"weekend":true,"vacation-7":true}));
        assert_eq!(b.paused_since, Some(1234.5));
        assert!(!format!("{list:?}").contains("discard"));
    }

    fn entry(id: u64) -> Value {
        json!({
            "id":id, "width":9, "height":9, "time_per_move":86400,
            "black":{"id":7,"username":"A"}, "white":{"id":9,"username":"B"},
            "json":{"phase":"play","rules":"aga","moves":["aa"]}
        })
    }

    #[test]
    fn scoring_requires_a_pair_of_strings_or_an_explicit_flag() {
        let mut missing = entry(1);
        missing["json"]["phase"] = json!("stone removal");
        missing["json"]["players"] = json!({
            "black":{"accepted_stones":""},
            "white":{"accepted_stones":"aa","accepted":true}
        });
        let mut empty = missing.clone();
        empty["id"] = json!(2);
        empty["json"]["removed"] = json!("");
        let mut flags = missing.clone();
        flags["id"] = json!(3);
        flags["black"]["accepted"] = json!(true);
        flags["json"]["players"]["white"]["accepted"] = json!(false);
        let body = json!({"active_games":[missing,empty,flags]}).to_string();
        let overview = parse(body.as_bytes()).unwrap();
        let accepted = overview
            .games
            .iter()
            .map(|g| (g.black.accepted, g.white.accepted))
            .collect::<Vec<_>>();
        assert_eq!(
            accepted,
            [
                (None, Some(true)),
                (Some(true), Some(false)),
                (Some(true), Some(false)),
            ]
        );
    }

    #[test]
    fn explicit_speed_controls_replay_even_when_legacy_estimates_disagree() {
        use goban_core::{ClockSystem, Rules};
        for (seconds, top, control, speed) in [
            (0, None, None, Speed::Correspondence),
            (9, None, None, Speed::Unsupported),
            (10, None, None, Speed::Live),
            (3600, None, None, Speed::Live),
            (3601, None, None, Speed::Correspondence),
            (86400, Some("live"), None, Speed::Live),
            (0, Some("correspondence"), Some("rapid"), Speed::Unsupported),
            (
                30,
                Some("live"),
                Some("correspondence"),
                Speed::Correspondence,
            ),
        ] {
            let mut row = entry(1);
            row["time_per_move"] = json!(seconds);
            row["speed"] = json!(top);
            row["json"]["time_control"] = json!({"speed":control});
            let body = json!({"active_games":[row]}).to_string();
            let game = parse(body.as_bytes()).unwrap().games.pop().unwrap();
            assert_eq!(game.terms.speed(), Some(speed));
            assert_eq!(game.preview.is_some(), speed == Speed::Correspondence);
            assert_eq!(game.move_number, Some(1));
            assert_eq!(game.terms.system, None);
        }

        let mut unknown = entry(1);
        unknown["json"]["time_control"] = json!({"speed":"x".repeat(40),"system":"y".repeat(40)});
        let mut rules = entry(2);
        rules["json"]["rules"] = json!("nz");
        let mut too_large = entry(3);
        too_large["json"]["time_control"] = json!({"extra":"x".repeat(8192)});
        let body = json!({"active_games":[unknown,rules,too_large]}).to_string();
        let list = parse(body.as_bytes()).unwrap();
        assert_eq!(list.skipped, 1);
        assert_eq!(list.games[0].terms.speed(), Some(Speed::Unsupported));
        assert_eq!(list.games[0].terms.system, Some(ClockSystem::Unsupported));
        assert_eq!(list.games[0].time_control, json!({}));
        assert_eq!(list.games[1].terms.rules, Some(Rules::Unsupported));
        assert!(list.games.iter().all(|game| game.preview.is_none()));
    }

    #[test]
    fn thumbnails_replay_setup_handicap_captures_and_passes() {
        let mut a = json!({
            "id": 1, "black": {"id":7,"username":"A"}, "white":{"id":9,"username":"B"},
            "width":9, "height":9, "time_per_move":86400,
            "json":{"phase":"play","rules":"japanese","initial_state":{"black":"ba","white":"aa"},
                    "moves":[[0,1]]}
        });
        let mut b = a.clone();
        b["id"] = json!(2);
        b["width"] = json!(13);
        b["height"] = json!(13);
        b["json"] = json!({"phase":"play","rules":"chinese","handicap":2,
                           "free_handicap_placement":true,"moves":"ddmm.."});
        let mut c = a.clone();
        c["id"] = json!(3);
        c["width"] = json!(19);
        c["height"] = json!(19);
        c["json"] = json!({"phase":"play","rules":"aga","handicap":2,"moves":[[0,0]]});
        let mut bad = a.clone();
        bad["id"] = json!(4);
        bad["json"]["moves"] = json!([[0, 1], [9, 9]]);
        let mut missing = a.clone();
        missing["id"] = json!(5);
        missing["json"].as_object_mut().unwrap().remove("moves");
        a["json"]["initial_player"] = json!("black");
        let mut null_setup = a.clone();
        null_setup["id"] = json!(6);
        null_setup["json"]["initial_state"] = Value::Null;
        let body = json!({"active_games":[a,b,c,bad,missing,null_setup]}).to_string();
        let overview = parse(body.as_bytes()).unwrap();
        assert_eq!(overview.skipped, 0);
        let [a, b, c, bad, missing, null_setup] = overview.games.as_slice() else {
            panic!("expected six rows");
        };
        assert_eq!(
            a.preview.as_deref(),
            Some(format!("0100000003{}", "0".repeat(71)).as_str())
        );
        let b_cells = b.preview.as_deref().unwrap().as_bytes();
        assert_eq!(b_cells.len(), 169);
        assert_eq!(
            (b_cells[42], b_cells[168], b.move_number),
            (b'1', b'1', Some(3))
        );
        assert_eq!(b_cells.iter().filter(|&&v| v != b'0').count(), 2);
        let c_cells = c.preview.as_deref().unwrap().as_bytes();
        assert_eq!(c_cells.len(), 361);
        assert_eq!((c_cells[0], c_cells[72], c_cells[288]), (b'4', b'1', b'1'));
        assert_eq!(c_cells.iter().filter(|&&v| v != b'0').count(), 3);
        assert_eq!((bad.move_number, bad.preview.as_ref()), (Some(2), None));
        assert_eq!(
            (missing.move_number, missing.preview.as_ref()),
            (None, None)
        );
        assert_eq!(
            (null_setup.move_number, null_setup.preview.as_ref()),
            (Some(1), None)
        );
    }

    #[test]
    fn only_a_valid_empty_array_means_no_games() {
        let empty = parse(br#"{"active_games":[]}"#).unwrap();
        assert!(empty.games.is_empty());
        for invalid in [
            r#"{"error":"discard"}"#,
            "[[]]",
            r#"{"active_games":null}"#,
            r#"{"active_games":{}}"#,
            r#"{"active_games":[{"id":1}]}"#,
            r#"{"active_games":[}"#,
            r#"{"active_games":[]} junk"#,
        ] {
            assert_eq!(
                parse(invalid.as_bytes()).unwrap_err(),
                OverviewError::Invalid
            );
        }
        let rows = vec![
            json!({"id":1,"black":{"id":7,"username":"A"},"white":{"id":9,"username":"B"},
            "width":9,"height":9,"json":{"phase":"play"}});
            MAX_GAMES + 1
        ];
        let body = serde_json::to_vec(&json!({"active_games":rows})).unwrap();
        assert_eq!(parse(&body).unwrap_err(), OverviewError::Invalid);
    }
}
