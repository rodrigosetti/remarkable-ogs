//! Account discovery is independent of the one subscribed board. Keep only
//! list fields and compact confirmed thumbnails, never histories or raw events.
use crate::game::{Game, Phase, Speed};
use goban_core::{BoardSize, Clock};
use goban_ogs::{ActiveGame, Overview, OverviewError, Player, PlayerRank};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const CORRESPONDENCE_PAGE_SIZE: usize = 7;
const LIVE_PAGE_SIZE: usize = 8;

#[derive(Default)]
pub(super) struct Roster {
    rows: BTreeMap<u64, Row>,
    pending: Option<Fetch>,
    stale: bool,
    failed: bool,
    correspondence_page: usize,
    live_page: usize,
    pub show_live: bool,
}

struct Fetch {
    id: u64,
    // Absence of a touched ID is a tombstone, even for a previously unseen game.
    touched: BTreeSet<u64>,
    positions: BTreeSet<u64>,
}

impl Roster {
    pub fn disconnect(&mut self) {
        self.pending = None;
        self.stale = true;
        // We can no longer know whether a move or undo happened off socket.
        for row in self.rows.values_mut() {
            row.preview = None;
        }
    }

    pub fn begin(&mut self, id: u64) -> bool {
        if self.pending.is_some() {
            return false;
        }
        self.pending = Some(Fetch {
            id,
            touched: BTreeSet::new(),
            positions: BTreeSet::new(),
        });
        self.failed = false;
        true
    }

    pub fn receive(
        &mut self,
        id: u64,
        result: Result<Overview, OverviewError>,
        server: i64,
    ) -> bool {
        let Some(fetch) = self.pending.take_if(|f| f.id == id) else {
            return false;
        };
        let Ok(overview) = result else {
            self.failed = true;
            return true;
        };
        self.stale = overview.skipped != 0;
        let mut keep = fetch.touched;
        for game in overview.games {
            let id = game.id;
            if !keep.insert(id) {
                // Socket state wins, but a sparse GameListEntry still needs the
                // snapshot's terms, player details and explicit clock speed.
                if let Some(current) = self.rows.get_mut(&id) {
                    if game.phase == "finished" {
                        current.preview = None;
                        continue;
                    }
                    let mut snapshot = Row::overview(game, server);
                    if !fetch.positions.contains(&id) {
                        // A metadata-only patch doesn't establish which position
                        // is current if the snapshot disagrees with the row.
                        current.preview = if current.position_conflicts(&snapshot)
                            || current.unverifiable_turn(&snapshot)
                        {
                            None
                        } else {
                            snapshot.preview.take()
                        };
                    }
                    current.fill(snapshot);
                }
            } else if game.phase == "finished" {
                self.rows.remove(&id);
            } else {
                self.replace(id, Row::overview(game, server));
            }
        }
        if self.stale {
            for (id, row) in &mut self.rows {
                if !keep.contains(id) {
                    row.preview = None;
                }
            }
        } else {
            self.rows.retain(|id, _| keep.contains(id));
        }
        true
    }

    fn touch(&mut self, id: u64) {
        if let Some(fetch) = &mut self.pending {
            fetch.touched.insert(id);
        }
    }

    fn touch_position(&mut self, id: u64) {
        if let Some(fetch) = &mut self.pending {
            fetch.touched.insert(id);
            fetch.positions.insert(id);
        }
    }

    pub fn invalidate_position(&mut self, id: u64) {
        self.touch_position(id);
        if let Some(row) = self.rows.get_mut(&id) {
            row.preview = None;
        }
    }

    fn replace(&mut self, id: u64, mut row: Row) {
        let old = self.rows.entry(id).or_default();
        row.fill(std::mem::take(old));
        *old = row;
    }

    pub fn finish(&mut self, id: u64) {
        self.touch(id);
        self.rows.remove(&id);
    }

    pub fn event(&mut self, data: &Value) {
        let Some(id) = data["id"].as_u64().filter(|&id| id != 0) else {
            return;
        };
        if data["phase"] == "finished" {
            self.finish(id);
        } else {
            self.touch(id);
            let mut row = Row::wire(data);
            if let Some(old) = self.rows.get_mut(&id) {
                if row.position_conflicts(old) || row.unverifiable_turn(old) {
                    self.touch_position(id);
                } else {
                    row.preview = old.preview.take();
                }
            }
            self.replace(id, row);
        }
    }

    pub fn rejected(&mut self, id: u64, data: &Value, user: u64) {
        self.gamedata(id, data, user);
        // A failed live validation is no longer a resume candidate.
        if self.rows.get(&id).is_some_and(|row| !row.correspondence()) {
            self.finish(id);
        }
    }

    pub fn gamedata(&mut self, id: u64, data: &Value, user: u64) {
        if data["phase"] == "finished" {
            self.finish(id);
            return;
        }
        let row = Row::wire(data);
        if row.players.iter().all(|p| p.id.is_some())
            && !row.players.iter().any(|p| p.id == Some(user))
        {
            self.finish(id);
        } else if self.rows.contains_key(&id) || row.players.iter().any(|p| p.id == Some(user)) {
            self.touch_position(id);
            self.replace(id, row);
        }
    }

    pub fn rank(&self, game_id: u64, player_id: u64) -> PlayerRank {
        self.rows
            .get(&game_id)
            .and_then(|row| row.players.iter().find(|p| p.id == Some(player_id)))
            .map_or_else(PlayerRank::default, |p| p.rank)
    }

    pub fn board(&mut self, id: u64, game: &Game, server: i64, now: u64, confirmed: bool) {
        if game.phase == Phase::Finished {
            self.finish(id);
            return;
        }
        let Some(row) = self.rows.get_mut(&id) else {
            return;
        };
        // Validation of the subscribed board supersedes partial discovery flags.
        row.team = Some(false);
        row.bot = Some(false);
        row.phase = Some(if game.phase == Phase::Play {
            "play"
        } else {
            "stone removal"
        });
        let correspondence = row.correspondence();
        // A clock can report the next turn before its move arrives. Back may
        // disconnect before that broadcast, so don't expose the old board.
        let clock_ahead = correspondence && game.phase == Phase::Play && game.awaiting_turn();
        if confirmed || !correspondence {
            row.moves = Some(game.board.history().len() as u64);
        }
        if clock_ahead {
            row.preview = None;
        } else if confirmed && correspondence {
            row.preview = Some(game.board.thumbnail());
        }
        for (player, accepted) in row.players.iter_mut().zip(game.accepted) {
            player.accepted = Some(accepted);
            player.bot = Some(false);
        }
        if let Some(clock) = &game.clock {
            let color = if clock.turn() == 0 {
                game.board.turn()
            } else {
                clock.turn()
            };
            row.turn = Some(game.ids[color as usize - 1]);
            row.paused = Some(!clock.pause_reasons().is_empty());
            row.deadline = if game.phase == Phase::Play {
                deadline(clock, server, now)
            } else {
                None
            };
        }
        if confirmed || clock_ahead {
            self.touch_position(id);
        } else {
            self.touch(id);
        }
    }

    pub fn enter_live(&mut self) {
        self.show_live = true;
        self.live_page = 0;
    }

    fn page(&mut self) -> &mut usize {
        if self.show_live {
            &mut self.live_page
        } else {
            &mut self.correspondence_page
        }
    }

    pub fn set_page(&mut self, page: usize) {
        *self.page() = page;
    }

    pub fn selection(&self, id: u64, user: u64) -> Option<Selection> {
        let speed = if self.show_live {
            Speed::Live
        } else {
            Speed::Correspondence
        };
        self.rows.get(&id)?.selection(user, speed)
    }

    pub(super) fn next_attention(&self, user: u64, current: u64) -> Option<(u64, Selection)> {
        self.rows
            .iter()
            .filter_map(|(&id, row)| {
                if id == current || !row.correspondence() {
                    return None;
                }
                let mine = row.players.iter().position(|p| p.id == Some(user));
                let action = row.action(user, mine)?;
                let selection = row.selection(user, Speed::Correspondence)?;
                Some((row.lobby_key(id, Some(action)), selection))
            })
            .min_by_key(|(key, _)| *key)
            .map(|((_, _, id), selection)| (id, selection))
    }

    pub fn has_live(&self, user: u64) -> bool {
        self.rows
            .values()
            .any(|row| row.selection(user, Speed::Live).is_some())
    }

    // Only lobby status carries rows. Bound even worst-case escaped names well
    // below a Linux SEQPACKET record; paging never starts another HTTP request.
    pub fn lobby(&mut self, user: u64, status: &mut Value) {
        let show_live = self.show_live;
        let page_size = if show_live {
            LIVE_PAGE_SIZE
        } else {
            CORRESPONDENCE_PAGE_SIZE
        };
        let remembered_page = if show_live {
            &mut self.live_page
        } else {
            &mut self.correspondence_page
        };
        let mut visible = Vec::new();
        let mut attention = 0;
        let mut live_count = 0;
        for (&id, row) in &self.rows {
            let mine = row.players.iter().position(|p| p.id == Some(user));
            if mine.is_none() && row.players.iter().all(|p| p.id.is_some()) {
                continue;
            }
            let live = !row.correspondence();
            if live {
                if row.selection(user, Speed::Live).is_none() {
                    continue;
                }
                live_count += 1;
            }
            if live == show_live {
                let action = row.action(user, mine);
                attention += usize::from(action.is_some());
                visible.push((row.lobby_key(id, action), row, mine, action));
            }
        }
        visible.sort_unstable_by_key(|e| e.0);
        let count = visible.len();
        let pages = count.div_ceil(page_size);
        *remembered_page = (*remembered_page).min(pages.saturating_sub(1));
        let page = *remembered_page;
        let rows = visible.into_iter().skip(page * page_size).take(page_size)
            .map(|((_, _, id), row, mine, action)| json!({
                "id":id, "canOpen":show_live || row.selection(user, Speed::Correspondence).is_some(),
                "mine":mine.map(|i| i+1), "opponent":mine.and_then(|i| row.players[1-i].name.as_deref()),
                "opponentRank":mine.and_then(|i| row.players[1-i].rank.label()),
                "width":row.width, "height":row.height, "ranked":row.ranked, "private":row.private,
                "moveNo":row.moves, "phase":row.phase, "action":action, "needsOgs":row.unsupported(),
                "paused":row.paused, "untimed":row.untimed(), "deadlineMs":row.expiration(),
                "preview":if show_live { None } else { row.preview.as_deref() },
            })).collect::<Vec<_>>();
        let state = if self.failed && count == 0 {
            "error"
        } else if self.failed || self.stale {
            "stale"
        } else if self.pending.is_some() {
            "loading"
        } else if count == 0 {
            "empty"
        } else {
            "ready"
        };
        status["roster"] = json!({"state":state, "refreshing":self.pending.is_some(),
            "count":count, "attention":attention, "liveCount":live_count, "page":page, "pages":pages});
        status["roster"]["rows"] = Value::Array(rows);
    }
}

// Freeze known terms at selection. Sparse account events can omit terms,
// but a connect reply may not silently substitute a different game.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Selection {
    pub speed: Speed,
    players: [u64; 2],
    size: BoardSize,
    ranked: Option<bool>,
    rules: Option<&'static str>,
    system: Option<&'static str>,
}

impl Selection {
    pub fn matches(self, game: &Game, data: &Value) -> bool {
        self.players == game.ids
            && self.size == game.board.size()
            && self.ranked.is_none_or(|rated| data["ranked"] == rated)
            && self.rules.is_none_or(|rules| data["rules"] == rules)
            && self
                .system
                .is_none_or(|system| game.system() == Some(system))
    }
}

#[derive(Default)]
struct Side {
    id: Option<u64>,
    name: Option<String>,
    rank: PlayerRank,
    bot: Option<bool>,
    accepted: Option<bool>,
}

impl From<Player> for Side {
    fn from(p: Player) -> Self {
        Self {
            id: Some(p.id),
            name: Some(p.username),
            rank: p.rank,
            bot: p.bot,
            accepted: p.accepted,
        }
    }
}

#[derive(Default)]
struct Row {
    players: [Side; 2],
    width: Option<u64>,
    height: Option<u64>,
    ranked: Option<bool>,
    private: Option<bool>,
    team: Option<bool>,
    bot: Option<bool>,
    rules: Option<&'static str>,
    speed: Option<&'static str>,
    system: Option<&'static str>,
    per_move: Option<f64>,
    phase: Option<&'static str>,
    moves: Option<u64>,
    preview: Option<String>,
    turn: Option<u64>,
    paused: Option<bool>,
    deadline: Option<i64>,
}

fn phase(value: &str) -> &'static str {
    match value {
        "play" => "play",
        "stone removal" => "stone removal",
        _ => "unsupported",
    }
}

fn rules(name: &str) -> &'static str {
    match name {
        "japanese" => "japanese",
        "chinese" => "chinese",
        "aga" => "aga",
        _ => "unsupported",
    }
}

fn deadline(clock: &Clock, server: i64, now: u64) -> Option<i64> {
    if clock.turn() == 0 || !clock.pause_reasons().is_empty() {
        return None;
    }
    let total = clock.project(clock.turn(), now).total_ms?;
    Some(server.saturating_add_unsigned(total))
}

fn expiration(value: &Value) -> Option<i64> {
    let t = value.as_f64().filter(|&v| v > 0.)?;
    // GameListEntry can use Unix seconds, whereas goban clocks use ms.
    Some(if (1e9..1e10).contains(&t) {
        (t * 1000.).round()
    } else {
        t
    } as i64)
}

impl Row {
    fn overview(game: ActiveGame, server: i64) -> Self {
        let mut data = json!({"paused_since":game.paused_since.map(|t| t as i64)});
        data["clock"] = game.clock;
        data["time_control"] = game.time_control;
        data["pause_control"] = game.pause_control;
        let mut row = Self::wire(&data);
        row.players = [game.black.into(), game.white.into()];
        row.width = Some(game.width.into());
        row.height = Some(game.height.into());
        row.phase = Some(phase(&game.phase));
        row.rules = game.rules.as_deref().map(rules);
        row.ranked = game.ranked;
        row.private = game.private;
        row.team = game.rengo;
        row.bot = game.bot_game;
        row.moves = game.move_number.map(u64::from);
        row.preview = game.preview;
        row.per_move = game.time_per_move;
        // Banks are anchored at last_move. Project there to keep the absolute
        // deadline stable even before the first pong corrects device time.
        let anchor = data["clock"]["last_move"].as_i64().unwrap_or(server);
        if let Ok(clock) = Clock::from_game(&data, anchor, 0) {
            row.paused = Some(!clock.pause_reasons().is_empty());
            if !clock.starting() {
                row.deadline = deadline(&clock, anchor, 0).or(row.deadline);
            }
        }
        if game.phase == "stone removal" {
            row.deadline = expiration(&data["clock"]["stone_removal_expiration"]);
        }
        row
    }

    fn wire(data: &Value) -> Self {
        let tc = data["json"]
            .get("time_control")
            .unwrap_or(&data["time_control"]);
        let clock = &data["clock"];
        let players = ["black", "white"].map(|color| {
            let p = data.get(color).unwrap_or(&data["players"][color]);
            Side {
                id: p["id"].as_u64(),
                name: p["username"]
                    .as_str()
                    .filter(|s| s.len() <= 256)
                    .map(str::to_owned),
                rank: PlayerRank::from_player(p),
                bot: p["bot"].as_bool(),
                accepted: p["accepted_stones"]
                    .as_str()
                    .map(|s| s == data["removed"].as_str().unwrap_or_default())
                    .or_else(|| p["accepted"].as_bool()),
            }
        });
        Self {
            players,
            width: data["width"].as_u64(),
            height: data["height"].as_u64(),
            ranked: data["ranked"].as_bool(),
            private: data["private"].as_bool(),
            team: data["rengo"].as_bool(),
            bot: data["bot_game"].as_bool(),
            rules: data["rules"].as_str().map(rules),
            speed: tc["speed"]
                .as_str()
                .or_else(|| data["speed"].as_str())
                .map(|s| match s {
                    "live" => "live",
                    "correspondence" => "correspondence",
                    _ => "unsupported",
                }),
            system: tc["system"].as_str().map(|s| match s {
                "none" => "none",
                "byoyomi" => "byoyomi",
                "fischer" => "fischer",
                "simple" => "simple",
                "absolute" => "absolute",
                "canadian" => "canadian",
                _ => "unsupported",
            }),
            per_move: data["time_per_move"].as_f64(),
            phase: data["phase"].as_str().map(phase),
            moves: data["move_number"]
                .as_u64()
                .or_else(|| data["moves"].as_array().map(|m| m.len() as u64)),
            preview: None,
            turn: data["player_to_move"]
                .as_u64()
                .or_else(|| clock["current_player"].as_u64())
                .or_else(|| data["current_player"].as_u64()),
            paused: data["paused"]
                .as_bool()
                .or_else(|| clock["pause"]["paused"].as_bool())
                .or_else(|| clock["paused"].as_bool())
                .or_else(|| {
                    data["pause_control"]
                        .as_object()
                        .map(|p| p.values().any(|v| v != false && !v.is_null()))
                }),
            deadline: expiration(&data["clock_expiration"])
                .or_else(|| expiration(&clock["expiration"])),
        }
    }

    // Missing fields in a socket patch don't imply a new position. Conflicting
    // evidence invalidates even when a sequence of patches returns to the
    // same move count (undo followed by a different move).
    fn position_conflicts(&self, other: &Self) -> bool {
        fn differs<T: PartialEq>(a: Option<T>, b: Option<T>) -> bool {
            a.zip(b).is_some_and(|(a, b)| a != b)
        }
        differs(self.phase, other.phase)
            || differs(self.moves, other.moves)
            || differs(self.turn, other.turn)
            || differs(self.width, other.width)
            || differs(self.height, other.height)
            || differs(self.rules, other.rules)
            || differs(self.players[0].id, other.players[0].id)
            || differs(self.players[1].id, other.players[1].id)
    }

    // A sparse turn with no ply cannot be compared to a clockless snapshot.
    fn unverifiable_turn(&self, other: &Self) -> bool {
        self.turn.is_some() && self.moves.is_none() && other.turn.is_none()
    }

    // Fill missing fields only. A new move/phase must never inherit the old
    // turn's deadline or an agreement from a previous scoring round.
    fn fill(&mut self, old: Self) {
        let phase_changed = self.phase.zip(old.phase).is_some_and(|(a, b)| a != b);
        let moved = self.moves.zip(old.moves).is_some_and(|(a, b)| a != b);
        let switched = self.turn.zip(old.turn).is_some_and(|(a, b)| a != b);
        if !phase_changed && !moved {
            self.turn = self.turn.or(old.turn);
            if !switched && self.paused != Some(true) && old.paused != Some(true) {
                self.deadline = self.deadline.or(old.deadline);
            }
        }
        for (side, prev) in self.players.iter_mut().zip(old.players) {
            if side.id.zip(prev.id).is_some_and(|(a, b)| a != b) {
                continue;
            }
            side.id = side.id.or(prev.id);
            side.name = side.name.take().or(prev.name);
            side.rank = side.rank.or(prev.rank);
            side.bot = side.bot.or(prev.bot);
            if !phase_changed && !moved {
                side.accepted = side.accepted.or(prev.accepted);
            }
        }
        self.width = self.width.or(old.width);
        self.height = self.height.or(old.height);
        self.ranked = self.ranked.or(old.ranked);
        self.private = self.private.or(old.private);
        self.team = self.team.or(old.team);
        self.bot = self.bot.or(old.bot);
        self.rules = self.rules.or(old.rules);
        self.speed = self.speed.or(old.speed);
        self.system = self.system.or(old.system);
        self.per_move = self.per_move.or(old.per_move);
        self.phase = self.phase.or(old.phase);
        self.moves = self.moves.or(old.moves);
        self.paused = self.paused.or(old.paused);
    }

    fn selection(&self, user: u64, speed: Speed) -> Option<Selection> {
        let players = [self.players[0].id?, self.players[1].id?];
        if players.contains(&0)
            || !players.contains(&user)
            || self.unsupported().is_some()
            || (self.speed.is_none() && self.per_move.is_none())
            || self.correspondence() != (speed == Speed::Correspondence)
        {
            return None;
        }
        Some(Selection {
            speed,
            players,
            size: self.size()?,
            ranked: self.ranked,
            rules: self.rules,
            system: self.system,
        })
    }

    fn correspondence(&self) -> bool {
        match self.speed {
            Some(speed) => speed == "correspondence",
            None => self.per_move.is_some_and(|t| t == 0. || t > 3600.),
        }
    }

    fn untimed(&self) -> bool {
        self.system == Some("none") || (self.system.is_none() && self.per_move == Some(0.))
    }

    fn expiration(&self) -> Option<i64> {
        self.deadline
            .filter(|_| !self.untimed() && self.paused != Some(true))
    }

    fn size(&self) -> Option<BoardSize> {
        BoardSize::from_dimensions(self.width?.try_into().ok()?, self.height?.try_into().ok()?).ok()
    }

    fn unsupported(&self) -> Option<&'static str> {
        if self.team == Some(true) {
            return Some("Team game");
        }
        if self.players[0].id.is_some() && self.players[0].id == self.players[1].id {
            return Some("Expected two players");
        }
        if self.bot == Some(true) || self.players.iter().any(|p| p.bot == Some(true)) {
            return Some("Bot game");
        }
        if self.size().is_none() {
            return Some("Unsupported board size");
        }
        if self.rules == Some("unsupported") {
            return Some("Unsupported rules");
        }
        if !matches!(self.phase, None | Some("play" | "stone removal")) {
            return Some("Unsupported phase");
        }
        if self.correspondence() {
            if self.system == Some("unsupported") {
                return Some("Unsupported clock");
            }
        } else if !matches!(self.speed, None | Some("live"))
            || (self.speed.is_none() && self.per_move.is_some_and(|t| t < 10.))
            || !matches!(self.system, None | Some("byoyomi" | "fischer"))
        {
            return Some("Unsupported live clock");
        }
        None
    }

    fn lobby_key(&self, id: u64, action: Option<&str>) -> (bool, i64, u64) {
        (action.is_none(), self.expiration().unwrap_or(i64::MAX), id)
    }

    fn action(&self, user: u64, mine: Option<usize>) -> Option<&'static str> {
        match self.phase? {
            "play" if self.turn == Some(user) => Some("move"),
            "stone removal" if self.players[mine?].accepted != Some(true) => Some("score"),
            _ => None,
        }
    }
}
