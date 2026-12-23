use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rules {
    Japanese,
    Chinese,
    Aga,
    Unsupported,
}

impl From<&str> for Rules {
    fn from(name: &str) -> Self {
        match name {
            "japanese" => Self::Japanese,
            "chinese" => Self::Chinese,
            "aga" => Self::Aga,
            _ => Self::Unsupported,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Live,
    Correspondence,
    Unsupported,
}

impl From<&str> for Speed {
    fn from(name: &str) -> Self {
        match name {
            "live" => Self::Live,
            "correspondence" => Self::Correspondence,
            _ => Self::Unsupported,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ClockSystem {
    Byoyomi,
    Fischer,
    Simple,
    Absolute,
    Canadian,
    #[serde(rename = "none")]
    Untimed,
    Unsupported,
}

impl From<&str> for ClockSystem {
    fn from(name: &str) -> Self {
        match name {
            "byoyomi" => Self::Byoyomi,
            "fischer" => Self::Fischer,
            "simple" => Self::Simple,
            "absolute" => Self::Absolute,
            "canadian" => Self::Canadian,
            "none" => Self::Untimed,
            _ => Self::Unsupported,
        }
    }
}

impl ClockSystem {
    #[must_use]
    pub fn supports(self, speed: Speed) -> bool {
        match speed {
            Speed::Live => matches!(self, Self::Byoyomi | Self::Fischer),
            Speed::Correspondence => self != Self::Unsupported,
            Speed::Unsupported => false,
        }
    }
}

/// Discovery may be sparse. Keep explicit terms (including unknown names)
/// separate from estimates so a later patch cannot downgrade explicit speed.
#[derive(Clone, Copy, Debug, Default)]
pub struct GameTerms {
    pub rules: Option<Rules>,
    pub explicit_speed: Option<Speed>,
    pub system: Option<ClockSystem>,
    pub time_per_move: Option<f64>,
}

impl GameTerms {
    #[must_use]
    pub fn discovery(
        rules: Option<&str>,
        tc: &Value,
        speed: Option<&str>,
        time_per_move: Option<f64>,
    ) -> Self {
        Self {
            rules: rules.map(Rules::from),
            explicit_speed: tc["speed"].as_str().or(speed).map(Speed::from),
            system: tc["system"].as_str().map(ClockSystem::from),
            time_per_move,
        }
    }

    #[must_use]
    pub fn speed(self) -> Option<Speed> {
        self.explicit_speed.or_else(|| {
            self.time_per_move.map(|seconds| {
                if seconds == 0. || seconds > 3600. {
                    Speed::Correspondence
                } else if seconds >= 10. {
                    Speed::Live
                } else {
                    Speed::Unsupported
                }
            })
        })
    }

    pub fn fill(&mut self, older: Self) {
        self.rules = self.rules.or(older.rules);
        self.explicit_speed = self.explicit_speed.or(older.explicit_speed);
        self.system = self.system.or(older.system);
        self.time_per_move = self.time_per_move.or(older.time_per_move);
    }
}

/// Only compare evidence from the same payload. An empty proposal is real;
/// a missing one says nothing about whether the player agreed.
#[must_use]
pub fn score_accepted(
    accepted_stones: Option<&str>,
    removed: Option<&str>,
    accepted: Option<bool>,
) -> Option<bool> {
    accepted_stones
        .zip(removed)
        .map(|(stones, proposal)| stones == proposal)
        .or(accepted)
}
