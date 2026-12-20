use goban_core::{Board, Clock, Display, decode, encode, unpack};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const FIXTURE: &str = include_str!("../../../tests/fixtures/game.json");

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Phase {
    Play,
    Scoring,
    Finished,
}

#[derive(Clone, Copy, serde::Serialize)]
pub struct UndoRequest {
    pub mine: bool,
    pub count: usize,
}

pub struct Game {
    pub board: Board,
    pub phase: Phase,
    pub mine: u8,
    pub names: [String; 2],
    pub terms: String,
    pub result: String,
    pub clock: Clock,
    pub start: bool,
    pub paused: bool,
    pub accepted: [bool; 2],
    pub proposal: String,
    pub removed: BTreeSet<usize>,
    pub ids: [u64; 2],
    pub undo: Option<UndoRequest>,
    loaded_moves: usize,
    tc: Value,
    last_stamp: i64,
    shown: [Option<Display>; 2],
}

fn points(s: &str) -> Result<BTreeSet<usize>, String> {
    if !s.is_ascii() || s.len() % 2 != 0 {
        return Err("Invalid score proposal".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| decode(&s[i..i + 2])?.ok_or_else(|| "Pass in score proposal".into()))
        .collect()
}

fn duration(seconds: &Value) -> String {
    match seconds.as_u64() {
        Some(s) if s > 0 && s % 3600 == 0 => format!("{}h", s / 3600),
        Some(s) if s > 0 && s % 60 == 0 => format!("{}m", s / 60),
        _ => format!("{seconds}s"),
    }
}

impl Game {
    pub fn new(data: &Value, user: u64, server: i64, now: u64) -> Result<Self, String> {
        let board = Board::from_data(data)?;
        let players = &data["players"];
        let tc = &data["time_control"];
        if tc["speed"] != "live" {
            return Err(format!(
                "Only live games are supported, not {}",
                tc["speed"].as_str().unwrap_or("unspecified speed")
            ));
        }
        let ids = ["black", "white"].map(|k| players[k]["id"].as_u64().unwrap_or(0));
        let mine = ids
            .iter()
            .position(|&id| id == user && user != 0)
            .ok_or("You are not a player in this game")? as u8
            + 1;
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
        let clock = Clock::from_wire(wire, tc, server, now)?;
        let rules = match data["rules"].as_str() {
            Some("aga") => "AGA",
            Some("chinese") => "Chinese",
            _ => "Japanese",
        };
        let timing = if tc["system"] == "fischer" {
            format!(
                "Fischer {} + {}s (max {})",
                duration(&tc["initial_time"]),
                tc["time_increment"],
                duration(&tc["max_time"])
            )
        } else {
            format!(
                "{}s + {} × {}s",
                tc["main_time"], tc["periods"], tc["period_time"]
            )
        };
        let terms = format!(
            "{rating}  /  {rules}  /  {timing}  /  H{}  /  Komi {}",
            data["handicap"], data["komi"]
        );
        let start = wire["start_mode"] == true;
        let phase = match data["phase"].as_str() {
            Some("play") => Phase::Play,
            Some("stone removal") => Phase::Scoring,
            Some("finished") => Phase::Finished,
            _ => return Err("Unsupported game phase".into()),
        };
        let proposal = data["removed"].as_str().unwrap_or_default().to_owned();
        let removed = points(&proposal)?;
        let accepted =
            ["black", "white"].map(|k| players[k]["accepted_stones"].as_str() == Some(&proposal));
        let mut game = Self {
            loaded_moves: board.history().len(),
            undo: None,
            board,
            mine,
            names,
            terms,
            result: String::new(),
            phase,
            ids,
            tc: tc.clone(),
            start,
            paused: !start && clock.active() == 0,
            clock,
            last_stamp: wire["last_move"].as_i64().unwrap_or_default(),
            shown: [None, None],
            accepted,
            proposal,
            removed,
        };
        game.set_undo(
            &data["undo_requested"],
            &data["undo_requested_by"],
            &data["undo_requested_move_count"],
        );
        if phase == Phase::Finished {
            game.finish(data);
        }
        Ok(game)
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
            count.as_u64().unwrap_or(0)
        };
        if count == 0 || count > n as u64 {
            return false;
        }
        self.undo = Some(UndoRequest {
            mine,
            count: count as usize,
        });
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

    pub fn finish(&mut self, data: &Value) {
        let winner = match &data["winner"] {
            Value::String(s) if s == "black" => "Black wins",
            Value::String(s) if s == "white" => "White wins",
            id if *id == self.ids[0] => "Black wins",
            id if *id == self.ids[1] => "White wins",
            id if *id == 0 || *id == "tie" => "Draw",
            _ => "Game over",
        };
        let outcome = data["outcome"].as_str().unwrap_or("Finished");
        self.result = if ["Cancellation", "No Result"].contains(&outcome) {
            outcome.to_owned()
        } else {
            format!("{winner} · {outcome}")
        };
        if let (Some(b), Some(w)) = (
            data["score"]["black"]["total"].as_f64(),
            data["score"]["white"]["total"].as_f64(),
        ) {
            self.result.push_str(&format!("  (B {b} : W {w})"));
        }
        self.phase = Phase::Finished;
    }

    pub fn snapshot(&self, ui: &mut Vec<Value>) {
        ui.push(json!({"kind":"board", "cells":self.board.cells(), "last":self.board.history().last().copied().flatten().map_or(-1,|p|p as i32)}));
        self.marks(ui);
    }

    fn marks(&self, ui: &mut Vec<Value>) {
        ui.push(json!({"kind":"marks","points":self.removed}));
    }

    pub fn change_proposal(&mut self, s: &str, ui: &mut Vec<Value>) -> Result<(), String> {
        let next = points(s)?;
        if next != self.removed {
            self.accepted = [false; 2];
            self.removed = next;
            self.marks(ui);
        }
        self.proposal = s.to_owned();
        Ok(())
    }

    pub fn mark_group(&self, p: usize) -> (String, bool) {
        let group = self.board.group(p);
        let stones = if group.is_empty() {
            encode(Some(p))
        } else {
            group.into_iter().map(|i| encode(Some(i))).collect()
        };
        (stones, !self.removed.contains(&p))
    }

    pub fn accept(&mut self, data: &Value) -> Result<(), String> {
        if data["phase"] == "finished" {
            self.finish(data);
        } else if let Some(s) = data["stones"].as_str()
            && points(s)? == self.removed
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
        let stamp = wire["last_move"].as_i64().ok_or("Missing last move")?;
        if stamp < self.last_stamp {
            return Ok(());
        }
        self.clock = Clock::from_wire(wire, &self.tc, server, now)?;
        self.last_stamp = stamp;
        self.start = wire["start_mode"] == true;
        self.paused = !self.start && self.clock.active() == 0;
        Ok(())
    }

    fn emit_clock(&mut self, color: u8, now: u64, ui: &mut Vec<Value>) {
        let shown = &mut self.shown[color as usize - 1];
        let display = self.clock.display(color, now);
        if shown.as_ref() != Some(&display) {
            ui.push(json!({"kind":"clock","color":color,"value":display}));
            *shown = Some(display);
        }
    }

    pub fn tick(&mut self, now: u64, ui: &mut Vec<Value>) {
        if self.start {
            self.emit_clock(self.board.turn(), now, ui);
        } else if self.clock.active() != 0 {
            self.emit_clock(self.clock.active(), now, ui);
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
        now: u64,
        ui: &mut Vec<Value>,
    ) -> Result<bool, String> {
        let n = data["move_number"].as_u64().ok_or("Missing move number")? as usize;
        let point = unpack(&data["move"])?;
        if n > 0 && self.board.history().get(n - 1) == Some(&point) {
            return Ok(false);
        }
        if n != self.board.history().len() + 1 {
            return Err("Out-of-order move".into());
        }
        self.apply(point, now, ui)?;
        Ok(true)
    }

    fn apply(&mut self, point: Option<usize>, now: u64, ui: &mut Vec<Value>) -> Result<(), String> {
        let changes = self.board.play(point)?;
        self.undo = None;
        ui.push(json!({"kind":"delta","changes":changes,"last":point.map_or(-1,|p|p as i32)}));
        if self.clock.active() != self.board.turn() {
            self.clock.played(self.board.turn(), now);
        }
        self.start = false;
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
            (0..361)
                .map(|i| (i * 47 + 180) % 361)
                .find(|&p| self.board.check(Some(p)).is_ok())
        });
        self.apply(reply, now, ui)?;
        if point.is_none() {
            self.phase = Phase::Scoring;
        }
        Ok(())
    }

    pub fn local_mark(
        &mut self,
        stones: &str,
        remove: bool,
        ui: &mut Vec<Value>,
    ) -> Result<(), String> {
        for p in points(stones)? {
            if remove {
                self.removed.insert(p);
            } else {
                self.removed.remove(&p);
            }
        }
        self.proposal = self.removed.iter().map(|&p| encode(Some(p))).collect();
        self.marks(ui);
        Ok(())
    }
}
