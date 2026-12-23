mod roster;

use crate::game::{FIXTURE, Game, Phase};
use crate::offline::{Offline, Opponent, pending_pass};
use crate::settings::{BoardMode, Settings};
use goban_core::{BoardSize, Clock, ClockSystem, Speed};
use goban_ogs::{Event, LoginOptions, PlayerRank, Request};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    time::SystemTime,
};
use uuid::Uuid;

const TAP_TO_PLAY: &str = "tap-to-play";
const AUTO_ADVANCE: &str = "auto-advance";

fn board_size<'de, D: serde::Deserializer<'de>>(input: D) -> Result<BoardSize, D::Error> {
    BoardSize::new(usize::deserialize(input)?).map_err(serde::de::Error::custom)
}

fn match_size(size: BoardSize) -> &'static str {
    match size {
        BoardSize::Nine => "9x9",
        BoardSize::Thirteen => "13x13",
        BoardSize::Nineteen => "19x19",
    }
}

#[derive(Deserialize, Debug)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Intent {
    Login,
    CancelLogin,
    Forget,
    Refresh,
    Live,
    Page {
        page: usize,
    },
    Open {
        id: u64,
    },
    BackToGames,
    Find {
        rated: bool,
        #[serde(default, deserialize_with = "board_size")]
        size: BoardSize,
    },
    Cancel,
    Play {
        point: usize,
    },
    Pass,
    RequestUndo {
        number: usize,
    },
    AcceptUndo {
        number: usize,
        count: usize,
    },
    CancelUndo {
        number: usize,
        mine: bool,
    },
    Resign {
        confirmed: bool,
    },
    Mark {
        point: usize,
    },
    Accept {
        proposal: String,
    },
    Reject,
    Lobby,
    Home,
    Settings,
    BackFromSettings,
    SetPreference {
        key: String,
        enabled: bool,
    },
    Practice,
    Offline,
    StartOffline {
        level: u8,
        color: u8,
        #[serde(default, deserialize_with = "board_size")]
        size: BoardSize,
    },
    Remote,
    StartRemote {
        host: String,
        port: u32,
        options: crate::gtp::Options,
        #[serde(default, deserialize_with = "board_size")]
        size: BoardSize,
    },
    Reconnect,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Operation {
    Join,
    Find,
    Cancel,
    Action,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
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
enum Origin {
    Automatch,
    List(roster::Selection),
}

impl Origin {
    fn speed(self) -> Speed {
        match self {
            Self::List(row) => row.speed,
            Self::Automatch => Speed::Live,
        }
    }
}

#[derive(Clone, Copy)]
struct Subscription {
    id: u64,
    origin: Origin,
    token: u64,
    failed: bool,
    awaiting_result: bool,
}

struct Pending {
    id: u64,
    op: Operation,
    until: u64,
}

struct Search {
    uuid: String,
    // OGS may list a search started elsewhere with several board sizes.
    sizes: Vec<usize>,
}

impl Search {
    fn from_entry(data: &Value) -> Option<Self> {
        let uuid = data["uuid"].as_str().filter(|id| !id.is_empty())?;
        let options = data["size_speed_options"].as_array()?;
        let sizes: Vec<_> = [BoardSize::Nine, BoardSize::Thirteen, BoardSize::Nineteen]
            .into_iter()
            .filter(|&size| {
                options.iter().any(|v| {
                    v["speed"] == "live"
                        && v["size"] == match_size(size)
                        && matches!(v["system"].as_str(), Some("fischer" | "byoyomi"))
                })
            })
            .map(BoardSize::side)
            .collect();
        (!sizes.is_empty()).then(|| Self {
            uuid: uuid.into(),
            sizes,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Launch,
    SigningIn,
    Active,
    Leaving,
}

enum GameUpdate {
    Ignored,
    Applied,
    Resolved,
}

pub struct Session {
    pub ui: Vec<Value>,
    pub requests: Vec<Request>,
    pub game: Option<Game>,
    pub local: bool,
    offline: Option<Offline>,
    settings: Settings,
    preferences: BTreeMap<String, bool>,
    show_settings: bool,
    quick_match_size: BoardSize,
    pub online: bool,
    user: u64,
    name: String,
    rank: PlayerRank,
    generation: u64,
    access: Access,
    login_options: LoginOptions,
    pairing: Option<Value>,
    roster: roster::Roster,
    // Notifications can precede automatch/start or a manual Resume.
    game_notices: HashMap<String, u64>,
    subscription: Option<Subscription>,
    search: Option<Search>,
    next_id: u64,
    pending: Option<Pending>,
    // Survives socket loss, unlike the request and its deadline.
    submitted: Option<Action>,
    note: String,
    anchor: Option<(i64, u64)>,
}

fn login_options() -> LoginOptions {
    // The loopback worker has no phone pairing or saved accounts.
    if cfg!(feature = "acceptance") {
        LoginOptions::default()
    } else {
        goban_ogs::login_options()
    }
}

impl Session {
    pub fn new(local: bool) -> Self {
        Self::with_settings(local, Settings::new())
    }

    pub fn with_settings(local: bool, settings: Settings) -> Self {
        let login_options = if local {
            LoginOptions::default()
        } else {
            login_options()
        };
        Self {
            ui: vec![],
            requests: vec![],
            game: None,
            local,
            offline: None,
            quick_match_size: settings.size(BoardMode::QuickMatch),
            preferences: settings.preferences(),
            settings,
            show_settings: false,
            online: local,
            user: if local { 7 } else { 0 },
            name: String::new(),
            rank: PlayerRank::default(),
            generation: 0,
            access: if local {
                Access::Active
            } else {
                Access::Launch
            },
            login_options,
            pairing: None,
            roster: roster::Roster::default(),
            game_notices: HashMap::new(),
            subscription: None,
            search: None,
            next_id: 2,
            pending: None,
            submitted: None,
            note: String::new(),
            anchor: None,
        }
    }

    pub fn start(&mut self, now: u64) {
        if self.local {
            self.practice(now);
        }
        self.status();
    }
    fn practice(&mut self, now: u64) {
        let data = serde_json::from_str(FIXTURE).expect("bundled game");
        self.load(&data, now).expect("valid fixture");
    }
    fn server_ms(&self, now: u64) -> i64 {
        if self.local {
            return 0;
        }
        self.anchor.map_or_else(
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
    fn op(&self) -> Option<Operation> {
        self.pending.as_ref().map(|p| p.op)
    }
    fn current_game(&self) -> Option<&Game> {
        match &self.offline {
            Some(offline) => offline.game.as_ref(),
            None => self.game.as_ref(),
        }
    }
    fn can_act(&self) -> bool {
        let ready = match &self.offline {
            Some(offline) => !offline.busy() && !offline.disconnected(),
            None => {
                self.online
                    && self.access == Access::Active
                    && self.pending.is_none()
                    && self.submitted.is_none()
                    && !self.subscription.is_some_and(|s| s.failed)
            }
        };
        ready
            && self
                .current_game()
                .is_some_and(|g| g.phase != Phase::Finished)
    }
    fn can_play(&self) -> bool {
        self.can_act() && self.current_game().is_some_and(Game::my_turn)
    }

    fn can_back(&self) -> bool {
        self.submitted.is_none()
            && self
                .subscription
                .is_some_and(|s| s.origin.speed() == Speed::Correspondence)
    }

    fn screen(&self, game: Option<&Game>, remote: bool) -> &'static str {
        if self.show_settings {
            "settings"
        } else if self.offline.is_some() && game.is_none() {
            if remote { "remote" } else { "offline" }
        } else if self.access != Access::Active && self.offline.is_none() {
            "signin"
        } else if let Some(g) = game {
            match g.phase {
                Phase::Play => "play",
                Phase::Scoring => "scoring",
                Phase::Finished => "result",
            }
        } else if self.search.is_some() {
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
        } else if !self.online && self.access == Access::Active {
            "Reconnecting"
        } else if self.local {
            "Practice · offline"
        } else if self.access != Access::Active {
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
        if let Some(engine) = thinking {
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
        } else if self.subscription.is_some_and(|s| s.failed) {
            "Could not confirm the position. Reconnect to check the game on OGS."
        } else if uncertain {
            "Action unconfirmed. Waiting for the OGS position; nothing will be resent."
        } else if !self.online && self.access == Access::Active {
            if game.and_then(Game::system) == Some(ClockSystem::Untimed) {
                "Connection lost. Waiting for OGS to confirm the position."
            } else {
                "Connection lost. The server clock may still be running."
            }
        } else if self.access == Access::Leaving && self.offline.is_none() {
            "Disconnecting from OGS…"
        } else if self.access == Access::SigningIn {
            if self.login_options.phone {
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
        } else if self.search.is_some() {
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
        let offline = self.offline.as_ref();
        let thinking = offline.filter(|o| o.busy());
        let remote = offline.is_some_and(Offline::remote);
        let disconnected = offline.is_some_and(Offline::disconnected);
        let (level, settings) = match offline.map(|o| o.opponent) {
            Some(Opponent::GnuGo(level)) => (Some(level), None),
            Some(Opponent::Remote(settings)) => (None, settings),
            None => (None, None),
        };
        let local = self.local || offline.is_some();
        let screen = self.screen(game, remote);
        let connection = self.connection(remote, disconnected);
        let playing = game.filter(|g| g.phase == Phase::Play);
        let awaiting_turn = playing.is_some_and(Game::awaiting_turn);
        let system = game.and_then(Game::system);
        let uncertain = self.submitted.is_some() && self.op() != Some(Operation::Action);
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
        } else if let Some(search) = &self.search {
            search.sizes[0]
        } else {
            self.quick_match_size.side()
        };
        let mut status = json!({"kind":"status","screen":screen,"local":local,"online":self.online,"connection":connection,"note":note,
            "size":size,"searchSizes":self.search.as_ref().map(|s| &s.sizes),
            "untimed":offline.is_some() || system == Some(ClockSystem::Untimed),"level":level,"remote":remote,"disconnected":disconnected,
            "host":settings.map_or_else(String::new, |s|s.address.ip().to_string()),
            "port":settings.map_or(19190, |s|s.address.port()),
            "options":(screen == "remote").then(|| settings.map_or_else(crate::gtp::Options::default, |s|s.options)),
            "phone":self.login_options.phone,"saved":self.login_options.saved,"pairing":self.pairing,"leaving":self.access == Access::Leaving,
            "busy":thinking.is_some() || self.access == Access::SigningIn || matches!(self.op(),Some(Operation::Cancel|Operation::Join))
                || (game.is_none() && self.subscription.is_some()),"user":self.name,"userRank":self.rank.label(),
            "mine":mine,"turn":game.map_or(1,|g|g.board.turn()),"moveNo":game.map_or(0,|g|g.board.history().len()),
            "handicapLeft":game.map_or(0,|g|g.board.handicap_left()),
            "opponentPassed":opponent_passed,
            "canUndo":self.can_act() && game.is_some_and(|g|g.can_request_undo(local)),
            "undo":game.and_then(|g|g.undo),
            "black":game.map_or("",|g|g.names[0].as_str()),"white":game.map_or("",|g|g.names[1].as_str()),
            "blackRank":game.and_then(|g|g.ranks[0].label()),"whiteRank":game.and_then(|g|g.ranks[1].label()),
            "canPlay":self.can_play(),"canAct":self.can_act(),"accepted":game.is_some_and(|g|g.accepted[mine as usize-1]),
            "score":game.and_then(|g|g.score.as_ref()),
            "proposal":game.map_or("",|g|g.proposal.as_str()),"terms":game.map_or("",|g|g.terms.as_str()),"result":game.map_or("",|g|g.result.as_str())});
        if let Some(sub) = self.subscription {
            status["boardToken"] = json!(sub.token);
            let live = sub.origin.speed() == Speed::Live;
            status["correspondence"] = json!(!live);
            status["tapToPlay"] =
                json!(live && self.preferences.get(TAP_TO_PLAY).copied().unwrap_or(false));
            status["pending"] = json!(self.submitted.is_some());
            status["uncertain"] = json!(uncertain);
            status["canBackToGames"] = json!(self.can_back());
            status["syncFailed"] = json!(sub.failed);
        }
        if screen == "signin" {
            status["savedName"] = json!(self.login_options.username);
        }
        if self.show_settings {
            status["preferences"] = json!(self.preferences);
        }
        if game.is_some_and(|g| g.clock.is_some()) {
            status["clockSystem"] = json!(system);
            status["clockUncertain"] =
                json!(!self.online || self.op() == Some(Operation::Join) || awaiting_turn);
            if let Some((reason, locked)) = playing.and_then(Game::pause) {
                status["pause"] = json!(reason);
                status["playLocked"] = json!(locked);
            }
        }
        if matches!(screen, "lobby" | "live") && !local {
            self.roster.lobby(self.user, &mut status);
        }
        self.ui.push(status);
    }
    fn send(&mut self, frame: Value) {
        self.requests.push(Request::Send {
            generation: self.generation,
            frame,
        });
    }
    fn command(&mut self, op: Operation, name: &str, data: Value, now: u64) {
        let id = self.next_id;
        self.next_id += 1;
        self.pending = Some(Pending {
            id,
            op,
            until: now + 12000,
        });
        self.send(Value::Array(vec![name.into(), data, id.into()]));
    }
    fn submit(&mut self, action: Action, name: &str, mut data: Value, now: u64) {
        let sub = self.subscription.as_mut().expect("online board");
        data["game_id"] = json!(sub.id);
        sub.token = self.next_id;
        self.submitted = Some(action);
        self.command(Operation::Action, name, data, now);
    }

    fn join(&mut self, id: u64, origin: Origin, now: u64) {
        self.subscription = Some(Subscription {
            id,
            origin,
            token: self.next_id,
            failed: false,
            awaiting_result: self.subscription.is_some_and(|s| s.awaiting_result),
        });
        self.search = None;
        self.command(
            Operation::Join,
            "game/connect",
            json!({"game_id":id,"chat":false}),
            now,
        );
    }
    fn refresh(&mut self) {
        if self.online && !self.local && self.roster.begin(self.next_id) {
            self.requests.push(Request::Overview {
                generation: self.generation,
                request_id: self.next_id,
            });
            self.next_id += 1;
        }
    }
    fn clear_account(&mut self) {
        self.lost();
        self.subscription = None;
        self.game = None;
        self.search = None;
        self.submitted = None;
        self.roster = roster::Roster::default();
        self.user = 0;
        self.name.clear();
        self.rank = PlayerRank::default();
    }
    fn route(&mut self, id: Option<u64>) {
        self.requests.push(Request::Game {
            generation: self.generation,
            id,
        });
    }

    fn disconnect_board(&mut self) -> bool {
        debug_assert!(self.submitted.is_none());
        self.game = None;
        self.pending = None;
        let Some(sub) = self.subscription.take() else {
            return false;
        };
        if self.online {
            self.send(json!(["game/disconnect",{"game_id":sub.id}]));
        }
        self.route(None);
        true
    }

    fn leave(&mut self) {
        if self.disconnect_board() {
            self.refresh();
        }
    }

    fn advance_after_play(&mut self, confirmed: Action, now: u64) -> bool {
        if !matches!(confirmed, Action::Move { point: Some(_), .. })
            || !self.preferences.get(AUTO_ADVANCE).copied().unwrap_or(false)
        {
            return false;
        }
        let Some(sub) = self.subscription else {
            return false;
        };
        if sub.origin.speed() != Speed::Correspondence {
            return false;
        }
        if let Some((id, selection)) = self.roster.next_attention(self.user, sub.id) {
            self.disconnect_board();
            self.join(id, Origin::List(selection), now);
        } else {
            self.leave();
        }
        true
    }

    // Bind every UI command to the board on which it was issued. A new join
    // or submission invalidates queued taps, even after reopening the same ID.
    pub fn input(&mut self, data: Value, now: u64) {
        if data["boardToken"].as_u64() == self.subscription.map(|s| s.token)
            && let Ok(intent) = serde_json::from_value(data)
        {
            self.intent(intent, now);
        }
    }

    pub fn intent(&mut self, intent: Intent, now: u64) {
        self.note.clear();
        if let Err(error) = self.act(intent, now) {
            self.note = error;
        }
        self.status();
    }
    pub async fn engine_reply(&mut self) {
        let Some(offline) = &mut self.offline else {
            return std::future::pending().await;
        };
        match offline.reply(&mut self.ui, &self.settings).await {
            Ok(note) => self.note = note.into(),
            Err(error) => {
                // Never continue with different positions in the engine and UI.
                self.offline = Some(Offline::new(offline.remote(), &self.settings));
                self.note = error;
            }
        }
        self.status();
    }
    fn act(&mut self, intent: Intent, now: u64) -> Result<(), String> {
        if self.show_settings {
            match intent {
                Intent::BackFromSettings => self.show_settings = false,
                Intent::SetPreference { key, enabled }
                    if self.preferences.get(&key).copied().unwrap_or(false) != enabled =>
                {
                    let mut preferences = self.preferences.clone();
                    preferences.insert(key, enabled);
                    self.settings
                        .save_preferences(&preferences)
                        .map_err(|_| "Could not save the setting. Try again.")?;
                    self.preferences = preferences;
                }
                _ => {}
            }
            return Ok(());
        }
        if let Some(offline) = &mut self.offline {
            if matches!(intent, Intent::Lobby)
                && (offline.disconnected()
                    || offline
                        .game
                        .as_ref()
                        .is_none_or(|g| g.phase == Phase::Finished))
            {
                self.offline = None;
                return Ok(());
            }
            return offline.action(intent, &mut self.ui);
        }
        if self.access != Access::Active {
            self.launch_action(&intent);
            return Ok(());
        }
        self.active_action(intent, now)
    }

    fn launch_action(&mut self, intent: &Intent) {
        match intent {
            Intent::Settings if self.access == Access::Launch => {
                self.show_settings = true;
            }
            Intent::Offline | Intent::Remote if self.access != Access::SigningIn => {
                self.offline = Some(Offline::new(
                    matches!(intent, Intent::Remote),
                    &self.settings,
                ));
            }
            Intent::Login if self.access == Access::Launch => {
                self.access = Access::SigningIn;
                self.requests.push(Request::Login);
            }
            Intent::CancelLogin if self.pairing.is_some() => {
                self.pairing = None;
                self.requests.push(Request::CancelLogin);
            }
            Intent::Forget if self.login_options.saved && self.access == Access::Launch => {
                self.access = Access::SigningIn;
                self.requests.push(Request::Forget);
            }
            _ => {}
        }
    }

    fn active_action(&mut self, intent: Intent, now: u64) -> Result<(), String> {
        if matches!(intent, Intent::BackToGames) && self.can_back()
            || matches!(intent, Intent::Lobby)
                && self.submitted.is_none()
                && self
                    .game
                    .as_ref()
                    .is_some_and(|g| g.phase == Phase::Finished)
        {
            if matches!(intent, Intent::Lobby) {
                self.roster.show_live = false;
            }
            self.leave();
            return Ok(());
        }
        if matches!(intent, Intent::Home)
            && !self.local
            && self.subscription.is_none()
            && self.search.is_none()
            && self.pending.is_none()
        {
            self.clear_account();
            self.access = Access::Leaving;
            self.requests.push(Request::Logout);
            return Ok(());
        }
        if !self.local && self.subscription.is_none() && self.search.is_none() {
            match intent {
                Intent::Refresh => self.refresh(),
                Intent::Live => self.roster.enter_live(),
                Intent::Page { page } => self.roster.set_page(page),
                Intent::Lobby => self.roster.show_live = false,
                _ => (),
            }
        }
        if !self.online {
            return Ok(());
        }
        if let Some(search) = &self.search {
            if matches!(intent, Intent::Cancel) && self.op() != Some(Operation::Cancel) {
                self.command(
                    Operation::Cancel,
                    "automatch/cancel",
                    json!({"uuid":search.uuid}),
                    now,
                );
            }
            return Ok(());
        }
        if self.pending.is_some() {
            return Ok(());
        }
        if let Some(sub) = self.subscription
            && sub.failed
            && matches!(intent, Intent::Reconnect)
        {
            self.join(sub.id, sub.origin, now);
            return Ok(());
        }
        if self.game.is_none() {
            return self.start_game(&intent, now);
        }
        if !self.can_act() {
            return Ok(());
        }
        if self
            .game
            .as_ref()
            .is_some_and(|g| g.phase == Phase::Scoring)
        {
            self.scoring_action(intent, now)
        } else {
            self.play_action(&intent, now)
        }
    }

    fn start_game(&mut self, intent: &Intent, now: u64) -> Result<(), String> {
        match *intent {
            Intent::Practice if self.local => self.practice(now),
            Intent::Open { id } if !self.local => {
                let row = self
                    .roster
                    .selection(id, self.user)
                    .ok_or("Game unavailable or unsupported. Refresh the list.")?;
                self.join(id, Origin::List(row), now);
            }
            Intent::Find { rated: true, size }
                if !self.local && self.roster.show_live && !self.roster.has_live(self.user) =>
            {
                if size != self.quick_match_size {
                    self.quick_match_size = size;
                    if self
                        .settings
                        .save_size(BoardMode::QuickMatch, size)
                        .is_err()
                    {
                        self.note = "Could not save the Quick Match size.".into();
                    }
                }
                let uuid = Uuid::new_v4().to_string();
                let wire = match_size(size);
                self.command(
                    Operation::Find,
                    "automatch/find_match",
                    json!({
                        "uuid": uuid,
                        "size_speed_options": [
                            {"size":wire,"speed":"live","system":"fischer"},
                            {"size":wire,"speed":"live","system":"byoyomi"}
                        ],
                        "lower_rank_diff": 3,
                        "upper_rank_diff": 3,
                        "rules": {"condition":"preferred","value":"aga"},
                        "handicap": {"condition":"required","value":"disabled"}
                    }),
                    now,
                );
                self.search = Some(Search {
                    uuid,
                    sizes: vec![size.side()],
                });
            }
            _ => {}
        }
        Ok(())
    }

    fn play_action(&mut self, intent: &Intent, now: u64) -> Result<(), String> {
        let game = self.game.as_mut().unwrap();
        let ply = game.board.history().len();
        match *intent {
            Intent::Play { .. } | Intent::Pass if game.my_turn() => {
                let point = if let Intent::Play { point } = *intent {
                    Some(point)
                } else {
                    None
                };
                game.board.check(point)?;
                if self.local {
                    game.practice(point, now, &mut self.ui)?;
                } else {
                    let wire = game.board.size().encode(point)?;
                    self.submit(
                        Action::Move { ply, point },
                        "game/move",
                        json!({"move":wire}),
                        now,
                    );
                }
            }
            Intent::RequestUndo { number }
                if number == ply && game.can_request_undo(self.local) =>
            {
                if self.local {
                    game.undo_practice(&mut self.ui)?;
                } else {
                    self.submit(
                        Action::RequestUndo,
                        "game/undo/request",
                        json!({"move_number":ply}),
                        now,
                    );
                }
            }
            Intent::AcceptUndo { number, count }
                if number == ply && game.undo.is_some_and(|u| !u.mine && u.count == count) =>
            {
                self.submit(
                    Action::AnswerUndo,
                    "game/undo/accept",
                    json!({"move_number":ply}),
                    now,
                );
            }
            Intent::CancelUndo { number, mine }
                if number == ply && game.undo.is_some_and(|u| u.mine == mine) =>
            {
                self.submit(
                    Action::AnswerUndo,
                    "game/undo/cancel",
                    json!({"move_number":ply}),
                    now,
                );
            }
            Intent::Resign { confirmed: true } => {
                if self.local {
                    game.finish(&json!({"winner":9,"outcome":"Resignation"}))?;
                } else {
                    self.submit(Action::Resign, "game/resign", json!({}), now);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn scoring_action(&mut self, intent: Intent, now: u64) -> Result<(), String> {
        let game = self.game.as_mut().unwrap();
        match intent {
            Intent::Mark { point }
                if point < game.board.size().area()
                    && (self.local || game.board.cells()[point] != 0) =>
            {
                let (stones, removed) = game.mark_group(point)?;
                if self.local {
                    game.local_mark(&stones, removed)?;
                } else {
                    self.submit(
                        Action::Mark { point, removed },
                        "game/removed_stones/set",
                        json!({"stones":stones,"removed":removed}),
                        now,
                    );
                }
            }
            Intent::Accept { proposal }
                if proposal == game.proposal && !game.accepted[game.mine as usize - 1] =>
            {
                if self.local {
                    game.finish_local();
                } else {
                    self.submit(
                        Action::Accept,
                        "game/removed_stones/accept",
                        json!({"stones":proposal,"strict_seki_mode":false}),
                        now,
                    );
                }
            }
            Intent::Reject => {
                if self.local {
                    game.resume();
                    if let Some(clock) = &mut game.clock {
                        clock.played(game.board.turn(), now);
                    }
                } else {
                    self.submit(Action::Reject, "game/removed_stones/reject", json!({}), now);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn load(&mut self, data: &Value, now: u64) -> Result<(), String> {
        if self.subscription.is_some_and(|s| s.awaiting_result) && data["phase"] != "finished" {
            return Ok(());
        }
        let speed = self.subscription.map_or(Speed::Live, |s| s.origin.speed());
        let mut game = Game::new(data, self.user, speed, self.server_ms(now), now)?;
        if let Some(Subscription {
            id,
            origin: Origin::List(selected),
            ..
        }) = self.subscription
            && (!selected.matches(&game, data)
                || self.game.is_none()
                    && !self
                        .roster
                        .selection(id, self.user)
                        .is_some_and(|row| row.matches(&game, data)))
        {
            return Err("The selected game has changed".into());
        }
        let resync = self.op() == Some(Operation::Join);
        if let Some(old) = &self.game {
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
        let mut confirmed_action = None;
        if let Some(action) = self.submitted {
            let confirmed = action.observed(&game);
            // Only a requested resync can establish absence. A duplicate
            // pre-submit snapshot on the same socket is not a rejection.
            if !confirmed && !resync && game.phase != Phase::Finished {
                return Ok(());
            }
            if matches!(action, Action::Move { .. }) {
                self.note = if confirmed {
                    "Last move confirmed by OGS."
                } else {
                    "Last move not confirmed. Check the board before playing."
                }
                .into();
            } else if !confirmed && game.phase != Phase::Finished {
                self.note = "Action not confirmed. Check the updated game.".into();
            }
            confirmed_action = confirmed.then_some(action);
            self.submitted = None;
        }
        for (id, rank) in game.ids.into_iter().zip(&mut game.ranks) {
            if let Some(sub) = self.subscription {
                *rank = rank.or(self.roster.rank(sub.id, id));
            }
            if id == self.user {
                *rank = rank.or(self.rank);
            }
        }
        if let Some(sub) = &mut self.subscription {
            sub.failed = false;
            let id = sub.id;
            self.roster.gamedata(id, data, self.user);
            self.roster.board(id, &game, self.server_ms(now), now, true);
        }
        if confirmed_action.is_some_and(|action| self.advance_after_play(action, now)) {
            return Ok(());
        }
        game.snapshot(&mut self.ui);
        game.sync_clocks(now, &mut self.ui);
        if let Some(sub) = self.subscription {
            self.route((game.phase != Phase::Finished).then_some(sub.id));
        }
        self.game = Some(game);
        self.pending = None;
        self.dismiss_live_notices();
        Ok(())
    }

    fn notification(&mut self, data: &Value) {
        let Some(id) = data["id"].as_str().filter(|id| !id.is_empty()) else {
            return;
        };
        match data["type"].as_str() {
            Some("delete") => {
                self.game_notices.remove(id);
            }
            Some("gameStarted" | "gameEnded") => {
                if let Some(game_id) = data["game_id"].as_u64() {
                    self.game_notices.insert(id.into(), game_id);
                    self.dismiss_live_notices();
                }
            }
            _ => (),
        }
    }

    fn dismiss_live_notices(&mut self) {
        let Some(sub) = self.subscription else {
            return;
        };
        if self.game.is_none() || sub.origin.speed() != Speed::Live {
            return;
        }
        // Fire and forget: never replace a pending game command or its deadline.
        for (id, _) in self.game_notices.extract_if(|_, game| *game == sub.id) {
            self.requests.push(Request::Send {
                generation: self.generation,
                frame: json!(["notification/delete", {"notification_id":id}]),
            });
        }
    }

    fn check_open(&mut self) {
        if self.game.is_none()
            && let Some(Subscription {
                id,
                origin: Origin::List(_),
                ..
            }) = self.subscription
            && self.roster.selection(id, self.user).is_none()
        {
            self.leave();
            self.note = "Game no longer available. Check the updated list.".into();
        }
    }
    fn lost(&mut self) {
        self.roster.disconnect();
        self.game_notices.clear();
        self.online = false;
        self.anchor = None;
        self.pending = None;
    }
    fn recover(&mut self) {
        if self.online {
            self.lost();
            self.requests.push(Request::Reconnect(self.generation));
        }
    }
    pub fn event(&mut self, event: Event, now: u64) {
        // A reconnect may already be in flight. Only the worker's return to
        // idle can enable another login; local play need not wait for it.
        if self.access == Access::Leaving {
            if matches!(event, Event::LoginRequired(_)) {
                self.access = Access::Launch;
                self.login_options = login_options();
                if self.offline.is_none() {
                    self.status();
                }
            }
            return;
        }
        if self.offline.is_some() {
            return;
        }
        match event {
            Event::Pairing { callback, modules } if self.access == Access::SigningIn => {
                self.pairing = Some(json!({"callback":callback,"modules":modules}));
            }
            Event::Authorizing => self.pairing = None,
            Event::Connected {
                generation,
                id,
                username,
                rank,
            } if generation > self.generation => {
                if self.user != 0 && self.user != id {
                    self.clear_account();
                } else if self.online {
                    self.lost();
                }
                self.generation = generation;
                self.online = true;
                self.access = Access::Active;
                self.pairing = None;
                self.user = id;
                self.name = username;
                self.rank = rank;
                self.note.clear();
                if let Some(sub) = self.subscription {
                    self.join(sub.id, sub.origin, now);
                } else {
                    // Live searches are connection-scoped. Only a returned
                    // entry restores the queue; never submit a new search.
                    self.search = None;
                    self.send(json!(["automatch/list", {}]));
                }
                self.refresh();
            }
            Event::Overview {
                generation,
                request_id,
                result,
            } if self.online && generation == self.generation => {
                if !self.roster.receive(request_id, result, self.server_ms(now)) {
                    return;
                }
                self.check_open();
            }
            Event::LoginRequired(note) => {
                self.clear_account();
                self.access = Access::Launch;
                self.pairing = None;
                self.login_options = login_options();
                self.note = note;
            }
            Event::Disconnected => self.lost(),
            Event::Time {
                generation,
                server_ms,
            } if generation == self.generation && self.online => {
                self.anchor = Some((server_ms, now));
                if let Some(g) = &mut self.game
                    && g.phase == Phase::Play
                    && self
                        .pending
                        .as_ref()
                        .is_none_or(|p| p.op != Operation::Join)
                {
                    if let Some(clock) = &mut g.clock {
                        clock.correct(server_ms, now);
                    }
                    g.tick(now, &mut self.ui);
                }
                return;
            }
            Event::Frame { generation, frame } if generation == self.generation && self.online => {
                match self.frame(&frame, now) {
                    Ok(false) => return,
                    Ok(true) => (),
                    Err(_) => self.recover(),
                }
            }
            _ => return,
        }
        self.status();
    }
    fn failed_sync(&mut self, message: String) {
        // A rejected reconnect says nothing about the preceding submission.
        // Never discard it, or abandon an already open live board.
        if self.submitted.is_some() || self.game.is_some() && !self.can_back() {
            self.subscription.as_mut().unwrap().failed = true;
            self.pending = None;
        } else {
            self.leave();
        }
        self.note = message;
    }

    fn rejected(&mut self) {
        let message = "OGS rejected the request. Check the game and try again.".into();
        match self.op() {
            Some(Operation::Find) => self.search = None,
            Some(Operation::Join) => return self.failed_sync(message),
            Some(Operation::Action) => self.submitted = None,
            _ => (),
        }
        self.pending = None;
        self.note = message;
    }
    fn frame(&mut self, frame: &Value, now: u64) -> Result<bool, String> {
        if let Some(id) = frame[0].as_u64() {
            if !frame[2].is_null() && self.pending.as_ref().is_some_and(|p| p.id == id) {
                self.rejected();
                return Ok(true);
            }
            // Success is not a move: wait for the broadcast or a new snapshot.
            return Ok(false);
        }
        let event = frame[0].as_str().unwrap_or_default();
        let data = &frame[1];
        match event {
            "notification" => {
                self.notification(data);
                return Ok(false);
            }
            "active_game" => {
                self.roster.event(data);
                self.check_open();
            }
            "automatch/entry" if self.subscription.is_none() => {
                let Some(search) = Search::from_entry(data) else {
                    return Ok(false);
                };
                if self.search.as_ref().is_some_and(|s| s.uuid != search.uuid) {
                    return Ok(false);
                }
                self.search = Some(search);
                if self.op() == Some(Operation::Find) {
                    self.pending = None;
                }
            }
            "automatch/cancel"
                if self
                    .search
                    .as_ref()
                    .is_some_and(|s| data["uuid"].is_null() || data["uuid"] == s.uuid) =>
            {
                self.search = None;
                self.pending = None;
                self.roster.show_live = false;
                self.note = "Search canceled.".into();
            }
            "automatch/start"
                if self.subscription.is_none()
                    && self.search.as_ref().is_some_and(|s| data["uuid"] == s.uuid) =>
            {
                let id = data["game_id"]
                    .as_u64()
                    .filter(|id| *id != 0)
                    .ok_or("Missing game ID")?;
                self.join(id, Origin::Automatch, now);
            }
            // Unscoped ERROR frames cannot reject the current board's action.
            _ => return self.game_frame(event, data, now),
        }
        Ok(true)
    }

    fn game_frame(&mut self, event: &str, data: &Value, now: u64) -> Result<bool, String> {
        let Some(sub) = self.subscription else {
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
                    self.roster.rejected(id, data, self.user);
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
        let confirmed_move = match self.update_game(sub, kind, data, server, now)? {
            GameUpdate::Ignored => return Ok(false),
            GameUpdate::Applied => None,
            GameUpdate::Resolved => {
                self.pending = None;
                self.submitted.take().filter(|_| kind == "move")
            }
        };
        if matches!(
            kind,
            "move" | "clock" | "phase" | "removed_stones" | "removed_stones_accepted"
        ) && let Some(game) = &self.game
        {
            self.roster.board(id, game, server, now, kind == "move");
        }
        if let Some(action) = confirmed_move {
            self.advance_after_play(action, now);
        }
        Ok(true)
    }

    fn update_game(
        &mut self,
        sub: Subscription,
        kind: &str,
        data: &Value,
        server: i64,
        now: u64,
    ) -> Result<GameUpdate, String> {
        let id = sub.id;
        let Some(g) = self.game.as_mut().filter(|g| g.phase != Phase::Finished) else {
            return Ok(GameUpdate::Ignored);
        };
        let undo_pending = matches!(
            self.submitted,
            Some(Action::RequestUndo | Action::AnswerUndo)
        );
        let mut resolved = false;
        match kind {
            "move" => {
                let submitted = match self.submitted {
                    Some(Action::Move { ply, point }) => Some((ply, point)),
                    _ => None,
                };
                if !g.broadcast(data, submitted, now, &mut self.ui)? {
                    return Ok(GameUpdate::Ignored);
                }
                self.note.clear();
                resolved = undo_pending || submitted.is_some();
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
                self.subscription.as_mut().unwrap().awaiting_result = true;
                self.join(id, sub.origin, now);
            }
            "removed_stones" if data["all_removed"].is_string() => {
                g.change_proposal(data["all_removed"].as_str().unwrap())?;
                resolved = self
                    .submitted
                    .is_some_and(|a| matches!(a, Action::Mark { .. }) && a.observed(g));
            }
            "removed_stones_accepted"
                if data["phase"] == "finished"
                    && matches!(self.submitted, Some(Action::Move { .. })) =>
            {
                self.subscription.as_mut().unwrap().awaiting_result = true;
                self.join(id, sub.origin, now);
            }
            "removed_stones_accepted" => {
                g.accept(data)?;
                if g.phase == Phase::Finished {
                    self.route(None);
                    resolved = true;
                } else if self.submitted == Some(Action::Accept) && Action::Accept.observed(g) {
                    resolved = true;
                }
            }
            "undo_requested" => {
                if !g.set_undo(
                    data.get("move_number").unwrap_or(data),
                    &data["requested_by"],
                    &data["undo_move_count"],
                ) {
                    return Ok(GameUpdate::Ignored);
                }
                resolved =
                    self.submitted == Some(Action::RequestUndo) && Action::RequestUndo.observed(g);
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
                self.join(id, sub.origin, now);
            }
            _ => return Ok(GameUpdate::Ignored),
        }
        Ok(if resolved {
            GameUpdate::Resolved
        } else {
            GameUpdate::Applied
        })
    }

    pub fn delay(&self, now: u64) -> Option<u64> {
        if !self.online {
            return None;
        }
        let timeout = self.pending.as_ref().map(|p| p.until.saturating_sub(now));
        let tick = self
            .game
            .as_ref()
            .filter(|g| g.phase == Phase::Play && self.op() != Some(Operation::Join))
            .and_then(|g| g.clock.as_ref()?.next_ms(now));
        timeout.into_iter().chain(tick).min()
    }
    pub fn wake(&mut self, now: u64) {
        if self.pending.as_ref().is_some_and(|p| now >= p.until) {
            self.recover();
            self.status();
        } else if let Some(g) = &mut self.game
            && g.phase == Phase::Play
        {
            g.tick(now, &mut self.ui);
        }
    }
}
