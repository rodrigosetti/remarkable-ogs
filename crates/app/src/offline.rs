use crate::{
    game::{Game, Phase},
    gtp::Gtp,
    session::Intent,
};
use goban_core::{Board, encode};
use serde_json::Value;
use std::{
    env, fs,
    future::{Future, pending},
    io,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    pin::Pin,
    time::Duration,
};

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

fn save_level(level: u8) -> io::Result<()> {
    let dir = settings_dir().ok_or(io::ErrorKind::NotFound)?;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&dir)?;
    fs::write(dir.join("gnugo-level"), level.to_string())
}

enum Reply {
    Started { level: u8, color: u8 },
    Move(Option<usize>),
    Undone,
    Dead(Vec<usize>),
}

type Search = Pin<Box<dyn Future<Output = io::Result<(Gtp, Reply)>>>>;

/// The offline opponent has access to the shared game and UI only, never
/// an OGS request channel. One outstanding operation owns the engine.
pub struct Offline {
    pub level: u8,
    pub game: Option<Game>,
    engine: Option<Gtp>,
    search: Option<Search>,
    passed: bool,
}

impl Offline {
    pub fn new() -> Self {
        let level = settings_dir()
            .and_then(|dir| fs::read_to_string(dir.join("gnugo-level")).ok())
            .and_then(|value| value.trim().parse::<u8>().ok())
            .filter(|&n| n <= 10)
            .unwrap_or(3);
        Self {
            level,
            game: None,
            engine: None,
            search: None,
            passed: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.search.is_some()
    }

    pub fn action(&mut self, intent: Intent, ui: &mut Vec<Value>) -> Result<(), String> {
        use Intent::*;
        if self.busy() {
            return Ok(());
        }
        let Some(game) = self.game.as_mut() else {
            if let StartOffline { level, color } = intent {
                if level > 10 || !matches!(color, 1 | 2) {
                    return Err("Choose a level from 0 to 10 and a stone color.".into());
                }
                self.search = Some(search(async move {
                    Ok((Gtp::start(level).await?, Reply::Started { level, color }))
                }));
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
                game.place(point, ui)?;
                let score = self.passed && point.is_none();
                self.passed = point.is_none();
                let mine = game.mine;
                let mut engine = self.engine.take().unwrap();
                self.search = Some(search(async move {
                    engine.play(mine, point).await?;
                    let reply = if score {
                        Reply::Dead(engine.dead_stones().await?)
                    } else {
                        Reply::Move(engine.generate(3 - mine).await?)
                    };
                    Ok((engine, reply))
                }));
            }
            RequestUndo { number }
                if game.my_turn()
                    && game.can_request_undo(true)
                    && number == game.board.history().len() =>
            {
                let mut engine = self.engine.take().unwrap();
                self.search = Some(search(async move {
                    engine.undo_turn().await?;
                    Ok((engine, Reply::Undone))
                }));
            }
            Resign { confirmed: true } if game.phase == Phase::Play => {
                game.result = format!(
                    "{} wins · Resignation",
                    if game.mine == 1 { "White" } else { "Black" }
                );
                game.phase = Phase::Finished;
                self.engine = None;
            }
            Mark { point } if game.phase == Phase::Scoring && point < 361 => {
                let (stones, remove) = game.mark_group(point);
                game.local_mark(&stones, remove)?;
            }
            Accept { proposal } if game.phase == Phase::Scoring && proposal == game.proposal => {
                game.finish_local();
                self.engine = None;
            }
            Reject if game.phase == Phase::Scoring => {
                game.resume();
                self.passed = false;
                if !game.my_turn() {
                    self.generate();
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn generate(&mut self) {
        let color = self.game.as_ref().unwrap().board.turn();
        let mut engine = self.engine.take().unwrap();
        self.search = Some(search(async move {
            let point = engine.generate(color).await?;
            Ok((engine, Reply::Move(point)))
        }));
    }

    // Keep the future (including partially read GTP lines and its deadline)
    // across select! iterations when UI input arrives during a search.
    pub async fn reply(&mut self, ui: &mut Vec<Value>) -> Result<&'static str, String> {
        let Some(job) = &mut self.search else {
            return pending().await;
        };
        let result = job.await;
        self.search = None;
        let (engine, reply) = result.map_err(|_| {
            if self.game.is_none() {
                "Could not start GNU Go. Check the engine installation."
            } else {
                "GNU Go stopped responding. Start a new offline game."
            }
        })?;
        self.engine = Some(engine);
        match reply {
            Reply::Started { level, color } => {
                let game = Game::offline(color, level);
                game.snapshot(ui);
                self.game = Some(game);
                if color == 2 {
                    self.generate();
                }
                if level != self.level {
                    self.level = level;
                    if save_level(level).is_err() {
                        return Ok("Could not save the GNU Go level.");
                    }
                }
            }
            Reply::Move(point) => {
                let game = self.game.as_mut().unwrap();
                game.place(point, ui)?;
                if point.is_none() && self.passed {
                    let mut engine = self.engine.take().unwrap();
                    self.search = Some(search(async move {
                        let dead = engine.dead_stones().await?;
                        Ok((engine, Reply::Dead(dead)))
                    }));
                }
                self.passed = point.is_none();
            }
            Reply::Undone => {
                let game = self.game.as_mut().unwrap();
                let moves = game.board.history();
                let mut board = Board::chinese();
                board.replay(&moves[..moves.len() - 2])?;
                self.passed = board.history().last() == Some(&None);
                game.board = board;
                game.snapshot(ui);
            }
            Reply::Dead(dead) => {
                let game = self.game.as_mut().unwrap();
                let proposal = dead
                    .into_iter()
                    .map(|p| encode(Some(p)))
                    .collect::<String>();
                game.change_proposal(&proposal)?;
                game.begin_scoring();
            }
        }
        Ok("")
    }
}

fn search(job: impl Future<Output = io::Result<(Gtp, Reply)>> + 'static) -> Search {
    Box::pin(async move {
        tokio::time::timeout(Duration::from_secs(120), job)
            .await
            .map_err(|_| io::ErrorKind::TimedOut)?
    })
}
