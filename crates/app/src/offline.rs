#[cfg(test)]
mod tests;

use crate::{
    game::{Game, Phase},
    gtp::{BoardSizeRefused, EngineMove, Gtp, Remote},
    session::Intent,
};
use goban_core::{Board, BoardSize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    future::{Future, pending},
    io,
    net::SocketAddrV4,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    pin::Pin,
    time::Duration,
};

pub(super) fn pending_pass(history: &[Option<usize>]) -> bool {
    // Every pair has already triggered scoring, even if play has since resumed.
    let trailing_passes = history.iter().rev().take_while(|point| point.is_none());
    trailing_passes.count() % 2 == 1
}

fn settings_dir() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("GOBAN_OFFLINE_DIR") {
        return Some(dir.into());
    }
    let home = if cfg!(all(target_arch = "arm", target_os = "linux")) {
        PathBuf::from("/home/root")
    } else {
        env::var_os("HOME")?.into()
    };
    Some(home.join(".goban"))
}

#[derive(Default)]
pub struct Settings(Option<PathBuf>);

impl Settings {
    pub fn new() -> Self {
        Self(settings_dir())
    }

    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.0.as_ref()?.join(file)).ok()
    }

    fn directory(&self) -> io::Result<&Path> {
        let dir = self.0.as_deref().ok_or(io::ErrorKind::NotFound)?;
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir)?;
        Ok(dir)
    }

    fn save(&self, file: &str, value: impl AsRef<[u8]>) -> io::Result<()> {
        fs::write(self.directory()?.join(file), value)
    }

    pub fn preferences(&self) -> BTreeMap<String, bool> {
        self.read("preferences.json")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_preferences(&self, preferences: &BTreeMap<String, bool>) -> io::Result<()> {
        let contents = serde_json::to_vec(preferences)?;
        let dir = self.directory()?;
        let temporary = dir.join(format!(".preferences-{}.tmp", uuid::Uuid::new_v4()));
        let result = fs::write(&temporary, contents)
            .and_then(|()| fs::rename(&temporary, dir.join("preferences.json")));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    pub fn size(&self, file: &str) -> BoardSize {
        self.read(file)
            .and_then(|s| s.trim().parse().ok())
            .and_then(|n| BoardSize::new(n).ok())
            .unwrap_or_default()
    }

    pub fn save_size(&self, file: &str, size: BoardSize) -> io::Result<()> {
        self.save(file, size.side().to_string())
    }

    fn save_opponent(&self, opponent: Opponent) -> io::Result<()> {
        match opponent {
            Opponent::GnuGo(level) => self.save("gnugo-level", level.to_string()),
            Opponent::Remote(remote) => self.save("remote.json", serde_json::to_vec(&remote)?),
        }
    }
}

fn size_file(remote: bool) -> &'static str {
    if remote { "remote-size" } else { "gnugo-size" }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Opponent {
    GnuGo(u8),
    Remote(Option<Remote>),
}

#[derive(Clone, Copy)]
enum Operation {
    Generate(u8),
    Undo,
    Score,
}

impl Operation {
    async fn run(self, mut engine: Gtp) -> io::Result<(Gtp, Reply)> {
        let reply = match self {
            Self::Generate(color) => Reply::Move(engine.generate(color).await?),
            Self::Undo => {
                engine.undo_turn().await?;
                Reply::Undone
            }
            Self::Score => Reply::Dead(engine.dead_stones().await?),
        };
        Ok((engine, reply))
    }
}

enum Reply {
    Started {
        color: u8,
        name: String,
        opponent: Opponent,
    },
    Move(EngineMove),
    Undone,
    Dead(Vec<usize>),
}

type Search = Pin<Box<dyn Future<Output = io::Result<(Gtp, Reply)>>>>;

/// Both engine modes are isolated from OGS. One outstanding operation owns
/// the engine; the board is authoritative even if its reply is lost.
pub struct Offline {
    pub opponent: Opponent,
    pub size: BoardSize,
    pub recovering: bool,
    operation: Option<Operation>,
    pub game: Option<Game>,
    engine: Option<Gtp>,
    search: Option<Search>,
}

impl Offline {
    pub fn new(remote: bool, settings: &Settings) -> Self {
        let opponent = if remote {
            Opponent::Remote(
                settings
                    .read("remote.json")
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .filter(Remote::valid),
            )
        } else {
            Opponent::GnuGo(
                settings
                    .read("gnugo-level")
                    .and_then(|s| s.trim().parse().ok())
                    .filter(|&n| n <= 10)
                    .unwrap_or(3),
            )
        };
        Self {
            opponent,
            size: settings.size(size_file(remote)),
            recovering: false,
            operation: None,
            game: None,
            engine: None,
            search: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.search.is_some()
    }

    pub fn remote(&self) -> bool {
        matches!(self.opponent, Opponent::Remote(_))
    }

    pub fn disconnected(&self) -> bool {
        self.recovering && !self.busy()
    }

    pub fn action(&mut self, intent: Intent, ui: &mut Vec<Value>) -> Result<(), String> {
        use Intent::*;
        if self.busy() {
            return Ok(());
        }
        if self.disconnected() {
            if matches!(intent, Reconnect) {
                self.reconnect();
            }
            return Ok(());
        }
        let Some(game) = self.game.as_mut() else {
            match (self.opponent, intent) {
                (Opponent::GnuGo(_), StartOffline { level, color, size }) => {
                    if level > 10 || !matches!(color, 1 | 2) {
                        return Err("Choose a level from 0 to 10 and a stone color.".into());
                    }
                    self.search = Some(search(120, async move {
                        let name = format!("GNU Go · Level {level}");
                        let opponent = Opponent::GnuGo(level);
                        Ok((
                            Gtp::start(level, size).await?,
                            Reply::Started {
                                color,
                                name,
                                opponent,
                            },
                        ))
                    }));
                }
                (
                    Opponent::Remote(_),
                    StartRemote {
                        host,
                        port,
                        options,
                        size,
                    },
                ) => {
                    let ip = host
                        .parse()
                        .map_err(|_| "Enter the server’s private IPv4 address.")?;
                    let port = port
                        .try_into()
                        .map_err(|_| "Enter a port from 1 to 65535.")?;
                    let remote = crate::gtp::Remote {
                        address: SocketAddrV4::new(ip, port),
                        options,
                    };
                    if !remote.valid() {
                        return Err(
                            "Check the private IPv4 address, port and game settings.".into()
                        );
                    }
                    let color = match options.color {
                        0 => 1 + (uuid::Uuid::new_v4().as_bytes()[0] & 1),
                        side => side,
                    };
                    self.search = Some(search(10, async move {
                        let (engine, name) = Gtp::connect(remote, size).await?;
                        let opponent = Opponent::Remote(Some(remote));
                        Ok((
                            engine,
                            Reply::Started {
                                color,
                                name,
                                opponent,
                            },
                        ))
                    }));
                }
                _ => (),
            }
            return Ok(());
        };
        match intent {
            Play { .. } | Pass if game.my_turn() => {
                let point = if let Play { point } = intent {
                    Some(point)
                } else {
                    None
                };
                let score = point.is_none() && pending_pass(game.board.history());
                game.place(point, ui)?;
                let mine = game.mine;
                let op = if score {
                    Operation::Score
                } else {
                    Operation::Generate(3 - mine)
                };
                self.run(op, Some((mine, point)));
            }
            RequestUndo { number }
                if game.my_turn()
                    && game.can_request_undo(true)
                    && number == game.board.history().len() =>
            {
                self.run(Operation::Undo, None);
            }
            Resign { confirmed: true } if game.phase == Phase::Play => {
                let winner = 3 - game.mine;
                self.resignation(winner);
            }
            Mark { point } if game.phase == Phase::Scoring && point < game.board.size().area() => {
                let (stones, remove) = game.mark_group(point)?;
                game.local_mark(&stones, remove)?;
            }
            Accept { proposal } if game.phase == Phase::Scoring && proposal == game.proposal => {
                game.finish_local();
                self.engine = None;
            }
            Reject if game.phase == Phase::Scoring => {
                game.resume();
                if !game.my_turn() {
                    let color = game.board.turn();
                    self.run(Operation::Generate(color), None);
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn resignation(&mut self, winner: u8) {
        let game = self.game.as_mut().unwrap();
        let side = if winner == 1 { "Black" } else { "White" };
        game.result = format!("{side} wins · Resignation");
        game.phase = Phase::Finished;
        self.engine = None;
    }

    fn run(&mut self, op: Operation, played: Option<(u8, Option<usize>)>) {
        self.operation = Some(op);
        let mut engine = self.engine.take().unwrap();
        let limit = if self.remote() { 20 } else { 120 };
        self.search = Some(search(limit, async move {
            if let Some((color, point)) = played {
                engine.play(color, point).await?;
            }
            op.run(engine).await
        }));
    }

    fn reconnect(&mut self) {
        let Opponent::Remote(Some(remote)) = self.opponent else {
            unreachable!()
        };
        let board = &self.game.as_ref().unwrap().board;
        let size = board.size();
        let moves = board.history().to_vec();
        let op = self.operation.unwrap();
        self.recovering = true;
        self.search = Some(search(60, async move {
            let (mut engine, _) = Gtp::connect(remote, size).await?;
            // A human move is already in history; a lost genmove is not.
            // Rebuild even after a partially acknowledged two-command undo.
            for (index, point) in moves.into_iter().enumerate() {
                engine.play(1 + (index % 2) as u8, point).await?;
            }
            op.run(engine).await
        }));
    }

    // Keep the future (including partially read GTP lines and its deadline)
    // across select! iterations when UI input arrives during a search.
    pub async fn reply(
        &mut self,
        ui: &mut Vec<Value>,
        settings: &Settings,
    ) -> Result<&'static str, String> {
        let Some(job) = &mut self.search else {
            return pending().await;
        };
        let result = job.await;
        self.search = None;
        let (engine, reply) = match result {
            Ok(response) => response,
            Err(_) if !self.remote() => {
                return Err(if self.game.is_none() {
                    "Could not start GNU Go. Check the engine installation."
                } else {
                    "GNU Go stopped responding. Start a new offline game."
                }
                .into());
            }
            Err(error) if self.game.is_none() => {
                if let Some(refusal) = error
                    .get_ref()
                    .and_then(|cause| cause.downcast_ref::<BoardSizeRefused>())
                {
                    return Err(refusal.to_string());
                }
                return Ok(match error.kind() {
                    io::ErrorKind::InvalidInput => {
                        "These settings need KataGo with HumanSL. Start the server with make katago."
                    }
                    io::ErrorKind::Unsupported => {
                        "This GTP engine needs play, genmove, undo and final_status_list."
                    }
                    io::ErrorKind::InvalidData => {
                        "The server did not accept the GTP game settings."
                    }
                    _ => "Could not connect. Check the GTP server, address and port.",
                });
            }
            Err(_) if !self.recovering => {
                self.reconnect();
                return Ok("");
            }
            Err(_) => {
                return Ok("Game kept. Check the server and your connection, then reconnect.");
            }
        };
        self.recovering = false;
        let size = engine.size;
        self.engine = Some(engine);
        match reply {
            Reply::Started {
                color,
                name,
                opponent,
            } => {
                let changed = self.opponent != opponent;
                self.opponent = opponent;
                let game = Game::offline(color, name, self.remote(), size);
                game.snapshot(ui);
                self.game = Some(game);
                if color == 2 {
                    self.run(Operation::Generate(1), None);
                }
                let save_failed = changed && settings.save_opponent(opponent).is_err();
                let size_failed = self.size != size
                    && settings.save_size(size_file(self.remote()), size).is_err();
                self.size = size;
                if save_failed || size_failed {
                    return Ok("Could not save the engine settings.");
                }
            }
            Reply::Move(EngineMove::Resign) => {
                self.resignation(self.game.as_ref().unwrap().mine);
            }
            Reply::Move(EngineMove::Play(point)) => {
                let game = self.game.as_mut().unwrap();
                let score = point.is_none() && pending_pass(game.board.history());
                if let Err(error) = game.place(point, ui) {
                    if !self.remote() {
                        return Err(error);
                    }
                    self.engine = None;
                    self.recovering = true;
                    return Ok("Illegal engine move. Reconnect to restore the game.");
                }
                if score {
                    self.run(Operation::Score, None);
                }
            }
            Reply::Undone => {
                let remote = self.remote();
                let game = self.game.as_mut().unwrap();
                let mut board = if remote {
                    Board::aga(game.board.size())
                } else {
                    Board::chinese(game.board.size())
                };
                let moves = game.board.history();
                board.replay(&moves[..moves.len() - 2])?;
                game.board = board;
                game.snapshot(ui);
            }
            Reply::Dead(dead) => {
                let game = self.game.as_mut().unwrap();
                let proposal = game.board.size().encode_points(dead)?;
                game.change_proposal(&proposal)?;
                game.begin_scoring()?;
            }
        }
        Ok("")
    }
}

fn search(seconds: u64, job: impl Future<Output = io::Result<(Gtp, Reply)>> + 'static) -> Search {
    Box::pin(async move {
        tokio::time::timeout(Duration::from_secs(seconds), job)
            .await
            .map_err(|_| io::ErrorKind::TimedOut)?
    })
}
