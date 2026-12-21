use crate::score::{Score, Scoring};
use goban_core::{Board, BoardSize, Clock, Display};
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
    pub clock: Option<Clock>,
    pub start: bool,
    pub paused: bool,
    pub accepted: [bool; 2],
    pub proposal: String,
    removed: BTreeSet<usize>,
    scoring: Scoring,
    pub score: Option<Score>,
    pub ids: [u64; 2],
    pub undo: Option<UndoRequest>,
    loaded_moves: usize,
    tc: Value,
    last_stamp: i64,
    shown: [Option<Display>; 2],
}

fn duration(seconds: &Value) -> String {
    match seconds.as_u64() {
        Some(s) if s > 0 && s % 3600 == 0 => format!("{}h", s / 3600),
        Some(s) if s > 0 && s % 60 == 0 => format!("{}m", s / 60),
        _ => format!("{seconds}s"),
    }
}

impl Game {
    pub fn offline(mine: u8, opponent: String, remote: bool, size: BoardSize) -> Self {
        let rules = if remote { "AGA" } else { "Chinese" };
        let mut names = ["You".into(), opponent];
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
            terms: format!("{rules}  /  Untimed  /  Komi {}", crate::gtp::KOMI),
            result: String::new(),
            clock: None,
            start: false,
            paused: false,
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
            tc: Value::Null,
            last_stamp: 0,
            shown: [None, None],
        }
    }

    pub fn my_turn(&self) -> bool {
        self.phase == Phase::Play
            && !self.paused
            && self.undo.is_none()
            && self.board.turn() == self.mine
    }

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
        let removed = board.size().decode_points(&proposal)?;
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
            clock: Some(clock),
            last_stamp: wire["last_move"].as_i64().unwrap_or_default(),
            shown: [None, None],
            accepted,
            proposal,
            removed,
            scoring: Scoring::from_game(data)?,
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

    pub fn finish(&mut self, data: &Value) -> Result<(), String> {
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
        let margin = outcome
            .strip_suffix(" points")
            .or_else(|| outcome.strip_suffix(" point"))
            .and_then(|n| n.parse::<f64>().ok());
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
                    || (winner == "Black wins" && margin == Some(diff))
                    || (winner == "White wins" && margin == Some(-diff))
            });
        self.phase = Phase::Finished;
        Ok(())
    }

    pub fn snapshot(&self, ui: &mut Vec<Value>) {
        ui.push(json!({
            "kind": "board",
            "size": self.board.size().side(),
            "cells": self.board.cells(),
            "last": self.board.history().last().copied().flatten().map_or(-1, |p| p as i32)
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

    pub fn finish_local(&mut self) {
        self.result = self
            .score
            .as_ref()
            .expect("active scoring proposal")
            .result();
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
        self.proposal = s.to_owned();
        Ok(())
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
                self.proposal = s.to_owned();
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
        let stamp = wire["last_move"].as_i64().ok_or("Missing last move")?;
        if stamp < self.last_stamp {
            return Ok(());
        }
        let clock = Clock::from_wire(wire, &self.tc, server, now)?;
        self.last_stamp = stamp;
        self.start = wire["start_mode"] == true;
        self.paused = !self.start && clock.active() == 0;
        self.clock = Some(clock);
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
        if self.start {
            self.emit_clock(self.board.turn(), now, ui);
        } else if let Some(clock) = &self.clock
            && clock.active() != 0
        {
            self.emit_clock(clock.active(), now, ui);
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
        let point = self.board.size().unpack(&data["move"])?;
        if n > 0 && self.board.history().get(n - 1) == Some(&point) {
            return Ok(false);
        }
        if n != self.board.history().len() + 1 {
            return Err("Out-of-order move".into());
        }
        self.apply(point, now, ui)?;
        Ok(true)
    }

    pub fn place(&mut self, point: Option<usize>, ui: &mut Vec<Value>) -> Result<(), String> {
        let changes = self.board.play(point)?;
        self.undo = None;
        ui.push(json!({"kind":"delta","changes":changes,"last":point.map_or(-1,|p|p as i32)}));
        Ok(())
    }

    fn apply(&mut self, point: Option<usize>, now: u64, ui: &mut Vec<Value>) -> Result<(), String> {
        self.place(point, ui)?;
        if let Some(clock) = &mut self.clock
            && clock.active() != self.board.turn()
        {
            clock.played(self.board.turn(), now);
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
