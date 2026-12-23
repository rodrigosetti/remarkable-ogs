use std::time::{Duration, SystemTime};

use serde::Serialize;
use serde_json::Value;
use tokio::time::Instant;

use crate::Failure;

const PONG_TIMEOUT: Duration = Duration::from_secs(5);
const IDLE_INTERVAL: Duration = Duration::from_secs(10);
const GAME_INTERVAL: Duration = Duration::from_secs(5);

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

#[derive(Clone, Copy)]
pub(super) struct Stamp {
    at: Instant,
    wall_ms: i64,
}

impl Stamp {
    pub fn now() -> Self {
        Self {
            at: Instant::now(),
            wall_ms: millis(
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default(),
            ),
        }
    }
}

#[derive(Serialize)]
pub(super) struct Ping {
    client: i64,
    latency: i64,
    drift: i64,
}

pub(super) struct Heartbeat {
    sent: Stamp,
    waiting: bool,
    pub latency: i64,
    drift: i64,
}

impl Heartbeat {
    pub fn new() -> Self {
        Self {
            sent: Stamp::now(),
            waiting: false,
            latency: 0,
            drift: 0,
        }
    }

    pub fn ping(&mut self, now: Stamp) -> Ping {
        self.sent = now;
        self.waiting = true;
        Ping {
            client: now.wall_ms,
            latency: self.latency,
            drift: self.drift,
        }
    }

    pub fn deadline(&self, playing: bool) -> Instant {
        self.sent.at
            + if self.waiting {
                PONG_TIMEOUT
            } else if playing {
                GAME_INTERVAL
            } else {
                IDLE_INTERVAL
            }
    }

    // On macOS the monotonic clock may stop during sleep. Check both clocks
    // before any queued input or network frame can act on the old connection.
    pub fn check(&self, now: Stamp) -> Result<(), Failure> {
        let elapsed = now.at - self.sent.at;
        let wall = now.wall_ms - self.sent.wall_ms;
        if elapsed >= IDLE_INTERVAL + PONG_TIMEOUT
            || (self.waiting && elapsed >= PONG_TIMEOUT)
            || wall.abs_diff(millis(elapsed)) > 1500
        {
            Err(Failure::Network)
        } else {
            Ok(())
        }
    }

    pub fn pong(&mut self, data: &Value, now: Stamp) -> Option<i64> {
        if !self.waiting || data["client"].as_i64()? != self.sent.wall_ms {
            return None;
        }
        let latency = millis(now.at - self.sent.at);
        // GobanSocket measures round trip, not one-way latency. Server time
        // at receipt is the server's ping timestamp plus half the round trip.
        let server_ms = data["server"].as_i64()?.checked_add(latency / 2)?;
        self.drift = now.wall_ms.checked_sub(server_ms)?;
        self.latency = latency;
        self.waiting = false;
        Some(server_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pong_must_match_once_and_next_ping_reports_client_minus_server() {
        let mut beat = Heartbeat::new();
        let start = Stamp {
            at: Instant::now(),
            wall_ms: 50_000,
        };
        beat.ping(start);
        let reply = Stamp {
            at: start.at + Duration::from_millis(100),
            wall_ms: 50_100,
        };
        let pong = json!({"client": 50_000, "server": 49_900});
        assert_eq!(
            beat.pong(&json!({"client": 49_999, "server": 49_900}), reply),
            None
        );
        assert_eq!(beat.pong(&pong, reply), Some(49_950));
        assert_eq!(beat.pong(&pong, reply), None);
        let next = beat.ping(reply);
        assert_eq!((next.latency, next.drift), (100, 150));
    }

    #[test]
    fn missing_pong_and_sleep_invalidate_even_if_monotonic_time_stops() {
        let mut beat = Heartbeat::new();
        let start = Stamp::now();
        beat.ping(start);
        assert!(
            beat.check(Stamp {
                at: start.at + PONG_TIMEOUT,
                wall_ms: start.wall_ms + 5000
            })
            .is_err()
        );
        beat.pong(
            &json!({"client":start.wall_ms,"server":start.wall_ms}),
            start,
        );
        assert!(
            beat.check(Stamp {
                at: start.at,
                wall_ms: start.wall_ms + 60_000
            })
            .is_err()
        );
        assert!(
            beat.check(Stamp {
                at: start.at + Duration::from_secs(60),
                wall_ms: start.wall_ms + 60_000
            })
            .is_err()
        );
    }
}
