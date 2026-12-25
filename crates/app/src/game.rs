use crate::{
    gtp::Engine,
    score::{Score, Scoring},
};
use goban_app::library::GameId;
use goban_core::record::{Color, GameRecord, GameResult, Metadata, Player, RecordError, Source};
use goban_core::{
    Board, BoardSize, Clock, ClockSystem, Display, PauseReason, Rules, Speed, score_accepted,
};
use goban_ogs::PlayerRank;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use time::{Date, OffsetDateTime, format_description::well_known::Iso8601};

pub const FIXTURE: &str = include_str!("../../../tests/fixtures/game.json");

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Phase {
    Play,
    Scoring,
    Finished,
}

fn check_clock_players(wire: &Value, ids: [u64; 2]) -> Result<(), String> {
    if !wire.is_null() && (wire["black_player_id"] != ids[0] || wire["white_player_id"] != ids[1]) {
        return Err("Clock players do not match this game".into());
    }
    Ok(())
}

// Unlike discovery, a subscribed board must supply explicit clock terms.
fn validated_speed(tc: &Value, expected: Speed) -> Result<Speed, String> {
    let speed = Speed::from(tc["speed"].as_str().ok_or("Unsupported game speed")?);
    if speed == Speed::Unsupported {
        return Err("Unsupported game speed".into());
    }
    let system = ClockSystem::from(tc["system"].as_str().ok_or("Missing clock system")?);
    if speed == Speed::Live && !system.supports(speed) {
        return Err("Choose live byo-yomi or Fischer".into());
    }
    if speed != expected {
        return Err("Game speed does not match the selected mode".into());
    }
    Ok(speed)
}

fn last_point(point: Option<usize>) -> i32 {
    point.map_or(-1, |p| i32::try_from(p).expect("board point fits in i32"))
}

#[derive(Clone, Copy, serde::Serialize)]
pub struct UndoRequest {
    pub mine: bool,
    pub count: usize,
}

fn game_date(data: &Value) -> Option<Date> {
    if let Some(date) = data["game_date"].as_str().and_then(|s| s.get(..10))
        && let Ok(date) = Date::parse(date, &Iso8601::DATE)
        && date.year() > 0
    {
        return Some(date);
    }
    let start = data["start_time"].as_i64().filter(|&s| s > 0)?;
    // OGS timestamps occur in both Unix seconds and milliseconds.
    let seconds = if start >= 1_000_000_000_000 {
        start / 1000
    } else {
        start
    };
    Some(OffsetDateTime::from_unix_timestamp(seconds).ok()?.date())
}

fn point_margin(outcome: &str) -> Option<f64> {
    outcome
        .strip_suffix(" points")
        .or_else(|| outcome.strip_suffix(" point"))
        .and_then(|n| n.parse().ok())
}

fn ogs_win(outcome: &str, winner: Color, margin: Option<f64>) -> Option<GameResult> {
    match outcome {
        "Resignation" => Some(GameResult::Resignation { winner }),
        "Timeout" | "Stone Removal Timeout" => Some(GameResult::Timeout { winner }),
        _ => margin
            .filter(|m| *m > 0.0 && m.is_finite())
            .map(|margin| GameResult::Points { winner, margin }),
    }
}

#[derive(Clone, Copy)]
pub(crate) enum RecordSave {
    Unsaved,
    Retry(GameId),
    Saved(GameId),
}

pub struct Game {
    pub board: Board,
    pub phase: Phase,
    pub mine: u8,
    names: [String; 2],
    engine_label: Option<String>,
    engine_settings: Option<String>,
    played_date: Date,
    outcome: Option<GameResult>,
    pub(crate) record_save: RecordSave,
    pub ranks: [PlayerRank; 2],
    pub terms: String,
    pub result: String,
    pub clock: Option<Clock>,
    pub speed: Option<Speed>,
    pub accepted: [bool; 2],
    pub proposal: String,
    removed: BTreeSet<usize>,
    scoring: Scoring,
    pub score: Option<Score>,
    pub ids: [u64; 2],
    pub undo: Option<UndoRequest>,
    loaded_moves: usize,
    last_stamp: Option<i64>,
    shown: [Option<Display>; 2],
}

impl Game {
    pub fn offline(mine: u8, engine: Engine, remote: bool, size: BoardSize) -> Self {
        let rules = if remote { "AGA" } else { "Chinese" };
        let engine_label = engine
            .settings
            .as_ref()
            .map(|s| format!("{} · {s}", engine.name));
        let mut names = ["You".into(), engine.name];
        if mine == 2 {
            names.swap(0, 1);
        }
        Self {
            board: if remote {
                Board::aga(size)
            } else {
                Board::chinese(size)
            },
            phase: Phase::Play,
            mine,
            names,
            engine_label,
            engine_settings: engine.settings,
            played_date: OffsetDateTime::now_utc().date(),
            outcome: None,
            record_save: RecordSave::Unsaved,
            ranks: Default::default(),
            terms: format!("{rules}  /  Untimed  /  Komi {}", crate::gtp::KOMI),
            result: String::new(),
            clock: None,
            speed: None,
            accepted: [false; 2],
            proposal: String::new(),
            removed: BTreeSet::new(),
            scoring: Scoring {
                japanese: false,
                komi: crate::gtp::KOMI,
                handicap: 0,
            },
            score: None,
            ids: [0; 2],
            undo: None,
            loaded_moves: usize::from(mine == 2),
            last_stamp: None,
            shown: [None, None],
        }
    }

    pub fn display_name(&self, side: usize) -> &str {
        if side != usize::from(self.mine - 1)
            && let Some(label) = &self.engine_label
        {
            return label;
        }
        &self.names[side]
    }

    pub(crate) fn has_record(&self) -> bool {
        self.phase == Phase::Finished && self.outcome.is_some()
    }

    pub fn finished_record(&self, source: Source) -> Result<Option<GameRecord>, RecordError> {
        let (Phase::Finished, Some(result)) = (self.phase, self.outcome) else {
            return Ok(None);
        };
        let [black, white] = [0, 1].map(|i| {
            let name = &self.names[i];
            // A GTP server can include its endpoint even in its `name` reply.
            let endpoint = source == Source::Remote
                && name
                    .split(|c: char| !c.is_ascii_digit() && c != '.')
                    .any(|part| part.trim_matches('.').parse::<std::net::Ipv4Addr>().is_ok());
            Player {
                name: if endpoint {
                    "Remote engine".into()
                } else {
                    name.clone()
                },
                rank: self.ranks[i].label(),
            }
        });
        let metadata = Metadata {
            black,
            white,
            result,
            source,
            engine_settings: self.engine_settings.clone(),
            played_date: self.played_date.to_string(),
            size: self.board.size(),
            rules: self.board.rules(),
            komi: self.scoring.komi,
            handicap: self.board.handicap().into(),
        };
        let (setup, moves) = self.board.record_line();
        GameRecord::new(metadata, setup.clone(), moves).map(Some)
    }

    pub fn system(&self) -> Option<ClockSystem> {
        self.clock.as_ref().map(Clock::system)
    }

    // A blocking reason takes precedence over any number of ordinary pauses.
    pub fn pause(&self) -> Option<(&'static str, bool)> {
        let mut ordinary = None;
        for reason in self.clock.as_ref()?.pause_reasons() {
            ordinary = Some(match reason {
                PauseReason::Weekend => "Weekend",
                PauseReason::Vacation(_) => "Vacation",
                PauseReason::Player(_) => "Player",
                PauseReason::Moderator(_) => return Some(("Moderator", true)),
                PauseReason::Server | PauseReason::System => return Some(("System", true)),
                PauseReason::StoneRemoval => return Some(("Stone removal", true)),
                PauseReason::Unknown => return Some(("Unknown", true)),
            });
        }
        ordinary.map(|label| (label, self.speed != Some(Speed::Correspondence)))
    }

    pub fn awaiting_turn(&self) -> bool {
        // A clock can precede its move broadcast. Never play on the old board.
        self.clock
            .as_ref()
            .is_some_and(|c| c.turn() != 0 && c.turn() != self.board.turn())
    }

    pub fn my_turn(&self) -> bool {
        self.phase == Phase::Play
            && self.undo.is_none()
            && self.board.turn() == self.mine
            && !self.awaiting_turn()
            && !self.pause().is_some_and(|(_, locked)| locked)
    }

    pub fn new(
        data: &Value,
        user: u64,
        expected: Speed,
        server: i64,
        now: u64,
    ) -> Result<Self, String> {
        let speed = validated_speed(&data["time_control"], expected)?;
        let board = Board::from_data(data)?;
        let players = &data["players"];
        let ids = ["black", "white"].map(|k| players[k]["id"].as_u64().unwrap_or(0));
        if ids.contains(&0) || ids[0] == ids[1] {
            return Err("Expected two distinct players".into());
        }
        let mine = if ids[0] == user {
            1
        } else if ids[1] == user {
            2
        } else {
            return Err("You are not a player in this game".into());
        };
        if ["black", "white"]
            .iter()
            .any(|&k| players[k]["bot"] == true)
            || data["bot_game"] == true
        {
            return Err("Only human games are supported".into());
        }
        let names =
            ["black", "white"].map(|k| players[k]["username"].as_str().unwrap_or(k).to_owned());
        let rating = match data["ranked"].as_bool() {
            Some(true) => "Rated",
            Some(false) => "Unrated",
            None => return Err("Missing rating status".into()),
        };
        let wire = &data["clock"];
        check_clock_players(wire, ids)?;
        let clock = Clock::from_game(data, server, now)?;
        let scoring = Scoring::from_game(data, board.rules())?;
        let rules = match board.rules() {
            Rules::Aga => "AGA",
            Rules::Chinese => "Chinese",
            Rules::Japanese => "Japanese",
            Rules::Unsupported => unreachable!("validated board"),
        };
        let terms = format!(
            "{rating}  /  {rules}  /  {}  /  H{}  /  Komi {}",
            clock.terms(),
            data["handicap"],
            data["komi"]
        );
        let phase = match data["phase"].as_str() {
            Some("play") => Phase::Play,
            Some("stone removal") => Phase::Scoring,
            Some("finished") => Phase::Finished,
            _ => return Err("Unsupported game phase".into()),
        };
        let proposal = data["removed"].as_str();
        let accepted = ["black", "white"].map(|k| {
            score_accepted(
                players[k]["accepted_stones"].as_str(),
                proposal,
                players[k]["accepted"].as_bool(),
            ) == Some(true)
        });
        let proposal = proposal.unwrap_or_default().to_owned();
        let removed = board.size().decode_points(&proposal)?;
        let mut game = Self {
            loaded_moves: board.history().len(),
            undo: None,
            board,
            mine,
            names,
            engine_label: None,
            engine_settings: None,
            played_date: game_date(data).unwrap_or_else(|| OffsetDateTime::now_utc().date()),
            outcome: None,
            record_save: RecordSave::Unsaved,
            ranks: ["black", "white"].map(|color| PlayerRank::from_player(&players[color])),
            terms,
            result: String::new(),
            phase,
            ids,
            speed: Some(speed),
            clock: Some(clock),
            last_stamp: wire["last_move"].as_i64(),
            shown: [None, None],
            accepted,
            proposal,
            removed,
            scoring,
            score: None,
        };
        game.set_undo(
            &data["undo_requested"],
            &data["undo_requested_by"],
            &data["undo_requested_move_count"],
        );
        if phase == Phase::Finished {
            game.finish(data)?;
        } else if phase == Phase::Scoring {
            game.begin_scoring()?;
        }
        Ok(game)
    }

    pub fn retain_metadata(&mut self, old: &Self, data: &Value) {
        if self.ids != old.ids {
            return;
        }
        if data["game_date"].is_null() && data["start_time"].is_null() {
            self.played_date = old.played_date;
        }
        if self.phase == Phase::Finished
            && self.outcome.is_none()
            && old
                .outcome
                .is_some_and(|result| self.compatible_refresh(data, result))
        {
            self.outcome = old.outcome;
            self.result.clone_from(&old.result);
        }
        if self.has_record() {
            self.record_save = old.record_save;
        }
        for (i, side) in ["black", "white"].into_iter().enumerate() {
            if !data["players"][side]["username"].is_string() {
                self.names[i].clone_from(&old.names[i]);
            }
            self.ranks[i] = self.ranks[i].or(old.ranks[i]);
        }
    }

    pub fn can_request_undo(&self, local: bool) -> bool {
        self.phase == Phase::Play
            && self.undo.is_none()
            && if local {
                self.board.history().len() > self.loaded_moves
            } else {
                self.board.last_move_number(self.mine) > 0
            }
    }

    pub fn set_undo(&mut self, number: &Value, by: &Value, count: &Value) -> bool {
        let n = self.board.history().len();
        let number = number.as_u64().or_else(|| number.as_str()?.parse().ok());
        if self.phase != Phase::Play || n == 0 || number != Some(n as u64) {
            return false;
        }
        let mine = if by.is_null() {
            // Legacy requests were for the last player's move.
            self.board.last_move_number(self.mine) == n
        } else if *by == self.ids[self.mine as usize - 1] {
            true
        } else if *by == self.ids[2 - self.mine as usize] {
            false
        } else {
            return false;
        };
        let count = if count.is_null() {
            1
        } else {
            count
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0)
        };
        if count == 0 || count > n {
            return false;
        }
        self.undo = Some(UndoRequest { mine, count });
        true
    }

    pub fn undo_practice(&mut self, ui: &mut Vec<Value>) -> Result<(), String> {
        // Replay only completed turns before the human move and its instant reply.
        let mut board = Board::from_data(&serde_json::from_str(FIXTURE).expect("bundled game"))?;
        let moves = self.board.history();
        board.replay(&moves[self.loaded_moves..moves.len() - 2])?;
        self.board = board;
        self.snapshot(ui);
        Ok(())
    }

    fn winner_color(&self, id: &Value) -> Option<Color> {
        if *id == "black" || *id == self.ids[0] {
            Some(Color::Black)
        } else if *id == "white" || *id == self.ids[1] {
            Some(Color::White)
        } else {
            None
        }
    }

    // Only fill gaps in a finished snapshot. Any supplied field must agree
    // with the confirmed result, including a points margin.
    fn compatible_refresh(&self, data: &Value, confirmed: GameResult) -> bool {
        let winner = match confirmed {
            GameResult::Resignation { winner }
            | GameResult::Timeout { winner }
            | GameResult::Points { winner, .. } => winner,
            GameResult::Draw => return data["winner"].is_null() && data["outcome"].is_null(),
        };
        if !data["winner"].is_null() && self.winner_color(&data["winner"]) != Some(winner) {
            return false;
        }
        data["outcome"].is_null()
            || data["outcome"].as_str().is_some_and(|outcome| {
                ogs_win(outcome, winner, point_margin(outcome)) == Some(confirmed)
            })
    }

    pub fn finish(&mut self, data: &Value) -> Result<(), String> {
        let id = &data["winner"];
        let winner = self.winner_color(id);
        let tie = *id == 0 || *id == "tie";
        let label = match winner {
            Some(Color::Black) => "Black wins",
            Some(Color::White) => "White wins",
            None if tie => "Draw",
            None => "Game over",
        };
        let outcome = data["outcome"].as_str().unwrap_or("Finished");
        self.result = if ["Cancellation", "No Result"].contains(&outcome) {
            outcome.to_owned()
        } else {
            format!("{label} · {outcome}")
        };
        let margin = point_margin(outcome);
        let draw = matches!(outcome, "Draw" | "Jigo" | "Tie");
        let scored = margin.is_some()
            || draw
            || (outcome == "Finished" && data["score"]["black"]["total"].is_number());
        self.score = scored
            .then(|| {
                self.scoring
                    .count(&self.board, &self.removed, &data["score"])
            })
            .transpose()?
            .filter(|score| {
                // A margin-only result must not be paired with a contradictory
                // estimate. Open borders and seki can change the final count.
                let diff = score.rows[0].total - score.rows[1].total;
                score.official
                    || (draw && diff == 0.0)
                    || (winner == Some(Color::Black) && margin == Some(diff))
                    || (winner == Some(Color::White) && margin == Some(-diff))
            });
        // A local estimate, even a matching one, cannot decide an OGS result.
        self.outcome = match outcome {
            "Cancellation" | "No Result" => None,
            _ if draw || tie => Some(GameResult::Draw),
            _ => winner
                .and_then(|color| ogs_win(outcome, color, margin))
                .or_else(|| {
                    self.score
                        .as_ref()
                        .filter(|s| s.official)
                        .map(Score::outcome)
                }),
        };
        self.phase = Phase::Finished;
        Ok(())
    }

    pub fn snapshot(&self, ui: &mut Vec<Value>) {
        ui.push(json!({
            "kind": "board",
            "size": self.board.size().side(),
            "cells": self.board.cells(),
            "last": last_point(self.board.history().last().copied().flatten())
        }));
    }

    pub fn begin_scoring(&mut self) -> Result<(), String> {
        self.score = Some(
            self.scoring
                .count(&self.board, &self.removed, &Value::Null)?,
        );
        self.phase = Phase::Scoring;
        Ok(())
    }

    pub fn finish_resignation(&mut self, winner: u8) {
        let (side, winner) = if winner == 1 {
            ("Black", Color::Black)
        } else {
            ("White", Color::White)
        };
        self.result = format!("{side} wins · Resignation");
        self.outcome = Some(GameResult::Resignation { winner });
        self.phase = Phase::Finished;
    }

    pub fn finish_local(&mut self) {
        let outcome = self
            .score
            .as_ref()
            .expect("active scoring proposal")
            .outcome();
        self.outcome = Some(outcome);
        self.result = Score::result(outcome);
        self.phase = Phase::Finished;
    }

    pub fn resume(&mut self) {
        self.phase = Phase::Play;
        self.removed.clear();
        self.proposal.clear();
        self.accepted = [false; 2];
        self.score = None;
    }

    pub fn change_proposal(&mut self, s: &str) -> Result<(), String> {
        let next = self.board.size().decode_points(s)?;
        if next != self.removed {
            self.accepted = [false; 2];
            self.removed = next;
            if self.phase == Phase::Scoring {
                self.begin_scoring()?;
            }
        }
        s.clone_into(&mut self.proposal);
        Ok(())
    }

    pub fn is_removed(&self, point: usize) -> bool {
        self.removed.contains(&point)
    }

    pub fn mark_group(&self, p: usize) -> Result<(String, bool), String> {
        let group = self.board.group(p);
        let stones = if group.is_empty() {
            self.board.size().encode(Some(p))?
        } else {
            self.board.size().encode_points(group)?
        };
        Ok((stones, !self.removed.contains(&p)))
    }

    pub fn accept(&mut self, data: &Value) -> Result<(), String> {
        if data["phase"] == "finished" {
            if let Some(s) = data["removed"].as_str().or_else(|| data["stones"].as_str()) {
                self.removed = self.board.size().decode_points(s)?;
                s.clone_into(&mut self.proposal);
            }
            self.finish(data)?;
        } else if let Some(s) = data["stones"].as_str()
            && self.board.size().decode_points(s)? == self.removed
        {
            for (i, id) in self.ids.iter().enumerate() {
                if data["player_id"] == *id || data["player_id"] == 0 {
                    self.accepted[i] = true;
                }
            }
        }
        Ok(())
    }

    pub fn update_clock(&mut self, wire: &Value, server: i64, now: u64) -> Result<(), String> {
        let stamp = wire["last_move"].as_i64();
        if stamp.is_some() && stamp < self.last_stamp {
            return Ok(());
        }
        check_clock_players(wire, self.ids)?;
        self.clock
            .as_mut()
            .ok_or("Missing game clock")?
            .refresh(wire, server, now)?;
        self.last_stamp = stamp.or(self.last_stamp);
        Ok(())
    }

    fn emit_clock(&mut self, color: u8, now: u64, ui: &mut Vec<Value>) {
        let shown = &mut self.shown[color as usize - 1];
        let Some(clock) = &self.clock else { return };
        let display = clock.display(color, now);
        if shown.as_ref() != Some(&display) {
            ui.push(json!({"kind":"clock","color":color,"value":display}));
            *shown = Some(display);
        }
    }

    pub fn tick(&mut self, now: u64, ui: &mut Vec<Value>) {
        if let Some(clock) = &self.clock
            && clock.turn() != 0
            && (clock.starting() || clock.active() != 0)
        {
            self.emit_clock(clock.turn(), now, ui);
        }
    }

    pub fn sync_clocks(&mut self, now: u64, ui: &mut Vec<Value>) {
        for color in [1, 2] {
            self.emit_clock(color, now, ui);
        }
    }

    // A duplicate never unlocks a subsequent submission. A gap requires gamedata.
    pub fn broadcast(
        &mut self,
        data: &Value,
        submitted: Option<(usize, Option<usize>)>,
        now: u64,
        ui: &mut Vec<Value>,
    ) -> Result<bool, String> {
        let n = usize::try_from(data["move_number"].as_u64().ok_or("Missing move number")?)
            .map_err(|_| "Out-of-order move")?;
        let point = self.board.size().unpack(&data["move"])?;
        if n > 0 && self.board.history().get(n - 1) == Some(&point) {
            return Ok(false);
        }
        if n != self.board.history().len() + 1 {
            return Err("Out-of-order move".into());
        }
        if submitted.is_some_and(|expected| expected != (n - 1, point)) {
            return Err("Unexpected move".into());
        }
        self.apply(point, now, ui)?;
        Ok(true)
    }

    pub fn place(&mut self, point: Option<usize>, ui: &mut Vec<Value>) -> Result<(), String> {
        let changes = self.board.play(point)?;
        self.undo = None;
        ui.push(json!({"kind":"delta","changes":changes,"last":last_point(point)}));
        Ok(())
    }

    fn apply(&mut self, point: Option<usize>, now: u64, ui: &mut Vec<Value>) -> Result<(), String> {
        self.place(point, ui)?;
        if let Some(clock) = &mut self.clock
            && (clock.starting() || clock.turn() != self.board.turn())
        {
            clock.played(self.board.turn(), now);
        }
        self.sync_clocks(now, ui);
        Ok(())
    }

    pub fn practice(
        &mut self,
        point: Option<usize>,
        now: u64,
        ui: &mut Vec<Value>,
    ) -> Result<(), String> {
        self.apply(point, now, ui)?;
        let reply = point.and_then(|_| {
            let area = self.board.size().area();
            (0..area)
                .map(|i| (i * 47 + area / 2) % area)
                .find(|&p| self.board.check(Some(p)).is_ok())
        });
        self.apply(reply, now, ui)?;
        if point.is_none() {
            self.begin_scoring()?;
        }
        Ok(())
    }

    pub fn local_mark(&mut self, stones: &str, remove: bool) -> Result<(), String> {
        let size = self.board.size();
        for p in size.decode_points(stones)? {
            if remove {
                self.removed.insert(p);
            } else {
                self.removed.remove(&p);
            }
        }
        self.proposal = size.encode_points(self.removed.iter().copied())?;
        self.begin_scoring()
    }
}
