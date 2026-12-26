mod account;
mod board;
mod library;
mod matchmaking;
mod presentation;
#[cfg(test)]
mod records;
mod roster;

use crate::game::{FIXTURE, Game, Phase};
use crate::offline::Offline;
use crate::settings::{BoardMode, Settings};
use account::{Access, Account};
use board::{Action, Origin, Subscription};
use goban_core::BoardSize;
use goban_ogs::{Event, Request};
use matchmaking::Search;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn board_size<'de, D: serde::Deserializer<'de>>(input: D) -> Result<BoardSize, D::Error> {
    BoardSize::new(usize::deserialize(input)?).map_err(serde::de::Error::custom)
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
    Library,
    SelectGames,
    CancelSelection,
    ToggleSelection {
        id: String,
    },
    RequestDelete,
    CancelDelete,
    ConfirmDelete,
    SaveGame,
    ReviewSavedGame,
    Review {
        id: String,
    },
    Navigate {
        step: library::Step,
    },
    JumpToStone {
        point: usize,
    },
    MainLine,
    Annotate,
    AnnotationMark {
        point: usize,
        tool: library::MarkTool,
    },
    SaveAnnotation {
        comment: String,
    },
    CancelAnnotation,
    TrialStone {
        point: usize,
    },
    TrialPass,
    TrialBack,
    SaveVariation,
    DiscardTrial,
    KeepTrying,
    DiscardAndExit,
    BackToLibrary,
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

struct Pending {
    id: u64,
    op: Operation,
    until: u64,
}

#[derive(Default)]
enum Activity {
    #[default]
    Lobby,
    Advancing(u64),
    Search(Search),
    Board(Subscription),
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
    library: Option<library::Browser>,
    review: Option<Box<library::Review>>,
    quick_match_size: BoardSize,
    account: Account,
    roster: roster::Roster,
    activity: Activity,
    next_id: u64,
    // The request and deadline expire with the socket, not the subscription.
    pending: Option<Pending>,
    note: String,
}

impl Session {
    pub fn new(local: bool) -> Self {
        Self::with_settings(local, Settings::new())
    }

    pub fn with_settings(local: bool, settings: Settings) -> Self {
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
            library: None,
            review: None,
            account: Account::new(local),
            roster: roster::Roster::default(),
            activity: Activity::Lobby,
            next_id: 2,
            pending: None,
            note: String::new(),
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
                self.online()
                    && self.pending.is_none()
                    && self.submitted().is_none()
                    && !self.subscription().is_some_and(|s| s.failed)
            }
        };
        ready
            && self
                .current_game()
                .is_some_and(|g| g.phase != Phase::Finished)
    }

    fn send(&mut self, frame: Value) {
        self.requests.push(Request::Send {
            generation: self.account.generation,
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

    fn refresh(&mut self) {
        if self.online() && !self.local && self.roster.begin(self.next_id) {
            self.requests.push(Request::Overview {
                generation: self.account.generation,
                request_id: self.next_id,
            });
            self.next_id += 1;
        }
    }

    // Bind every UI command to the board on which it was issued. A new join
    // or submission invalidates queued taps, even after reopening the same ID.
    pub fn input(&mut self, data: Value, now: u64) {
        if data["boardToken"].as_u64() == self.subscription().map(|s| s.token)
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
        if let Some(library) = &mut self.library {
            if let Some(review) = &mut self.review {
                if review.handle(&intent, library)? {
                    self.review = None;
                }
                return Ok(());
            }
            if library.confirming() {
                match intent {
                    Intent::CancelDelete => library.cancel_delete(),
                    Intent::ConfirmDelete => self.note = library.confirm_delete(),
                    _ => {}
                }
                return Ok(());
            }
            match intent {
                Intent::Page { page } => library.set_page(page),
                Intent::SelectGames => library.select(),
                Intent::CancelSelection => library.cancel_selection(),
                Intent::ToggleSelection { id } => library.toggle(&id),
                Intent::RequestDelete => library.request_delete(),
                Intent::Review { id } if !library.selecting() => {
                    self.review = Some(Box::new(library.open(&id)?));
                }
                Intent::Home if !library.selecting() => {
                    self.library = None;
                    if self.account.active() {
                        self.logout();
                    }
                }
                _ => {}
            }
            return Ok(());
        }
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
        match intent {
            Intent::SaveGame => return self.save_game(),
            Intent::ReviewSavedGame => return self.review_saved_game(),
            _ => {}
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
        if !self.account.active() {
            return self.launch_action(&intent);
        }
        self.active_action(intent, now)
    }

    fn launch_action(&mut self, intent: &Intent) -> Result<(), String> {
        match intent {
            Intent::Library if self.account.access == Access::Launch => {
                self.library = Some(library::Browser::new(&self.settings)?);
            }
            Intent::Settings if self.account.access == Access::Launch => {
                self.show_settings = true;
            }
            Intent::Offline | Intent::Remote if self.account.access != Access::SigningIn => {
                self.offline = Some(Offline::new(
                    matches!(intent, Intent::Remote),
                    &self.settings,
                ));
            }
            _ => {
                if let Some(request) = self.account.login_request(intent) {
                    self.requests.push(request);
                }
            }
        }
        Ok(())
    }

    fn active_action(&mut self, intent: Intent, now: u64) -> Result<(), String> {
        // Manual lobby navigation takes precedence over a delayed auto-advance.
        if matches!(self.activity, Activity::Advancing(_)) {
            self.activity = Activity::Lobby;
        }
        if matches!(intent, Intent::BackToGames) && self.can_back()
            || matches!(intent, Intent::Lobby)
                && self.submitted().is_none()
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
        if !self.local && matches!(self.activity, Activity::Lobby) {
            if matches!(intent, Intent::Home) && self.pending.is_none() {
                self.logout();
                return Ok(());
            }
            match intent {
                Intent::Refresh => self.refresh(),
                Intent::Live => self.roster.enter_live(),
                Intent::Page { page } => self.roster.set_page(page),
                Intent::Lobby => self.roster.show_live = false,
                _ => (),
            }
        }
        if !self.online() {
            return Ok(());
        }
        if self.search().is_some() {
            if matches!(intent, Intent::Cancel) {
                self.cancel_search(now);
            }
            return Ok(());
        }
        if self.pending.is_some() {
            return Ok(());
        }
        if let Some(sub) = self.subscription()
            && sub.failed
            && matches!(intent, Intent::Reconnect)
        {
            self.rejoin(now);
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
                    .selection(id, self.account.user)
                    .ok_or("Game unavailable or unsupported. Refresh the list.")?;
                self.join(id, Origin::List(row), now);
            }
            Intent::Find { rated: true, size } => self.find_match(size, now),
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

    pub fn event(&mut self, event: Event, now: u64) {
        // A reconnect may already be in flight. Only the worker's return to
        // idle can enable another login; local play need not wait for it.
        if self.account.access == Access::Leaving {
            if matches!(event, Event::LoginRequired(_)) {
                self.account.idle();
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
            Event::Pairing { callback, modules } if self.account.access == Access::SigningIn => {
                self.account.pairing = Some(json!({"callback":callback,"modules":modules}));
            }
            Event::Authorizing => self.account.pairing = None,
            Event::Connected {
                generation,
                id,
                username,
                rank,
            } if generation > self.account.generation => {
                self.connected(generation, id, username, rank, now);
            }
            Event::Overview {
                generation,
                request_id,
                result,
            } if self.account.current(generation) => {
                if !self.roster.receive(request_id, result, self.server_ms(now)) {
                    return;
                }
                if let Activity::Advancing(previous) = self.activity {
                    self.activity = Activity::Lobby;
                    self.open_next(previous, now);
                } else {
                    self.check_open();
                }
            }
            Event::LoginRequired(note) => self.login_required(note),
            Event::Disconnected => self.lost(),
            Event::Time {
                generation,
                server_ms,
            } if self.account.current(generation) => {
                self.account.anchor = Some((server_ms, now));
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
            Event::Frame { generation, frame } if self.account.current(generation) => {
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

    fn rejected(&mut self) {
        let message = "OGS rejected the request. Check the game and try again.".into();
        match self.op() {
            Some(Operation::Find) => self.activity = Activity::Lobby,
            Some(Operation::Join) => return self.failed_sync(message),
            Some(Operation::Action) => self.reject_action(),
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
            "automatch/entry" | "automatch/cancel" | "automatch/start" => {
                // The library also backs review; neither screen can control a live search.
                return if self.library.is_some() {
                    Ok(false)
                } else {
                    self.automatch(event, data, now)
                };
            }
            // Unscoped ERROR frames cannot reject the current board's action.
            _ => return self.game_frame(event, data, now),
        }
        Ok(true)
    }

    pub fn delay(&self, now: u64) -> Option<u64> {
        if !self.online() {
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
