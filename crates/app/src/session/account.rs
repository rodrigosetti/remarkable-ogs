//! The worker generation outlives each identity. Socket loss retains the
//! identity and board; switching accounts discards all account-scoped state.
use super::{Activity, Intent, Session, roster::Roster};
use goban_core::Speed;
use goban_ogs::{LoginOptions, PlayerRank, Request};
use serde_json::{Value, json};
use std::{collections::HashMap, time::SystemTime};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Launch,
    SigningIn,
    Connected,
    Reconnecting,
    Leaving,
}

pub(super) struct Account {
    pub access: Access,
    pub generation: u64,
    pub user: u64,
    pub name: String,
    pub rank: PlayerRank,
    pub login_options: LoginOptions,
    pub pairing: Option<Value>,
    pub anchor: Option<(i64, u64)>,
    // Notifications can precede automatch/start or a manual Resume.
    game_notices: HashMap<String, u64>,
}

fn login_options() -> LoginOptions {
    // The loopback worker has no phone pairing or saved accounts.
    if cfg!(feature = "acceptance") {
        LoginOptions::default()
    } else {
        goban_ogs::login_options()
    }
}

impl Account {
    pub fn new(local: bool) -> Self {
        Self {
            access: if local {
                Access::Connected
            } else {
                Access::Launch
            },
            generation: 0,
            user: if local { 7 } else { 0 },
            name: String::new(),
            rank: PlayerRank::default(),
            login_options: if local {
                LoginOptions::default()
            } else {
                login_options()
            },
            pairing: None,
            anchor: None,
            game_notices: HashMap::new(),
        }
    }

    pub fn active(&self) -> bool {
        matches!(self.access, Access::Connected | Access::Reconnecting)
    }

    pub fn current(&self, generation: u64) -> bool {
        self.access == Access::Connected && self.generation == generation
    }

    pub fn login_request(&mut self, intent: &Intent) -> Option<Request> {
        let request = match intent {
            Intent::Login if self.access == Access::Launch => Request::Login,
            Intent::Forget if self.login_options.saved && self.access == Access::Launch => {
                Request::Forget
            }
            Intent::CancelLogin if self.pairing.take().is_some() => Request::CancelLogin,
            _ => return None,
        };
        self.access = Access::SigningIn;
        Some(request)
    }

    fn disconnect(&mut self) {
        if self.access == Access::Connected {
            self.access = Access::Reconnecting;
        }
        self.anchor = None;
        self.game_notices.clear();
    }

    fn clear(&mut self) {
        self.disconnect();
        self.user = 0;
        self.name.clear();
        self.rank = PlayerRank::default();
        self.pairing = None;
    }

    pub fn idle(&mut self) {
        self.access = Access::Launch;
        self.login_options = login_options();
    }
}

impl Session {
    pub fn online(&self) -> bool {
        self.account.access == Access::Connected
    }

    pub fn simulate_connection(&mut self, online: bool) {
        debug_assert!(self.local);
        self.account.access = if online {
            Access::Connected
        } else {
            Access::Reconnecting
        };
        self.status();
    }

    pub(super) fn server_ms(&self, now: u64) -> i64 {
        if self.local {
            return 0;
        }
        self.account.anchor.map_or_else(
            || {
                let millis = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                i64::try_from(millis).unwrap_or(i64::MAX)
            },
            |(server, mono)| server.saturating_add_unsigned(now.saturating_sub(mono)),
        )
    }

    fn clear_account(&mut self) {
        self.account.clear();
        self.pending = None;
        self.activity = Activity::Lobby;
        self.game = None;
        self.roster = Roster::default();
    }

    pub(super) fn logout(&mut self) {
        self.clear_account();
        self.account.access = Access::Leaving;
        self.requests.push(Request::Logout);
    }

    pub(super) fn login_required(&mut self, note: String) {
        self.clear_account();
        self.account.idle();
        self.note = note;
    }

    pub(super) fn connected(
        &mut self,
        generation: u64,
        id: u64,
        username: String,
        rank: PlayerRank,
        now: u64,
    ) {
        if self.account.user != 0 && self.account.user != id {
            self.clear_account();
        } else if self.online() {
            self.lost();
        }
        self.account.generation = generation;
        self.account.access = Access::Connected;
        self.account.pairing = None;
        self.account.user = id;
        self.account.name = username;
        self.account.rank = rank;
        self.note.clear();
        if self.subscription().is_some() {
            self.rejoin(now);
        } else {
            self.list_searches();
        }
        self.refresh();
    }

    pub(super) fn lost(&mut self) {
        self.account.disconnect();
        self.roster.disconnect();
        self.pending = None;
    }

    pub(super) fn recover(&mut self) {
        if self.online() {
            self.lost();
            self.requests
                .push(Request::Reconnect(self.account.generation));
        }
    }

    pub(super) fn notification(&mut self, data: &Value) {
        let Some(id) = data["id"].as_str().filter(|id| !id.is_empty()) else {
            return;
        };
        match data["type"].as_str() {
            Some("delete") => {
                self.account.game_notices.remove(id);
            }
            Some("gameStarted" | "gameEnded") => {
                if let Some(game_id) = data["game_id"].as_u64() {
                    self.account.game_notices.insert(id.into(), game_id);
                    self.dismiss_live_notices();
                }
            }
            _ => (),
        }
    }

    pub(super) fn dismiss_live_notices(&mut self) {
        let Some(sub) = self.subscription() else {
            return;
        };
        if self.game.is_none() || sub.origin.speed() != Speed::Live {
            return;
        }
        let game_id = sub.id;
        // Fire and forget: never replace a pending game command or its deadline.
        for (id, _) in self
            .account
            .game_notices
            .extract_if(|_, game| *game == game_id)
        {
            self.requests.push(Request::Send {
                generation: self.account.generation,
                frame: json!(["notification/delete", {"notification_id":id}]),
            });
        }
    }
}
