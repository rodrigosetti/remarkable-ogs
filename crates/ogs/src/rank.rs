use serde::{Deserialize, Deserializer};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default)]
pub enum PlayerRank {
    #[default]
    Missing,
    Unavailable,
    Known(u8, char),
}

impl PlayerRank {
    #[must_use]
    pub fn from_player(player: &Value) -> Self {
        Self::deserialize(player).unwrap_or_default()
    }

    // A sparse update can borrow a known rank; a provisional rank cannot.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        match self {
            Self::Missing => other,
            _ => self,
        }
    }

    #[must_use]
    pub fn label(self) -> Option<String> {
        match self {
            Self::Known(number, kind) => Some(format!("{number}{kind}")),
            _ => None,
        }
    }
}

fn rank_floor(value: f64) -> Option<u8> {
    if !(0.0..57.0).contains(&value) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "No TryFrom<f64> for u8; truncation floors the checked nonnegative OGS rank"
    )]
    Some(value as u8)
}

impl<'de> Deserialize<'de> for PlayerRank {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // User config uses `ranking`/`professional`; game data uses `rank`/`pro`.
        // Rank metadata must not make an otherwise valid player unreadable.
        #[derive(Deserialize)]
        struct Fields {
            ranking: Option<Value>,
            rank: Option<Value>,
            professional: Option<Value>,
            pro: Option<Value>,
            ratings: Option<Value>,
        }
        let fields = Fields::deserialize(d)?;
        let rank = fields
            .ranking
            .as_ref()
            .and_then(Value::as_f64)
            .or_else(|| fields.rank.as_ref().and_then(Value::as_f64));
        let pro =
            fields.pro == Some(Value::Bool(true)) || fields.professional == Some(Value::Bool(true));
        if let Some(rank) = rank.filter(|n| pro || *n > 900.0) {
            let number = rank - if rank > 900.0 { 1036.0 } else { 36.0 };
            return Ok(match rank_floor(number) {
                Some(n @ 1..=9) if number.fract() == 0.0 => Self::Known(n, 'p'),
                _ => Self::Unavailable,
            });
        }
        let overall = fields
            .ratings
            .as_ref()
            .and_then(|ratings| ratings.get("overall"));
        // Match OGS rank_utils: prefer overall rating and omit provisional ranks.
        if overall
            .and_then(|r| r["deviation"].as_f64())
            .is_some_and(|d| d >= 160.0)
        {
            return Ok(Self::Unavailable);
        }
        let rank = overall
            .and_then(|r| r["rating"].as_f64())
            .filter(|&r| r > 0.0)
            .map(|rating| (rating.clamp(100.0, 6000.0) / 525.0).ln() * 23.15)
            .or(rank);
        let Some(rank) = rank else {
            return Ok(Self::Missing);
        };
        Ok(match rank_floor(rank) {
            Some(n @ 0..=29) => Self::Known(30 - n, 'k'),
            Some(n) => Self::Known(n - 29, 'd'),
            None => Self::Unavailable,
        })
    }
}
