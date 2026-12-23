use crate::{ClockSystem, Speed};
use serde::Serialize;
use serde_json::Value;
use std::fmt;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// Exact, compact time-control terms (wire durations are in seconds).
#[must_use]
pub fn duration(seconds: u64) -> String {
    for (unit, suffix) in [(DAY, 'd'), (HOUR, 'h'), (MINUTE, 'm')] {
        if seconds != 0 && seconds.is_multiple_of(unit) {
            return format!("{}{suffix}", seconds / unit);
        }
    }
    format!("{seconds}s")
}

#[derive(Debug, PartialEq, Eq, Clone, Serialize)]
pub struct Display {
    pub text: String,
    pub periods: u32,
    pub overtime: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moves_left: Option<u32>,
}

/// Exact projection, separate from Display so sub-digit changes don't repaint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Projection {
    /// Current main bank, period, block or first-move countdown. None is untimed.
    pub left_ms: Option<u64>,
    /// Time to exhaust all remaining periods or the current Canadian block,
    /// including main time. Sort by this, not the rounded digits.
    pub total_ms: Option<u64>,
    pub periods: u32,
    pub moves_left: Option<u32>,
    pub overtime: bool,
}

#[derive(Clone, Copy, Debug)]
enum Timing {
    Byoyomi {
        main_ms: u64,
        period_ms: u64,
        periods: u32,
    },
    Fischer {
        initial_ms: u64,
        increment_ms: u64,
        max_ms: u64,
    },
    Simple {
        per_move_ms: u64,
    },
    Absolute {
        total_ms: u64,
    },
    Canadian {
        main_ms: u64,
        block_ms: u64,
        stones: u32,
    },
    Untimed,
}

fn count(value: &Value, key: &str) -> Result<u32, String> {
    value[key]
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(|| format!("Invalid clock field: {key}"))
}

impl Timing {
    fn from_wire(tc: &Value) -> Result<Self, String> {
        let millis = |key: &str| {
            tc[key]
                .as_u64()
                .and_then(|s| s.checked_mul(1000))
                .filter(|&ms| ms > 0 || key == "main_time")
                .ok_or_else(|| format!("Invalid clock field: {key}"))
        };
        let name = tc["system"].as_str().unwrap_or("unspecified");
        match ClockSystem::from(name) {
            ClockSystem::Byoyomi => {
                let main_ms = millis("main_time")?;
                let periods = count(tc, "periods")?;
                if periods == 0 {
                    return Err("Invalid period count".into());
                }
                Ok(Self::Byoyomi {
                    main_ms,
                    period_ms: millis("period_time")?,
                    periods,
                })
            }
            ClockSystem::Fischer => {
                let max_ms = millis("max_time")?;
                let initial_ms = millis("initial_time")?;
                if initial_ms > max_ms {
                    return Err("Fischer starting time exceeds the maximum".into());
                }
                Ok(Self::Fischer {
                    initial_ms,
                    increment_ms: millis("time_increment")?,
                    max_ms,
                })
            }
            ClockSystem::Simple => Ok(Self::Simple {
                per_move_ms: millis("per_move")?,
            }),
            ClockSystem::Absolute => Ok(Self::Absolute {
                total_ms: millis("total_time")?,
            }),
            ClockSystem::Canadian => {
                let main_ms = millis("main_time")?;
                let stones = count(tc, "stones_per_period")?;
                if stones == 0 {
                    return Err("Empty Canadian block".into());
                }
                Ok(Self::Canadian {
                    main_ms,
                    block_ms: millis("period_time")?,
                    stones,
                })
            }
            ClockSystem::Untimed => Ok(Self::Untimed),
            ClockSystem::Unsupported => Err(format!("Unsupported clock: {name}")),
        }
    }
}

impl fmt::Display for Timing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let term = |ms| duration(ms / 1000);
        match *self {
            Self::Fischer {
                initial_ms,
                increment_ms,
                max_ms,
            } => write!(
                f,
                "Fischer {} + {} (max {})",
                term(initial_ms),
                term(increment_ms),
                term(max_ms)
            ),
            Self::Byoyomi {
                main_ms,
                period_ms,
                periods,
            } => write!(f, "{} + {periods} × {}", term(main_ms), term(period_ms)),
            Self::Simple { per_move_ms } => write!(f, "{} per move", term(per_move_ms)),
            Self::Absolute { total_ms } => write!(f, "Absolute {}", term(total_ms)),
            Self::Canadian {
                main_ms,
                block_ms,
                stones,
            } => write!(
                f,
                "Canadian {} + {stones} stones / {}",
                term(main_ms),
                term(block_ms)
            ),
            Self::Untimed => f.write_str("Untimed"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Bank {
    main_ms: u64,
    periods: u32,
    skip_bonus: bool,
    block_ms: u64,
    moves_left: Option<u32>,
}

fn bank_ms(value: &Value, scale: f64) -> Result<u64, String> {
    let ms = value.as_f64().ok_or("Missing clock duration")? * scale;
    // 2^64 is exactly representable; u64::MAX is not.
    if !(0.0..2.0_f64.powi(64)).contains(&ms) {
        return Err("Invalid clock duration".into());
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Rust has no checked f64-to-u64 conversion; the range check excludes negative, nonfinite and overflowing milliseconds, and round removes the fraction"
    )]
    let rounded = ms.round() as u64;
    Ok(rounded)
}

impl Bank {
    fn from_wire(time: &Value, timing: Timing) -> Result<Self, String> {
        let mut bank = Self::default();
        match timing {
            Timing::Untimed => return Ok(bank),
            Timing::Simple { .. } if time.is_number() => {
                // Bare simple banks are milliseconds, unlike thinking_time.
                bank.main_ms = bank_ms(time, 1.0)?;
                return Ok(bank);
            }
            Timing::Byoyomi { .. } => bank.periods = count(time, "periods")?,
            Timing::Canadian { stones, .. } => {
                let moves = count(time, "moves_left")?;
                if !(1..=stones).contains(&moves) {
                    return Err("Invalid moves left in Canadian block".into());
                }
                bank.moves_left = Some(moves);
                bank.block_ms = bank_ms(&time["block_time"], 1000.0)?;
            }
            Timing::Fischer { .. } => {
                if let Some(skip) = time.get("skip_bonus") {
                    bank.skip_bonus = skip.as_bool().ok_or("Invalid skip_bonus")?;
                }
            }
            _ => {}
        }
        bank.main_ms = bank_ms(&time["thinking_time"], 1000.0)?;
        Ok(bank)
    }

    fn after(self, elapsed: u64, timing: Timing) -> Projection {
        if matches!(timing, Timing::Untimed) {
            return Projection::default();
        }
        let main = self.main_ms.saturating_sub(elapsed);
        let used = elapsed.saturating_sub(self.main_ms);
        let mut left = main;
        let mut periods = self.periods;
        let extra = match timing {
            Timing::Byoyomi { period_ms, .. } => {
                // The period in progress counts, even exactly at its start.
                let spent = u32::try_from(used / period_ms).unwrap_or(u32::MAX);
                periods = periods.saturating_sub(spent);
                let partial = used % period_ms;
                if main == 0 && periods != 0 {
                    left = period_ms - partial;
                }
                period_ms
                    .saturating_mul(periods.into())
                    .saturating_sub(partial)
            }
            Timing::Canadian { .. } => {
                let block = self.block_ms.saturating_sub(used);
                if main == 0 {
                    left = block;
                }
                block
            }
            _ => 0,
        };
        Projection {
            left_ms: Some(left),
            total_ms: Some(main.saturating_add(extra)),
            periods,
            moves_left: self.moves_left,
            overtime: main == 0
                && matches!(timing, Timing::Byoyomi { .. } | Timing::Canadian { .. }),
        }
    }

    fn played(&mut self, elapsed: u64, timing: Timing) {
        let face = self.after(elapsed, timing);
        let Some(left) = face.left_ms else { return };
        self.main_ms = if face.overtime { 0 } else { left };
        match timing {
            Timing::Simple { per_move_ms } => self.main_ms = per_move_ms,
            Timing::Fischer {
                increment_ms,
                max_ms,
                ..
            } if !self.skip_bonus && left > 0 => {
                self.main_ms = left.saturating_add(increment_ms).min(max_ms);
            }
            Timing::Byoyomi { .. } => self.periods = face.periods,
            Timing::Canadian {
                block_ms, stones, ..
            } if face.overtime => {
                let moves = self.moves_left.expect("Canadian bank");
                if moves == 1 {
                    self.block_ms = block_ms;
                    self.moves_left = Some(stones);
                } else {
                    self.block_ms = left;
                    self.moves_left = Some(moves - 1);
                }
            }
            _ => {}
        }
        self.skip_bonus = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    Weekend,
    Vacation(u64),
    Player(Option<u64>),
    Moderator(Option<u64>),
    System,
    Server,
    StoneRemoval,
    Unknown,
}

#[derive(Clone, Debug)]
struct Pause {
    since: i64,
    reasons: Vec<PauseReason>,
}

impl Pause {
    fn from_wire(clock: &Value, game: &Value, server_ms: i64) -> Result<Option<Self>, String> {
        let update = &clock["pause"];
        let paused = update["paused"]
            .as_bool()
            .or_else(|| clock["paused"].as_bool())
            .or_else(|| game["paused"].as_bool());
        let control = update
            .get("pause_control")
            .or_else(|| clock.get("pause_control"))
            .unwrap_or(&game["pause_control"]);
        let mut reasons = Vec::new();
        if paused != Some(false) && !control.is_null() {
            for (key, value) in control.as_object().ok_or("Invalid pause control")? {
                if value == false || value.is_null() {
                    continue;
                }
                reasons.push(match key.as_str() {
                    "weekend" => PauseReason::Weekend,
                    "paused" => PauseReason::Player(value["pausing_player_id"].as_u64()),
                    "moderator_paused" => PauseReason::Moderator(value["moderator_id"].as_u64()),
                    "server" => PauseReason::Server,
                    "system" => PauseReason::System,
                    "stone-removal" => PauseReason::StoneRemoval,
                    _ => key
                        .strip_prefix("vacation-")
                        .and_then(|id| id.parse().ok())
                        .map_or(PauseReason::Unknown, PauseReason::Vacation),
                });
            }
        }
        if clock["stone_removal_mode"] == true && !reasons.contains(&PauseReason::StoneRemoval) {
            reasons.push(PauseReason::StoneRemoval);
        }
        if reasons.is_empty() {
            // OGS can retain paused_since after resuming; it only dates a current pause.
            if paused != Some(true) {
                return Ok(None);
            }
            reasons.push(PauseReason::Unknown);
        }
        let mut since = update["paused_since"]
            .as_i64()
            .or_else(|| clock["paused_since"].as_i64())
            .or_else(|| game["paused_since"].as_i64())
            .filter(|&t| t > 0 && paused != Some(false))
            .unwrap_or(server_ms);
        if server_ms >= 1_000_000_000_000 && (1_000_000_000..10_000_000_000).contains(&since) {
            since *= 1000; // legacy Unix seconds
        }
        Ok(Some(Self { since, reasons }))
    }
}

/// Player banks are the OGS snapshot at `last_move`, not at receipt.
#[derive(Debug, Clone)]
pub struct Clock {
    banks: [Bank; 2],
    current: u8,
    timing: Timing,
    speed: Option<Speed>,
    compact: bool,
    pause: Option<Pause>,
    start: bool,
    expiration: Option<i64>,
    last_move: i64,
    server_ms: i64,
    mono_ms: u64,
}

impl Clock {
    /// Anchor an OGS clock update to server and monotonic time in milliseconds.
    ///
    /// # Errors
    /// Rejects unsupported time controls and invalid players, timestamps,
    /// time banks or pause controls.
    pub fn from_wire(
        clock: &Value,
        tc: &Value,
        server_ms: i64,
        mono_ms: u64,
    ) -> Result<Self, String> {
        Self::parse(clock, tc, &Value::Null, server_ms, mono_ms)
    }

    /// Full gamedata may carry pause control alongside the clock, even when untimed.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::from_wire`], including invalid
    /// pause controls supplied at the game level.
    pub fn from_game(game: &Value, server_ms: i64, mono_ms: u64) -> Result<Self, String> {
        Self::parse(
            &game["clock"],
            &game["time_control"],
            game,
            server_ms,
            mono_ms,
        )
    }

    fn parse(
        clock: &Value,
        tc: &Value,
        game: &Value,
        server_ms: i64,
        mono_ms: u64,
    ) -> Result<Self, String> {
        let timing = Timing::from_wire(tc)?;
        // Only missing/null speed permits inference from the banks.
        let speed =
            (!tc["speed"].is_null()).then(|| Speed::from(tc["speed"].as_str().unwrap_or_default()));
        Self::from_snapshot(clock, timing, speed, game, server_ms, mono_ms)
    }

    fn from_snapshot(
        clock: &Value,
        timing: Timing,
        speed: Option<Speed>,
        game: &Value,
        server_ms: i64,
        mono_ms: u64,
    ) -> Result<Self, String> {
        let untimed = matches!(timing, Timing::Untimed);
        let current = if untimed && clock.is_null() {
            0
        } else {
            let black = clock["black_player_id"]
                .as_u64()
                .ok_or("Missing black player")?;
            let white = clock["white_player_id"]
                .as_u64()
                .ok_or("Missing white player")?;
            match clock["current_player"].as_u64() {
                Some(id) if id == black && id != white => 1,
                Some(id) if id == white && id != black => 2,
                _ => return Err("Unknown player on clock".into()),
            }
        };
        let last_move = match clock.get("last_move") {
            None if untimed => server_ms,
            _ => clock["last_move"]
                .as_i64()
                .ok_or("Missing clock timestamp")?,
        };
        let banks = [
            Bank::from_wire(&clock["black_time"], timing)?,
            Bank::from_wire(&clock["white_time"], timing)?,
        ];
        let compact = speed == Some(Speed::Correspondence)
            || (speed.is_none()
                && banks
                    .iter()
                    .any(|b| b.main_ms.max(b.block_ms) >= DAY * 1000));
        Ok(Self {
            banks,
            current,
            timing,
            speed,
            compact,
            pause: Pause::from_wire(clock, game, server_ms)?,
            start: clock["start_mode"] == true,
            expiration: clock["expiration"].as_i64(),
            last_move,
            server_ms,
            mono_ms,
        })
    }

    /// Replace the snapshot without re-reading terms or gamedata pause metadata.
    ///
    /// # Errors
    /// Invalid clock data leaves the previous snapshot unchanged.
    pub fn refresh(&mut self, clock: &Value, server_ms: i64, mono_ms: u64) -> Result<(), String> {
        *self = Self::from_snapshot(
            clock,
            self.timing,
            self.speed,
            &Value::Null,
            server_ms,
            mono_ms,
        )?;
        Ok(())
    }

    #[must_use]
    pub fn system(&self) -> ClockSystem {
        match self.timing {
            Timing::Byoyomi { .. } => ClockSystem::Byoyomi,
            Timing::Fischer { .. } => ClockSystem::Fischer,
            Timing::Simple { .. } => ClockSystem::Simple,
            Timing::Absolute { .. } => ClockSystem::Absolute,
            Timing::Canadian { .. } => ClockSystem::Canadian,
            Timing::Untimed => ClockSystem::Untimed,
        }
    }

    /// Starting terms, independent of the current banks and overtime counters.
    #[must_use]
    pub fn terms(&self) -> impl fmt::Display + '_ {
        &self.timing
    }

    pub fn correct(&mut self, server_ms: i64, mono_ms: u64) {
        self.server_ms = server_ms;
        self.mono_ms = mono_ms;
    }

    fn now(&self, mono_ms: u64) -> i64 {
        self.server_ms
            .saturating_add_unsigned(mono_ms.saturating_sub(self.mono_ms))
    }

    fn elapsed(&self, now: i64) -> u64 {
        self.pause
            .as_ref()
            .map_or(now, |p| p.since)
            .saturating_sub(self.last_move)
            .max(0)
            .cast_unsigned()
    }

    /// Side to move, including during pauses. Zero only for an absent untimed clock.
    #[must_use]
    pub fn turn(&self) -> u8 {
        self.current
    }

    #[must_use]
    pub fn pause_reasons(&self) -> &[PauseReason] {
        self.pause.as_ref().map_or(&[], |p| &p.reasons)
    }

    #[must_use]
    pub fn starting(&self) -> bool {
        self.start
    }

    /// Side whose thinking time is running, not permission to play.
    #[must_use]
    pub fn active(&self) -> u8 {
        if self.pause.is_some() || self.start || matches!(self.timing, Timing::Untimed) {
            0
        } else {
            self.current
        }
    }

    /// # Panics
    /// With a current player, `color` must be 1 (Black) or 2 (White).
    #[must_use]
    pub fn project(&self, color: u8, mono_ms: u64) -> Projection {
        if self.current == 0 {
            return Projection::default();
        }
        let bank = self.banks[usize::from(color - 1)];
        if color != self.current {
            return bank.after(0, self.timing);
        }
        let now = self.now(mono_ms);
        if self.start {
            if let Some(deadline) = self.expiration {
                let end = self.pause.as_ref().map_or(now, |p| p.since);
                let left = deadline.saturating_sub(end).max(0).cast_unsigned();
                return Projection {
                    left_ms: Some(left),
                    total_ms: Some(left),
                    periods: bank.periods,
                    moves_left: bank.moves_left,
                    overtime: false,
                };
            }
            return bank.after(0, self.timing);
        }
        bank.after(self.elapsed(now), self.timing)
    }

    /// Project a turn switch until the next authoritative clock snapshot.
    pub fn played(&mut self, next_color: u8, mono_ms: u64) {
        let now = self.now(mono_ms);
        if !self.start && self.current != 0 {
            let elapsed = self.elapsed(now);
            self.banks[usize::from(self.current - 1)].played(elapsed, self.timing);
        }
        self.current = next_color;
        self.last_move = now;
        self.start = false;
    }

    /// # Panics
    /// As with [`Self::project`], `color` must identify Black or White
    /// when there is a current player.
    #[must_use]
    pub fn display(&self, color: u8, mono_ms: u64) -> Display {
        let face = self.project(color, mono_ms);
        Display {
            text: match face.left_ms {
                Some(ms) => Digits::new(ms, self.compact).text(),
                None => "Untimed".into(),
            },
            periods: face.periods,
            moves_left: face.moves_left,
            overtime: face.overtime,
        }
    }

    /// Delay to the next change of digits, overtime state, or period count.
    #[must_use]
    pub fn next_ms(&self, mono_ms: u64) -> Option<u64> {
        if self.pause.is_some() || (self.start && self.expiration.is_none()) || self.current == 0 {
            return None;
        }
        let face = self.project(self.current, mono_ms);
        let ms = face.left_ms?;
        let delay = match ms {
            // OGS rounds the last millisecond to zero before changing periods.
            1 if !self.start
                && (face.periods > 0
                    || (!face.overtime
                        && matches!(
                            self.timing,
                            Timing::Byoyomi { .. } | Timing::Canadian { .. }
                        ))) =>
            {
                1
            }
            0 | 1 => return None,
            _ => ms - Digits::new(ms, self.compact).next_seconds() * 1000 - 1,
        };
        let lead = if self.start {
            0
        } else {
            self.last_move
                .saturating_sub(self.now(mono_ms))
                .max(0)
                .cast_unsigned()
        };
        Some(lead.saturating_add(delay))
    }
}

// Formatting and the timer must use the same buckets. At exactly one day
// switch to minute ticks next; at one hour switch to seconds next.
enum Digits {
    Days(u64),  // rounded hours
    Hours(u64), // rounded minutes
    Seconds(u64),
}

impl Digits {
    fn new(ms: u64, compact: bool) -> Self {
        // OGS Clock.prettyTime uses ceil((ms - 1) / 1000).
        let seconds = ms.saturating_sub(1).div_ceil(1000);
        if compact && seconds > DAY - MINUTE {
            Self::Days(seconds.div_ceil(HOUR))
        } else if compact && seconds >= HOUR {
            Self::Hours(seconds.div_ceil(MINUTE))
        } else {
            Self::Seconds(seconds)
        }
    }

    fn text(&self) -> String {
        match *self {
            Self::Days(h) => format!("{}d {:02}h", h / 24, h % 24),
            Self::Hours(m) => format!("{}h {:02}m", m / 60, m % 60),
            Self::Seconds(s) if s >= HOUR => {
                format!("{:02}:{:02}:{:02}", s / HOUR, s / MINUTE % 60, s % 60)
            }
            Self::Seconds(s) => format!("{:02}:{:02}", s / MINUTE, s % 60),
        }
    }

    fn next_seconds(&self) -> u64 {
        match *self {
            Self::Days(24) => DAY - MINUTE,
            Self::Days(h) => (h - 1) * HOUR,
            Self::Hours(60) => HOUR - 1,
            Self::Hours(m) => (m - 1) * MINUTE,
            Self::Seconds(s) => s - 1,
        }
    }
}
