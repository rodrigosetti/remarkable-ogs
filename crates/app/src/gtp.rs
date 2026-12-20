use std::{io, path::PathBuf, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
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

/// One private process per offline game. No pondering: GNU Go blocks on stdin
/// between commands. Dropping an in-flight search also stops its process.
pub struct Gtp {
    _child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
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
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            _child: child,
        };
        gtp.command("boardsize 19").await?;
        gtp.command("clear_board").await?;
        gtp.command(&format!("komi {KOMI}")).await?;
        Ok(gtp)
    }

    async fn command(&mut self, command: &str) -> io::Result<String> {
        self.input.write_all(command.as_bytes()).await?;
        self.input.write_all(b"\n").await?;
        let mut reply = String::new();
        loop {
            let start = reply.len();
            if self.output.read_line(&mut reply).await? == 0 {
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

    pub async fn generate(&mut self, color: u8) -> io::Result<Option<usize>> {
        let reply = self
            .command(if color == 1 { "genmove b" } else { "genmove w" })
            .await?;
        let text = reply[1..].trim();
        if text.eq_ignore_ascii_case("pass") {
            Ok(None)
        } else {
            point(text).map(Some)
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
