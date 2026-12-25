//! The subscription survives socket loss. Only the observed effect of an
//! action is retained, never a command that could be sent twice.
use super::{Activity, Operation, Session, roster};
use crate::game::{Game, Phase};
use goban_core::{
    Speed,
    record::{GameRecord, RecordError, Source},
};
use goban_ogs::Request;
use serde_json::{Value, json};

const AUTO_ADVANCE: &str = "auto-advance";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Action {
    Move { ply: usize, point: Option<usize> },
    RequestUndo,
    AnswerUndo,
    Mark { point: usize, removed: bool },
    Accept,
    Reject,
    Resign,
}

impl Action {
    fn observed(self, game: &Game) -> bool {
        match self {
            Self::Move { ply, point } => game.board.history().get(ply) == Some(&point),
            Self::RequestUndo => game.undo.is_some_and(|u| u.mine),
            Self::AnswerUndo => game.undo.is_none(),
            Self::Mark { point, removed } => game.is_removed(point) == removed,
            Self::Accept => game.accepted[game.mine as usize - 1],
            Self::Reject => game.phase == Phase::Play,
            Self::Resign => game.phase == Phase::Finished,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Origin {
    Automatch,
    List(roster::Selection),
}

impl Origin {
    pub(super) fn speed(self) -> Speed {
        match self {
            Self::List(row) => row.speed,
            Self::Automatch => Speed::Live,
        }
    }
}

pub(super) struct Subscription {
    pub id: u64,
    pub origin: Origin,
    pub token: u64,
    pub failed: bool,
    awaiting_result: bool,
    submitted: Option<Action>,
}

#[derive(PartialEq)]
enum Update {
    Ignored,
    Applied,
    ConfirmedStone,
}

impl Subscription {
    fn resolve(&mut self, confirmed: bool) -> Update {
        let action = self.submitted.take();
        if confirmed && matches!(action, Some(Action::Move { point: Some(_), .. })) {
            Update::ConfirmedStone
        } else {
            Update::Applied
        }
    }

    fn reconcile(&mut self, game: &Game, resync: bool, note: &mut String) -> Update {
        let Some(action) = self.submitted else {
            return Update::Applied;
        };
        let confirmed = action.observed(game);
        // Only a requested resync can establish absence. A duplicate
        // pre-submit snapshot on the same socket is not a rejection.
        if !confirmed && !resync && game.phase != Phase::Finished {
            return Update::Ignored;
        }
        if matches!(action, Action::Move { .. }) {
            *note = if confirmed {
                "Last move confirmed by OGS."
            } else {
                "Last move not confirmed. Check the board before playing."
            }
            .into();
        } else if !confirmed && game.phase != Phase::Finished {
            *note = "Action not confirmed. Check the updated game.".into();
        }
        self.resolve(confirmed)
    }
}

impl Session {
    /// Snapshot for Save game. Practice boards and pending results have no record.
    #[cfg_attr(not(test), expect(dead_code, reason = "Save game action boundary"))]
    pub fn finished_record(&self) -> Result<Option<GameRecord>, RecordError> {
        let Some(game) = self.current_game() else {
            return Ok(None);
        };
        let source = if let Some(offline) = &self.offline {
            if offline.remote() {
                Source::Remote
            } else {
                Source::Offline
            }
        } else if let Some(sub) = self.subscription() {
            Source::Ogs { game_id: sub.id }
        } else {
            return Ok(None);
        };
        game.finished_record(source)
    }

    pub(super) fn subscription(&self) -> Option<&Subscription> {
        match &self.activity {
            Activity::Board(sub) => Some(sub),
            _ => None,
        }
    }

    fn board_mut(&mut self) -> &mut Subscription {
        let Activity::Board(sub) = &mut self.activity else {
            unreachable!("online board")
        };
        sub
    }

    pub(super) fn submitted(&self) -> Option<Action> {
        self.subscription()?.submitted
    }

    pub(super) fn can_back(&self) -> bool {
        self.submitted().is_none()
            && self
                .subscription()
                .is_some_and(|s| s.origin.speed() == Speed::Correspondence)
    }

    pub(super) fn submit(&mut self, action: Action, name: &str, mut data: Value, now: u64) {
        let token = self.next_id;
        let sub = self.board_mut();
        data["game_id"] = json!(sub.id);
        sub.token = token;
        sub.submitted = Some(action);
        self.command(Operation::Action, name, data, now);
    }

    pub(super) fn join(&mut self, id: u64, origin: Origin, now: u64) {
        self.activity = Activity::Board(Subscription {
            id,
            origin,
            token: self.next_id,
            failed: false,
            awaiting_result: false,
            submitted: None,
        });
        self.connect_board(id, now);
    }

    pub(super) fn rejoin(&mut self, now: u64) {
        let token = self.next_id;
        let sub = self.board_mut();
        sub.token = token;
        sub.failed = false;
        let id = sub.id;
        self.connect_board(id, now);
    }

    fn connect_board(&mut self, id: u64, now: u64) {
        self.command(
            Operation::Join,
            "game/connect",
            json!({"game_id":id,"chat":false}),
            now,
        );
    }

    fn route(&mut self, id: Option<u64>) {
        self.requests.push(Request::Game {
            generation: self.account.generation,
            id,
        });
    }

    fn disconnect_board(&mut self) -> bool {
        debug_assert!(self.submitted().is_none());
        self.game = None;
        self.pending = None;
        let Activity::Board(sub) = std::mem::take(&mut self.activity) else {
            return false;
        };
        if self.online() {
            self.send(json!(["game/disconnect",{"game_id":sub.id}]));
        }
        self.route(None);
        true
    }

    pub(super) fn leave(&mut self) {
        if self.disconnect_board() {
            self.refresh();
        }
    }

    fn advance_after_play(&mut self, now: u64) -> bool {
        if !self.preferences.get(AUTO_ADVANCE).copied().unwrap_or(false) {
            return false;
        }
        let Some(sub) = self.subscription() else {
            return false;
        };
        if sub.origin.speed() != Speed::Correspondence {
            return false;
        }
        let previous = sub.id;
        self.disconnect_board();
        self.note.clear();
        // The rejoined board and the account overview can arrive in either order.
        if self.roster.refreshing() {
            self.activity = Activity::Advancing(previous);
        } else if !self.open_next(previous, now) {
            self.refresh();
        }
        true
    }

    pub(super) fn open_next(&mut self, previous: u64, now: u64) -> bool {
        let Some((id, selection)) = self.roster.next_attention(self.account.user, previous) else {
            return false;
        };
        self.join(id, Origin::List(selection), now);
        true
    }

    pub(super) fn load(&mut self, data: &Value, now: u64) -> Result<(), String> {
        if self.subscription().is_some_and(|s| s.awaiting_result) && data["phase"] != "finished" {
            return Ok(());
        }
        let speed = self
            .subscription()
            .map_or(Speed::Live, |s| s.origin.speed());
        let mut game = Game::new(data, self.account.user, speed, self.server_ms(now), now)?;
        if let Some(Subscription {
            id,
            origin: Origin::List(selected),
            ..
        }) = self.subscription()
            && (!selected.matches(&game, data)
                || self.game.is_none()
                    && !self
                        .roster
                        .selection(*id, self.account.user)
                        .is_some_and(|row| row.matches(&game, data)))
        {
            return Err("The selected game has changed".into());
        }
        let resync = self.op() == Some(Operation::Join);
        if let Some(old) = &self.game {
            game.retain_metadata(old, data);
            if old.phase == Phase::Finished && game.phase != Phase::Finished {
                return Ok(());
            }
            if !resync
                && game.phase != Phase::Finished
                && old.board.history().len() > game.board.history().len()
            {
                return Ok(());
            }
        }
        self.note.clear();
        let update = if let Activity::Board(sub) = &mut self.activity {
            let update = sub.reconcile(&game, resync, &mut self.note);
            if update == Update::Ignored {
                return Ok(());
            }
            sub.failed = false;
            update
        } else {
            Update::Applied
        };
        for (id, rank) in game.ids.into_iter().zip(&mut game.ranks) {
            if let Some(sub) = self.subscription() {
                *rank = rank.or(self.roster.rank(sub.id, id));
            }
            if id == self.account.user {
                *rank = rank.or(self.account.rank);
            }
        }
        if let Some(sub) = self.subscription() {
            let id = sub.id;
            self.roster.gamedata(id, data, self.account.user);
            self.roster.board(id, &game, self.server_ms(now), now, true);
        }
        if game.phase != Phase::Finished
            && update == Update::ConfirmedStone
            && self.advance_after_play(now)
        {
            return Ok(());
        }
        game.snapshot(&mut self.ui);
        game.sync_clocks(now, &mut self.ui);
        if let Some(sub) = self.subscription() {
            self.route((game.phase != Phase::Finished).then_some(sub.id));
        }
        self.game = Some(game);
        self.pending = None;
        self.dismiss_live_notices();
        Ok(())
    }

    pub(super) fn check_open(&mut self) {
        if self.game.is_none()
            && let Some(Subscription {
                id,
                origin: Origin::List(_),
                ..
            }) = self.subscription()
            && self.roster.selection(*id, self.account.user).is_none()
        {
            self.leave();
            self.note = "Game no longer available. Check the updated list.".into();
        }
    }

    pub(super) fn failed_sync(&mut self, message: String) {
        // A rejected reconnect says nothing about the preceding submission.
        // Never discard it, or abandon an already open live board.
        if self.submitted().is_some() || self.game.is_some() && !self.can_back() {
            self.board_mut().failed = true;
            self.pending = None;
        } else {
            self.leave();
        }
        self.note = message;
    }

    pub(super) fn reject_action(&mut self) {
        self.board_mut().submitted = None;
    }

    pub(super) fn game_frame(
        &mut self,
        event: &str,
        data: &Value,
        now: u64,
    ) -> Result<bool, String> {
        let Some(sub) = self.subscription() else {
            return Ok(false);
        };
        let id = sub.id;
        let Some(kind) = event.strip_prefix(&format!("game/{id}/")) else {
            return Ok(false);
        };
        if data.get("game_id").is_some_and(|v| *v != id)
            || kind == "gamedata" && data.get("id").is_some_and(|v| *v != id)
            || data["clock"].get("game_id").is_some_and(|v| *v != id)
        {
            return Ok(false);
        }
        if kind == "error" {
            self.rejected();
            return Ok(true);
        }
        if kind == "gamedata" {
            if let Err(error) = self.load(data, now) {
                if self.game.is_none() {
                    self.roster.rejected(id, data, self.account.user);
                }
                self.failed_sync(format!("{error}. Check the game on OGS."));
            }
            return Ok(true);
        }
        let op = self.op();
        if op == Some(Operation::Join)
            && !(kind == "removed_stones_accepted" && data["phase"] == "finished")
        {
            return Ok(false);
        }
        let server = self.server_ms(now);
        let update = self.update_game(id, kind, data, server, now)?;
        if update == Update::Ignored {
            return Ok(false);
        }
        if matches!(
            kind,
            "move" | "clock" | "phase" | "removed_stones" | "removed_stones_accepted"
        ) && let Some(game) = &self.game
        {
            self.roster.board(id, game, server, now, kind == "move");
        }
        if update == Update::ConfirmedStone {
            self.advance_after_play(now);
        }
        Ok(true)
    }

    fn update_game(
        &mut self,
        id: u64,
        kind: &str,
        data: &Value,
        server: i64,
        now: u64,
    ) -> Result<Update, String> {
        let submitted = self.submitted();
        let Some(g) = self.game.as_mut().filter(|g| g.phase != Phase::Finished) else {
            return Ok(Update::Ignored);
        };
        let undo_pending = matches!(submitted, Some(Action::RequestUndo | Action::AnswerUndo));
        let mut resolved = false;
        match kind {
            "move" => {
                let expected = match submitted {
                    Some(Action::Move { ply, point }) => Some((ply, point)),
                    _ => None,
                };
                if !g.broadcast(data, expected, now, &mut self.ui)? {
                    return Ok(Update::Ignored);
                }
                self.note.clear();
                resolved = undo_pending || expected.is_some();
            }
            "clock" => {
                g.update_clock(data, server, now)?;
                g.sync_clocks(now, &mut self.ui);
            }
            "phase" if data == "stone removal" => {
                g.undo = None;
                resolved = undo_pending;
                g.begin_scoring()?;
                self.note.clear();
            }
            "phase" if data == "play" && g.phase == Phase::Scoring => {
                self.roster.invalidate_position(id);
                self.recover();
            }
            "phase" if data == "finished" => {
                self.roster.finish(id);
                self.board_mut().awaiting_result = true;
                self.rejoin(now);
            }
            "removed_stones" if data["all_removed"].is_string() => {
                g.change_proposal(data["all_removed"].as_str().unwrap())?;
                resolved =
                    submitted.is_some_and(|a| matches!(a, Action::Mark { .. }) && a.observed(g));
            }
            "removed_stones_accepted"
                if data["phase"] == "finished"
                    && matches!(submitted, Some(Action::Move { .. })) =>
            {
                self.board_mut().awaiting_result = true;
                self.rejoin(now);
            }
            "removed_stones_accepted" => {
                g.accept(data)?;
                if g.phase == Phase::Finished {
                    self.route(None);
                    resolved = true;
                } else if submitted == Some(Action::Accept) && Action::Accept.observed(g) {
                    resolved = true;
                }
            }
            "undo_requested" => {
                if !g.set_undo(
                    data.get("move_number").unwrap_or(data),
                    &data["requested_by"],
                    &data["undo_move_count"],
                ) {
                    return Ok(Update::Ignored);
                }
                resolved =
                    submitted == Some(Action::RequestUndo) && Action::RequestUndo.observed(g);
                self.note.clear();
            }
            "undo_canceled" if *data == g.board.history().len() => {
                g.undo = None;
                resolved = undo_pending;
                self.note = "Undo canceled.".into();
            }
            // Only a fresh snapshot can restore captures, ko history and both clocks.
            "undo_accepted" => {
                self.roster.invalidate_position(id);
                self.rejoin(now);
            }
            _ => return Ok(Update::Ignored),
        }
        if resolved {
            self.pending = None;
            return Ok(self.board_mut().resolve(kind == "move"));
        }
        Ok(Update::Applied)
    }
}
