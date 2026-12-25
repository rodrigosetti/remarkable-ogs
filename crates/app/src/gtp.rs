use goban_core::BoardSize;
use serde::{Deserialize, Serialize};
use std::{io, net::SocketAddrV4, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpStream,
    process::{Child, Command},
    time::timeout,
};

const FILES: &[u8] = b"ABCDEFGHJKLMNOPQRST";
pub const KOMI: f64 = 7.5;

pub(crate) fn vertex(size: BoardSize, point: Option<usize>) -> String {
    let n = size.side();
    match point {
        Some(p) => format!("{}{}", FILES[p % n] as char, n - p / n),
        None => "pass".into(),
    }
}

fn point(size: BoardSize, s: &str) -> io::Result<usize> {
    let (&file, rank) = s
        .as_bytes()
        .split_first()
        .ok_or(io::ErrorKind::InvalidData)?;
    let x = FILES[..size.side()]
        .iter()
        .position(|&f| f == file.to_ascii_uppercase())
        .ok_or(io::ErrorKind::InvalidData)?;
    let y = std::str::from_utf8(rank)
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| (1..=size.side()).contains(n))
        .ok_or(io::ErrorKind::InvalidData)?;
    Ok((size.side() - y) * size.side() + x)
}

fn executable() -> io::Result<PathBuf> {
    if cfg!(all(target_arch = "arm", target_os = "linux")) {
        Ok(std::env::current_exe()?.with_file_name("gnugo"))
    } else {
        Ok("gnugo".into())
    }
}

pub struct Engine {
    pub name: String,
    pub settings: Option<String>,
}

impl Engine {
    pub fn gnugo(level: u8) -> Self {
        Self {
            name: "GNU Go".into(),
            settings: Some(format!("Level {level}")),
        }
    }
}

pub enum EngineMove {
    Play(Option<usize>),
    Resign,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Katago,
    Modern,
    Classical,
    Historical,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Variety {
    Low,
    Normal,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Options {
    pub opponent: Style,
    pub rank: i8,
    pub year: u16,
    pub color: u8,
    pub variety: Variety,
    pub resign: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            opponent: Style::Katago,
            rank: -5,
            year: 1970,
            color: 1,
            variety: Variety::Normal,
            resign: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Remote {
    pub address: SocketAddrV4,
    #[serde(default)]
    pub options: Options,
}

impl Remote {
    pub fn valid(&self) -> bool {
        let ip = self.address.ip();
        (ip.is_private() || ip.is_loopback())
            && self.address.port() != 0
            && matches!(self.options.rank, -20..=-1 | 1..=9)
            && (1800..=2023).contains(&self.options.year)
            && self.options.color <= 2
    }
}

#[derive(Debug)]
pub(super) struct BoardSizeRefused(BoardSize);

impl std::fmt::Display for BoardSizeRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let side = self.0.side();
        write!(
            f,
            "The engine refused a {side}×{side} board. Choose a supported size or server."
        )
    }
}

impl std::error::Error for BoardSizeRefused {}

// A search owns either the GNU Go child or both halves of a TCP connection.
// Dropping a cancelled operation must discard any partial command/reply.
pub struct Gtp {
    pub size: BoardSize,
    _child: Option<Child>,
    input: Box<dyn AsyncWrite + Unpin>,
    output: BufReader<Box<dyn AsyncRead + Unpin>>,
}

fn lower_search_priority(child: &Child) {
    if let Some(pid) = child.id() {
        // SAFETY: This unreaped child owns its PID. setpriority takes only
        // scalar arguments. Failure leaves GNU Go running at normal priority.
        #[expect(unsafe_code, reason = "no std API for POSIX child priority")]
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, pid, 10);
        }
    }
}

impl Gtp {
    pub async fn start(level: u8, size: BoardSize) -> io::Result<Self> {
        let mut child = Command::new(executable()?)
            .args([
                "--mode",
                "gtp",
                "--chinese-rules",
                "--never-resign",
                "--level",
            ])
            .arg(level.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        lower_search_priority(&child);
        let mut gtp = Self {
            size,
            input: Box::new(child.stdin.take().unwrap()),
            output: BufReader::new(Box::new(child.stdout.take().unwrap())),
            _child: Some(child),
        };
        gtp.initialize().await?;
        Ok(gtp)
    }

    pub async fn connect(remote: Remote, size: BoardSize) -> io::Result<(Self, Engine)> {
        timeout(Duration::from_secs(10), async {
            let socket = TcpStream::connect(remote.address).await?;
            socket.set_nodelay(true)?;
            let (read, write) = socket.into_split();
            let mut gtp = Self {
                size,
                input: Box::new(write),
                output: BufReader::new(Box::new(read)),
                _child: None,
            };
            let reply = gtp.command("name").await?;
            let name = reply[1..].trim().to_owned();
            if name.is_empty() || name.len() > 48 || name.contains(char::is_control) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let commands = gtp.command("list_commands").await?;
            let has = |cmd| commands[1..].split_whitespace().any(|s| s == cmd);
            if !["genmove", "play", "undo", "final_status_list"]
                .into_iter()
                .all(has)
            {
                return Err(io::ErrorKind::Unsupported.into());
            }
            let options = remote.options;
            if has("kata-set-rules") {
                gtp.command("kata-set-rules aga").await?;
            }
            let settings = if has("kata-set-param") {
                gtp.configure(options, has("kata-get-models")).await?
            } else if options.opponent == Style::Katago
                && options.variety == Variety::Normal
                && options.resign
            {
                // Plain GTP engines must already be configured for these terms.
                None
            } else {
                return Err(io::ErrorKind::InvalidInput.into());
            };
            gtp.initialize().await?;
            Ok((gtp, Engine { name, settings }))
        })
        .await?
    }

    async fn configure(&mut self, options: Options, models: bool) -> io::Result<Option<String>> {
        let human = options.opponent != Style::Katago;
        let human_model = if models {
            let reply = self.command("kata-get-models").await?;
            let models: Vec<serde_json::Value> = serde_json::from_str(&reply[1..])?;
            models
                .iter()
                .skip(1)
                .any(|m| m["usesHumanSLProfile"] == true)
        } else {
            false
        };
        let mut settings = None;
        if human {
            if !human_model {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let profile = match options.opponent {
                Style::Historical => {
                    settings = Some(format!("Pro {}", options.year));
                    format!("proyear_{}", options.year)
                }
                Style::Modern | Style::Classical => {
                    let (label, prefix) = if options.opponent == Style::Modern {
                        ("Modern", "rank")
                    } else {
                        ("Classical", "preaz")
                    };
                    let suffix = if options.rank < 0 { 'k' } else { 'd' };
                    let rank = format!("{}{suffix}", options.rank.unsigned_abs());
                    settings = Some(format!("{label} {rank}"));
                    format!("{prefix}_{rank}")
                }
                Style::Katago => unreachable!(),
            };
            self.command(&format!("kata-set-param humanSLProfile {profile}"))
                .await?;
            self.command("kata-set-param humanSLChosenMoveIgnorePass true")
                .await?;
        }
        if human_model {
            self.command(if human {
                "kata-set-param humanSLChosenMoveProp 1"
            } else {
                "kata-set-param humanSLChosenMoveProp 0"
            })
            .await?;
        }
        // Keep ordinary search close to its best move; human profiles sample
        // a broader distribution even at normal variety.
        let (early, late) = match (human, options.variety) {
            (false, Variety::Low) => (0.0, 0.0),
            (false, Variety::Normal) => (0.5, 0.1),
            (false, Variety::High) => (1.0, 0.5),
            (true, Variety::Low) => (0.5, 0.3),
            (true, Variety::Normal) => (0.85, 0.7),
            (true, Variety::High) => (1.2, 1.0),
        };
        self.command(&format!(
            "kata-set-param chosenMoveTemperatureEarly {early}"
        ))
        .await?;
        self.command(&format!("kata-set-param chosenMoveTemperature {late}"))
            .await?;
        self.command(&format!(
            "kata-set-param allowResignation {}",
            options.resign
        ))
        .await?;
        self.command("kata-set-param maxTime 5").await?;
        self.command("kata-set-param ponderingEnabled true").await?;
        Ok(settings)
    }

    async fn initialize(&mut self) -> io::Result<()> {
        let reply = self
            .exchange(&format!("boardsize {}", self.size.side()))
            .await?;
        match reply.as_bytes().first() {
            Some(b'=') => (),
            Some(b'?') => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    BoardSizeRefused(self.size),
                ));
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
        self.command("clear_board").await?;
        self.command(&format!("komi {KOMI}")).await?;
        Ok(())
    }

    async fn command(&mut self, command: &str) -> io::Result<String> {
        let reply = self.exchange(command).await?;
        if !reply.starts_with('=') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(reply)
    }

    async fn exchange(&mut self, command: &str) -> io::Result<String> {
        let mut reply = String::with_capacity(command.len() + 1);
        reply.push_str(command);
        reply.push('\n');
        self.input.write_all(reply.as_bytes()).await?;
        reply.clear();
        // Bound even a single unterminated line from a wrong LAN service.
        let mut response = (&mut self.output).take(16 * 1024);
        loop {
            let start = reply.len();
            if response.read_line(&mut reply).await? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            if reply[start..].trim().is_empty() {
                break;
            }
        }
        Ok(reply)
    }

    pub async fn play(&mut self, color: u8, p: Option<usize>) -> io::Result<()> {
        let side = if color == 1 { 'b' } else { 'w' };
        self.command(&format!("play {side} {}", vertex(self.size, p)))
            .await?;
        Ok(())
    }

    pub async fn generate(&mut self, color: u8) -> io::Result<EngineMove> {
        let reply = self
            .command(if color == 1 { "genmove b" } else { "genmove w" })
            .await?;
        let text = reply[1..].trim();
        if text.eq_ignore_ascii_case("pass") {
            Ok(EngineMove::Play(None))
        } else if text.eq_ignore_ascii_case("resign") {
            Ok(EngineMove::Resign)
        } else {
            point(self.size, text).map(Some).map(EngineMove::Play)
        }
    }

    pub async fn undo_turn(&mut self) -> io::Result<()> {
        self.command("undo").await?;
        self.command("undo").await?;
        Ok(())
    }

    pub async fn dead_stones(&mut self) -> io::Result<Vec<usize>> {
        self.command("final_status_list dead").await?[1..]
            .split_whitespace()
            .map(|s| point(self.size, s))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gtp_uses_bottom_origin_and_skips_i() {
        for (size, top, right, past_file, past_rank) in [
            (BoardSize::Nine, "A9", "J1", "K1", "A10"),
            (BoardSize::Thirteen, "A13", "N1", "O1", "A14"),
            (BoardSize::Nineteen, "A19", "T1", "U1", "A20"),
        ] {
            for (p, v) in [
                (0, top),
                (size.area() - 1, right),
                (size.area() - size.side(), "A1"),
                (size.area() - size.side() + 8, "J1"),
            ] {
                assert_eq!(vertex(size, Some(p)), v);
                assert_eq!(point(size, v).unwrap(), p);
            }
            for v in [past_file, past_rank, "I1", "A0", "", "resign"] {
                assert_eq!(
                    point(size, v).unwrap_err().kind(),
                    io::ErrorKind::InvalidData
                );
            }
        }
    }
}
