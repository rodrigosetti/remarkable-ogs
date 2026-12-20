use std::{io, net::SocketAddrV4, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpStream,
    process::{Child, Command},
    time::timeout,
};

const FILES: &[u8] = b"ABCDEFGHJKLMNOPQRST";
pub const KOMI: f64 = 7.5;

fn vertex(point: Option<usize>) -> String {
    match point {
        Some(p) => format!("{}{}", FILES[p % 19] as char, 19 - p / 19),
        None => "pass".into(),
    }
}

fn point(s: &str) -> io::Result<usize> {
    let (&file, rank) = s
        .as_bytes()
        .split_first()
        .ok_or(io::ErrorKind::InvalidData)?;
    let x = FILES
        .iter()
        .position(|&f| f == file.to_ascii_uppercase())
        .ok_or(io::ErrorKind::InvalidData)?;
    let y = std::str::from_utf8(rank)
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| (1..=19).contains(n))
        .ok_or(io::ErrorKind::InvalidData)?;
    Ok((19 - y) * 19 + x)
}

fn executable() -> io::Result<PathBuf> {
    if cfg!(all(target_arch = "arm", target_os = "linux")) {
        Ok(std::env::current_exe()?.with_file_name("gnugo"))
    } else {
        Ok("gnugo".into())
    }
}

pub enum EngineMove {
    Play(Option<usize>),
    Resign,
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Remote {
    pub address: SocketAddrV4,
    pub rank: i8,
}

impl Remote {
    pub fn valid(&self) -> bool {
        let ip = self.address.ip();
        (ip.is_private() || ip.is_loopback())
            && self.address.port() != 0
            && (-20..=9).contains(&self.rank)
    }
}

// A search owns either the GNU Go child or both halves of a TCP connection.
// Dropping a cancelled operation must discard any partial command/reply.
pub struct Gtp {
    _child: Option<Child>,
    input: Box<dyn AsyncWrite + Unpin>,
    output: BufReader<Box<dyn AsyncRead + Unpin>>,
}

impl Gtp {
    pub async fn start(level: u8) -> io::Result<Self> {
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
        if let Some(pid) = child.id() {
            // Best effort: favor the UI over search on a busy tablet. The
            // unreaped child still owns its PID; setpriority takes no pointers.
            unsafe { libc::setpriority(libc::PRIO_PROCESS, pid, 10) };
        }
        let mut gtp = Self {
            input: Box::new(child.stdin.take().unwrap()),
            output: BufReader::new(Box::new(child.stdout.take().unwrap())),
            _child: Some(child),
        };
        gtp.initialize().await?;
        Ok(gtp)
    }

    pub async fn connect(remote: Remote) -> io::Result<(Self, String)> {
        timeout(Duration::from_secs(10), async {
            let socket = TcpStream::connect(remote.address).await?;
            socket.set_nodelay(true)?;
            let (read, write) = socket.into_split();
            let mut gtp = Self {
                input: Box::new(write),
                output: BufReader::new(Box::new(read)),
                _child: None,
            };
            let reply = gtp.command("name").await?;
            let mut name = reply[1..].trim().to_owned();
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
            if has("kata-set-rules") {
                gtp.command("kata-set-rules chinese-ogs").await?;
            }
            if remote.rank != 0 {
                // A regular KataGo process can accept a profile without actually
                // using it for play. Only override an active HumanSL setup.
                if !has("kata-set-param")
                    || !has("kata-get-param")
                    || !gtp.command("kata-get-param humanSLProfile").await?[1..]
                        .trim()
                        .starts_with("rank_")
                {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                let suffix = if remote.rank < 0 { 'k' } else { 'd' };
                let rank = format!("{}{suffix}", remote.rank.unsigned_abs());
                gtp.command(&format!("kata-set-param humanSLProfile rank_{rank}"))
                    .await?;
                name.push_str(" · ");
                name.push_str(&rank);
            }
            gtp.initialize().await?;
            Ok((gtp, name))
        })
        .await?
    }

    async fn initialize(&mut self) -> io::Result<()> {
        self.command("boardsize 19").await?;
        self.command("clear_board").await?;
        self.command(&format!("komi {KOMI}")).await?;
        Ok(())
    }

    async fn command(&mut self, command: &str) -> io::Result<String> {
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
        if !reply.starts_with('=') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(reply)
    }

    pub async fn play(&mut self, color: u8, p: Option<usize>) -> io::Result<()> {
        let side = if color == 1 { 'b' } else { 'w' };
        self.command(&format!("play {side} {}", vertex(p))).await?;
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
            point(text).map(Some).map(EngineMove::Play)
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
            .map(point)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gtp_uses_bottom_origin_and_skips_i() {
        for (p, v) in [
            (0, "A19"),
            (18, "T19"),
            (342, "A1"),
            (360, "T1"),
            (179, "J10"),
        ] {
            assert_eq!(vertex(Some(p)), v);
            assert_eq!(point(v).unwrap(), p);
        }
        for v in ["I1", "A0", "T20", "", "resign"] {
            assert!(point(v).is_err());
        }
    }
}
