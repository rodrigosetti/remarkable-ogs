//! QML status projection. Board snapshots and clock frames precede this message.
use super::{Operation, Session, account::Access};
use crate::game::{Game, Phase, RecordSave};
use crate::offline::{Offline, Opponent, pending_pass};
use goban_core::{Clock, ClockSystem, Speed};
use serde_json::json;

const TAP_TO_PLAY: &str = "tap-to-play";
const SHOW_COORDINATES: &str = "show-coordinates";

impl Session {
    fn screen(&self, game: Option<&Game>, remote: bool) -> &'static str {
        if self.review.is_some() {
            "review"
        } else if self.library.is_some() {
            "library"
        } else if self.show_settings {
            "settings"
        } else if self.offline.is_some() && game.is_none() {
            if remote { "remote" } else { "offline" }
        } else if !self.account.active() && self.offline.is_none() {
            "signin"
        } else if let Some(g) = game {
            match g.phase {
                Phase::Play => "play",
                Phase::Scoring => "scoring",
                Phase::Finished => "result",
            }
        } else if self.search().is_some() {
            "queue"
        } else if self.roster.show_live {
            "live"
        } else {
            "lobby"
        }
    }

    fn connection(&self, remote: bool, disconnected: bool) -> &'static str {
        if disconnected {
            "Disconnected"
        } else if remote {
            "Remote engine"
        } else if self.offline.is_some() {
            "Offline"
        } else if !self.online() && self.account.active() {
            "Reconnecting"
        } else if self.local {
            "Practice · offline"
        } else if !self.account.active() {
            ""
        } else {
            "Connected"
        }
    }

    fn status_note(
        &self,
        game: Option<&Game>,
        thinking: Option<&Offline>,
        uncertain: bool,
        awaiting_turn: bool,
    ) -> &str {
        // Library and review are local even when an OGS account is reconnecting.
        if self.library.is_some()
            || (game.is_some_and(|g| g.phase == Phase::Finished) && !self.note.is_empty())
        {
            &self.note
        } else if let Some(engine) = thinking {
            if engine.recovering {
                "Reconnecting and restoring moves…"
            } else if engine.remote() {
                if game.is_none() {
                    "Connecting to the engine…"
                } else {
                    "Remote engine is thinking…"
                }
            } else if game.is_none() {
                "Starting GNU Go…"
            } else {
                "GNU Go is thinking…"
            }
        } else if self.subscription().is_some_and(|s| s.failed) {
            "Could not confirm the position. Reconnect to check the game on OGS."
        } else if uncertain {
            "Action unconfirmed. Waiting for the OGS position; nothing will be resent."
        } else if !self.online() && self.account.active() {
            if game.and_then(Game::system) == Some(ClockSystem::Untimed) {
                "Connection lost. Waiting for OGS to confirm the position."
            } else {
                "Connection lost. The server clock may still be running."
            }
        } else if self.account.access == Access::Leaving && self.offline.is_none() {
            "Disconnecting from OGS…"
        } else if self.account.access == Access::SigningIn {
            if self.account.login_options.phone {
                "Connecting to OGS…"
            } else {
                "Complete sign-in in your browser."
            }
        } else if !self.note.is_empty() {
            &self.note
        } else if let Some(op) = self.op() {
            match op {
                Operation::Join => "Synchronizing game…",
                Operation::Cancel => "Canceling search…",
                Operation::Find => "Requesting rated match…",
                Operation::Action => "Waiting for OGS…",
            }
        } else if self.search().is_some() {
            "Searching for a human opponent…"
        } else if let Some(g) = game {
            match g.phase {
                Phase::Scoring if g.accepted[2 - g.mine as usize] => {
                    "Opponent accepted. Check marks before accepting."
                }
                Phase::Scoring if self.local || self.offline.is_some() => {
                    "Tap stones to mark dead groups. Tap empty points to exclude or restore territory."
                }
                Phase::Scoring => "Tap stones to mark dead groups. Accept only if you agree.",
                Phase::Play if awaiting_turn => "Waiting for the matching move or clock from OGS.",
                Phase::Play if g.clock.as_ref().is_some_and(Clock::starting) => {
                    "Waiting for the opening move · start countdown"
                }
                _ => "",
            }
        } else {
            ""
        }
    }

    pub fn status(&mut self) {
        let game = self.current_game();
        let can_act = self.can_act();
        let offline = self.offline.as_ref();
        let thinking = offline.filter(|o| o.busy());
        let remote = offline.is_some_and(Offline::remote);
        let disconnected = offline.is_some_and(Offline::disconnected);
        let (level, settings) = match offline.map(|o| o.opponent) {
            Some(Opponent::GnuGo(level)) => (Some(level), None),
            Some(Opponent::Remote(settings)) => (None, settings),
            None => (None, None),
        };
        let local = self.local || offline.is_some() || self.library.is_some();
        let screen = self.screen(game, remote);
        let connection = self.connection(remote, disconnected);
        let playing = game.filter(|g| g.phase == Phase::Play);
        let awaiting_turn = playing.is_some_and(Game::awaiting_turn);
        let system = game.and_then(Game::system);
        let uncertain = self.submitted().is_some() && self.op() != Some(Operation::Action);
        let note = self.status_note(game, thinking, uncertain, awaiting_turn);
        let mine = game.map_or(1, |g| g.mine);
        let opponent_passed = game.is_some_and(|g| {
            let moves = g.board.history();
            g.phase == Phase::Play
                && g.board.turn() == mine
                && if offline.is_some() {
                    pending_pass(moves)
                } else {
                    matches!(moves, [None] | [.., Some(_), None])
                }
        });
        let size = if let Some(g) = game {
            g.board.size().side()
        } else if let Some(o) = offline {
            o.size.side()
        } else if let Some(search) = self.search() {
            search.sizes[0]
        } else {
            self.quick_match_size.side()
        };
        let mut status = json!({"kind":"status","screen":screen,"local":local,"online":self.online(),"connection":connection,"note":note,
            "size":size,"searchSizes":self.search().map(|s| &s.sizes),
            "untimed":offline.is_some() || system == Some(ClockSystem::Untimed),"level":level,"remote":remote,"disconnected":disconnected,
            "host":settings.map_or_else(String::new, |s|s.address.ip().to_string()),
            "port":settings.map_or(19190, |s|s.address.port()),
            "options":(screen == "remote").then(|| settings.map_or_else(crate::gtp::Options::default, |s|s.options)),
            "phone":self.account.login_options.phone,"saved":self.account.login_options.saved,"pairing":self.account.pairing,"leaving":self.account.access == Access::Leaving,
            "busy":thinking.is_some() || self.account.access == Access::SigningIn || matches!(self.op(),Some(Operation::Cancel|Operation::Join))
                || (game.is_none() && self.subscription().is_some()),"user":self.account.name,"userRank":self.account.rank.label(),
            "mine":mine,"turn":game.map_or(1,|g|g.board.turn()),"moveNo":game.map_or(0,|g|g.board.history().len()),
            "handicapLeft":game.map_or(0,|g|g.board.handicap_left()),
            "opponentPassed":opponent_passed,
            "canUndo":can_act && game.is_some_and(|g|g.can_request_undo(local)),
            "undo":game.and_then(|g|g.undo),
            "black":game.map_or("",|g|g.display_name(0)),"white":game.map_or("",|g|g.display_name(1)),
            "blackRank":game.and_then(|g|g.ranks[0].label()),"whiteRank":game.and_then(|g|g.ranks[1].label()),
            "canPlay":can_act && game.is_some_and(Game::my_turn),"canAct":can_act,"accepted":game.is_some_and(|g|g.accepted[mine as usize-1]),
            "score":game.and_then(|g|g.score.as_ref()),
            "proposal":game.map_or("",|g|g.proposal.as_str()),"terms":game.map_or("",|g|g.terms.as_str()),"result":game.map_or("",|g|g.result.as_str()),
            "resultSaved":self.result_save().map(|save| matches!(save, RecordSave::Saved(_)))});
        let live = self
            .subscription()
            .is_some_and(|sub| sub.origin.speed() == Speed::Live);
        let enabled = |key| self.preferences.get(key).copied().unwrap_or(false);
        status["tapToPlay"] = json!((offline.is_some() || live) && enabled(TAP_TO_PLAY));
        status["showCoordinates"] = json!(enabled(SHOW_COORDINATES));
        if let Some(sub) = self.subscription() {
            status["boardToken"] = json!(sub.token);
            status["correspondence"] = json!(!live);
            status["pending"] = json!(self.submitted().is_some());
            status["uncertain"] = json!(uncertain);
            status["canBackToGames"] = json!(self.can_back());
            status["syncFailed"] = json!(sub.failed);
        }
        if screen == "signin" {
            status["savedName"] = json!(self.account.login_options.username);
        }
        if self.show_settings {
            status["preferences"] = json!(self.preferences);
        }
        if game.is_some_and(|g| g.clock.is_some()) {
            status["clockSystem"] = json!(system);
            status["clockUncertain"] =
                json!(!self.online() || self.op() == Some(Operation::Join) || awaiting_turn);
            if let Some((reason, locked)) = playing.and_then(Game::pause) {
                status["pause"] = json!(reason);
                status["playLocked"] = json!(locked);
            }
        }
        if matches!(screen, "lobby" | "live") && !local {
            self.roster.lobby(self.account.user, &mut status);
        }
        if let Some(review) = &self.review {
            review.present(&mut status);
        } else if let Some(library) = &self.library {
            status["library"] = library.page();
        }
        self.ui.push(status);
    }
}
