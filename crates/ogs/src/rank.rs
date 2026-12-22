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
    pub fn from_player(player: &Value) -> Self {
        Self::deserialize(player).unwrap_or_default()
    }

    // A sparse update can borrow a known rank; a provisional rank cannot.
    pub fn or(self, other: Self) -> Self {
        match self {
            Self::Missing => other,
            _ => self,
        }
    }

    pub fn label(self) -> Option<String> {
        match self {
            Self::Known(number, kind) => Some(format!("{number}{kind}")),
            _ => None,
        }
    }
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
            return Ok(if (1.0..=9.0).contains(&number) && number.fract() == 0.0 {
                Self::Known(number as u8, 'p')
            } else {
                Self::Unavailable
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
        Ok(match rank.map(f64::floor) {
            Some(n) if (0.0..30.0).contains(&n) => Self::Known(30 - n as u8, 'k'),
            Some(n) if (30.0..=56.0).contains(&n) => Self::Known(n as u8 - 29, 'd'),
            Some(_) => Self::Unavailable,
            None => Self::Missing,
        })
    }
}
