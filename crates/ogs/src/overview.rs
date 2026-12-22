//! The overview embeds complete game records. Borrow one row at a time and
//! count moves without constructing a board, move vector or overview DOM.
use std::fmt;

use serde::{
    Deserialize, Deserializer,
    de::{Error, IgnoredAny, SeqAccess, Visitor},
};
use serde_json::{Value, value::RawValue};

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
    pub rules: Option<String>,
    pub ranked: Option<bool>,
    pub private: Option<bool>,
    pub rengo: Option<bool>,
    pub bot_game: Option<bool>,
    pub move_number: Option<u32>,
    pub time_per_move: Option<f64>,
    // Only clock inputs, in the wire shape consumed by goban_core.
    pub time_control: Value,
    pub clock: Value,
    pub pause_control: Value,
    pub paused_since: Option<f64>,
}

#[derive(Deserialize)]
struct Row {
    id: u64,
    black: Player,
    white: Player,
    width: u32,
    height: u32,
    time_per_move: Option<f64>,
    ranked: Option<bool>,
    private: Option<bool>,
    rengo: Option<bool>,
    bot_game: Option<bool>,
    json: Data,
}

#[derive(Deserialize)]
struct Data {
    phase: String,
    rules: Option<String>,
    ranked: Option<bool>,
    private: Option<bool>,
    rengo: Option<bool>,
    bot_game: Option<bool>,
    players: Option<Players>,
    removed: Option<String>,
    #[serde(default, rename = "moves", deserialize_with = "move_count")]
    move_number: Option<u32>,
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

fn move_count<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    struct Count;
    impl<'de> Visitor<'de> for Count {
        type Value = Option<u32>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("moves")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut n = 0;
            while seq.next_element::<IgnoredAny>()?.is_some() {
                n += 1;
            }
            Ok(Some(n))
        }
    }
    d.deserialize_seq(Count)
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

impl Row {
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
                player.accepted = state
                    .accepted_stones
                    .as_ref()
                    .zip(data.removed.as_ref())
                    .map(|(accepted, proposal)| accepted == proposal)
                    .or(state.accepted)
                    .or(player.accepted);
            }
        }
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
        Some(ActiveGame {
            id: self.id,
            black: self.black,
            white: self.white,
            width: self.width,
            height: self.height,
            phase: data.phase,
            rules: data.rules,
            ranked: data.ranked.or(self.ranked),
            private: data.private.or(self.private),
            rengo: data.rengo.or(self.rengo),
            bot_game: data.bot_game.or(self.bot_game),
            move_number: data.move_number,
            time_per_move: self.time_per_move,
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
    let length = response.content_length().unwrap_or(0);
    if length > MAX_BYTES as u64 {
        return Err(OverviewError::TooLarge);
    }
    let mut body = Vec::with_capacity(length as usize);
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
        let mut broken = public.clone();
        broken["json"]["moves"] = json!("bad");
        let body =
            json!({"active_games": [public, null, broken, private], "messages": ["discard"]});
        let list = parse(&serde_json::to_vec(&body).unwrap()).unwrap();
        assert_eq!((list.games.len(), list.skipped), (2, 2));
        let a = &list.games[0];
        assert_eq!((a.id, a.private, a.move_number), (1, Some(false), Some(0)));
        assert_eq!(a.clock["black_time"], 30000);
        assert_eq!(a.clock["paused"], true);
        assert_eq!(a.time_per_move, Some(3600.0));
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
