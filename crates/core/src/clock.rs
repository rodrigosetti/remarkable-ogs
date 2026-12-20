use serde::Serialize;
use serde_json::Value;

#[derive(Debug, PartialEq, Eq, Clone, Serialize)]
pub struct Display {
    pub text: String,
    pub periods: u32,
    pub overtime: bool,
    pub increment: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
enum Timing {
    Byoyomi { period_ms: u64 },
    Fischer { increment_ms: u64, max_ms: u64 },
}

impl Timing {
    fn from_wire(tc: &Value) -> Result<Self, String> {
        let millis = |key: &str| {
            tc[key]
                .as_u64()
                .and_then(|s| s.checked_mul(1000))
                .filter(|&ms| ms > 0)
                .ok_or_else(|| format!("Invalid clock field: {key}"))
        };
        match tc["system"].as_str() {
            Some("byoyomi") => Ok(Self::Byoyomi {
                period_ms: millis("period_time")?,
            }),
            Some("fischer") => {
                let max_ms = millis("max_time")?;
                if millis("initial_time")? > max_ms {
                    return Err("Fischer starting time exceeds the maximum".into());
                }
                Ok(Self::Fischer {
                    increment_ms: millis("time_increment")?,
                    max_ms,
                })
            }
            other => Err(format!(
                "Unsupported clock: {}. Choose byo-yomi or Fischer",
                other.unwrap_or("unspecified")
            )),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Bank {
    main_ms: u64,
    periods: u32,
    skip_bonus: bool,
}

impl Bank {
    fn from_wire(time: &Value, timing: Timing) -> Result<Self, String> {
        let seconds = time["thinking_time"].as_f64().ok_or("Missing main time")?;
        let periods = match timing {
            Timing::Fischer { .. } => 0,
            Timing::Byoyomi { .. } => time["periods"]
                .as_u64()
                .and_then(|n| n.try_into().ok())
                .ok_or("Invalid period count")?,
        };
        Ok(Self {
            main_ms: (seconds * 1000.0).round() as u64,
            periods,
            skip_bonus: time["skip_bonus"] == true,
        })
    }

    fn after(self, elapsed_ms: u64, timing: Timing) -> Face {
        let Timing::Byoyomi { period_ms } = timing else {
            return Face {
                left_ms: self.main_ms.saturating_sub(elapsed_ms),
                periods: 0,
                overtime: false,
            };
        };
        if elapsed_ms < self.main_ms {
            return Face {
                left_ms: self.main_ms - elapsed_ms,
                periods: self.periods,
                overtime: false,
            };
        }
        // The period in progress counts toward the number remaining. A whole
        // elapsed period consumes one, even exactly at a period boundary.
        let used = elapsed_ms - self.main_ms;
        let periods = u64::from(self.periods).saturating_sub(used / period_ms) as u32;
        Face {
            left_ms: if periods == 0 {
                0
            } else {
                period_ms - used % period_ms
            },
            periods,
            overtime: true,
        }
    }
}

struct Face {
    left_ms: u64,
    periods: u32,
    overtime: bool,
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    Running,
    Paused(i64),
    Start(Option<i64>),
}

/// Player banks are the OGS snapshot at `last_move`, not at receipt.
#[derive(Debug, Clone)]
pub struct Clock {
    banks: [Bank; 2],
    current: u8,
    timing: Timing,
    mode: Mode,
    last_move: i64,
    server_ms: i64,
    mono_ms: u64,
}

impl Clock {
    pub fn from_wire(
        clock: &Value,
        tc: &Value,
        server_ms: i64,
        mono_ms: u64,
    ) -> Result<Self, String> {
        let timing = Timing::from_wire(tc)?;
        let black = clock["black_player_id"]
            .as_u64()
            .ok_or("Missing black player")?;
        let white = clock["white_player_id"]
            .as_u64()
            .ok_or("Missing white player")?;
        let current = match clock["current_player"].as_u64() {
            Some(id) if id == black && id != white => 1,
            Some(id) if id == white && id != black => 2,
            _ => return Err("Unknown player on clock".into()),
        };
        let last_move = clock["last_move"]
            .as_i64()
            .ok_or("Missing clock timestamp")?;
        let pause = &clock["pause"];
        let since = pause["paused_since"]
            .as_i64()
            .or_else(|| clock["paused_since"].as_i64());
        let paused = pause["paused"]
            .as_bool()
            .unwrap_or_else(|| since.is_some_and(|t| t > 0));
        let mode = if paused || clock["stone_removal_mode"] == true {
            let mut time = since.unwrap_or(server_ms);
            // Legacy pause timestamps can be Unix seconds instead of ms.
            if last_move > 1_000_000_000_000 && (1_000_000_000..2_000_000_000).contains(&time) {
                time *= 1000;
            }
            Mode::Paused(time)
        } else if clock["start_mode"] == true {
            Mode::Start(clock["expiration"].as_i64())
        } else {
            Mode::Running
        };
        Ok(Self {
            banks: [
                Bank::from_wire(&clock["black_time"], timing)?,
                Bank::from_wire(&clock["white_time"], timing)?,
            ],
            current,
            timing,
            mode,
            last_move,
            server_ms,
            mono_ms,
        })
    }

    pub fn correct(&mut self, server_ms: i64, mono_ms: u64) {
        self.server_ms = server_ms;
        self.mono_ms = mono_ms;
    }

    fn now(&self, mono_ms: u64) -> i64 {
        self.server_ms
            .saturating_add_unsigned(mono_ms.saturating_sub(self.mono_ms))
    }

    pub fn active(&self) -> u8 {
        if matches!(self.mode, Mode::Running) {
            self.current
        } else {
            0
        }
    }

    fn face(&self, color: u8, now: i64) -> Face {
        let bank = self.banks[usize::from(color - 1)];
        let elapsed = if color != self.current {
            0
        } else {
            let end = match self.mode {
                Mode::Running => now,
                Mode::Paused(time) => time,
                // During start mode the reference UI shows a separate first-move
                // deadline in place of the moving player's uncharged bank.
                Mode::Start(Some(deadline)) => {
                    return Face {
                        left_ms: deadline.saturating_sub(now).max(0) as u64,
                        periods: bank.periods,
                        overtime: false,
                    };
                }
                Mode::Start(None) => self.last_move,
            };
            end.saturating_sub(self.last_move).max(0) as u64
        };
        bank.after(elapsed, self.timing)
    }

    /// Project a turn switch until the next authoritative clock snapshot.
    pub fn played(&mut self, next_color: u8, mono_ms: u64) {
        let now = self.now(mono_ms);
        if !matches!(self.mode, Mode::Start(_)) {
            let face = self.face(self.current, now);
            let bank = &mut self.banks[usize::from(self.current - 1)];
            bank.main_ms = if face.overtime { 0 } else { face.left_ms };
            bank.periods = face.periods;
            if let Timing::Fischer {
                increment_ms,
                max_ms,
            } = self.timing
                && !bank.skip_bonus
                && bank.main_ms > 0
            {
                bank.main_ms = bank.main_ms.saturating_add(increment_ms).min(max_ms);
            }
            bank.skip_bonus = false;
        }
        self.current = next_color;
        self.last_move = now;
        if !matches!(self.mode, Mode::Paused(_)) {
            self.mode = Mode::Running;
        }
    }

    pub fn display(&self, color: u8, mono_ms: u64) -> Display {
        let face = self.face(color, self.now(mono_ms));
        // OGS Clock.prettyTime uses ceil((ms - 1) / 1000).
        let seconds = face.left_ms.saturating_sub(1).div_ceil(1000);
        let text = if seconds >= 3600 {
            format!(
                "{:02}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        } else {
            format!("{:02}:{:02}", seconds / 60, seconds % 60)
        };
        Display {
            text,
            periods: face.periods,
            overtime: face.overtime,
            increment: match self.timing {
                Timing::Fischer { increment_ms, .. } => Some(increment_ms / 1000),
                Timing::Byoyomi { .. } => None,
            },
        }
    }

    /// Delay to the next change of digits, overtime state, or period count.
    pub fn next_ms(&self, mono_ms: u64) -> Option<u64> {
        let now = self.now(mono_ms);
        let lead = match self.mode {
            Mode::Paused(_) | Mode::Start(None) => return None,
            Mode::Start(Some(_)) => 0,
            Mode::Running => self.last_move.saturating_sub(now).max(0) as u64,
        };
        let face = self.face(self.current, now);
        let delay = match face.left_ms {
            0 => return None,
            1 if matches!(self.mode, Mode::Start(_)) => return None,
            1 => 1, // digits are zero but the bank/period changes at zero ms
            ms => (ms - 2) % 1000 + 1,
        };
        Some(lead + delay)
    }
}
