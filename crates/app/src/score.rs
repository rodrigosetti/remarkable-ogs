use goban_core::record::{Color, GameResult};
use goban_core::{Board, Rules};
use serde::Serialize;
use serde_json::Value;
use std::{cmp::Ordering, collections::BTreeSet};

pub struct Scoring {
    pub japanese: bool,
    pub komi: f64,
    pub handicap: u64,
}

#[derive(Serialize)]
pub struct Score {
    pub rows: [Row; 2],
    pub japanese: bool,
    pub official: bool,
    // 0 = unmarked, 1/2 = Black/White square, 3 = dead stone.
    markers: Vec<u8>,
}

#[derive(Serialize)]
pub struct Row {
    territory: Option<u64>,
    // Stones for area scoring, prisoners for Japanese territory scoring.
    added: Option<u64>,
    komi: f64,
    handicap: u64,
    pub total: f64,
}

impl Scoring {
    pub fn from_game(data: &Value, rules: Rules) -> Result<Self, String> {
        let japanese = rules == Rules::Japanese;
        let handicap = data["handicap"].as_u64().unwrap_or(0);
        let handicap = if japanese || data["score_handicap"] == false {
            0
        } else if data["aga_handicap_scoring"]
            .as_bool()
            .unwrap_or(rules == Rules::Aga)
        {
            handicap.saturating_sub(1)
        } else {
            handicap
        };
        Ok(Self {
            japanese,
            handicap,
            komi: data["komi"].as_f64().ok_or("Missing komi")?,
        })
    }

    pub fn count(
        &self,
        board: &Board,
        removed: &BTreeSet<usize>,
        server: &Value,
    ) -> Result<Score, String> {
        let count = board.count(removed)?;
        let sides = [&server["black"], &server["white"]];
        let official = sides.iter().all(|s| s["total"].is_number());
        let row = |i: usize| -> Result<Row, String> {
            let side = sides[i];
            let komi = side["komi"]
                .as_f64()
                .unwrap_or(if i == 1 { self.komi } else { 0.0 });
            let handicap =
                side["handicap"]
                    .as_u64()
                    .unwrap_or(if i == 1 { self.handicap } else { 0 });
            let territory = count.territory[i] as u64;
            let (key, added) = if self.japanese {
                ("prisoners", count.prisoners[i] as u64)
            } else {
                ("stones", count.stones[i] as u64)
            };
            let points = territory
                .checked_add(added)
                .and_then(|n| n.checked_add(handicap))
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("Score out of range")?;
            let local = f64::from(points) + komi;
            let total = side["total"].as_f64().unwrap_or(local);
            // A totals-only result can differ from the preview (e.g. seki).
            // Only an exact match permits filling in the local components.
            let agrees = total.partial_cmp(&local) == Some(Ordering::Equal);
            Ok(Row {
                territory: side["territory"].as_u64().or(agrees.then_some(territory)),
                added: side[key].as_u64().or(agrees.then_some(added)),
                komi,
                handicap,
                total,
            })
        };
        let rows = [row(0)?, row(1)?];
        let mut markers = count.owners;
        if let [Some(black), Some(white)] = sides.map(|s| s["scoring_positions"].as_str())
            && let (Ok(black), Ok(white)) = (
                board.size().decode_points(black),
                board.size().decode_points(white),
            )
        {
            // Area scoring positions can include the living stones themselves.
            markers.fill(0);
            for (color, positions) in [(1, black), (2, white)] {
                // Some older OGS maps include excluded points alongside the
                // living stones even though the side earned no territory.
                if sides[usize::from(color - 1)]["territory"] == 0 {
                    continue;
                }
                for p in positions {
                    if board.cells()[p] == 0 {
                        markers[p] = color;
                    }
                }
            }
        } else if official && rows.iter().any(|row| row.territory.is_none()) {
            markers.fill(0);
        }
        for &p in removed {
            // Legacy OGS proposals can include empty points, even ones
            // assigned in scoring_positions. Only a stone can be dead.
            if board.cells()[p] != 0 {
                markers[p] = 3;
            }
        }
        Ok(Score {
            rows,
            japanese: self.japanese,
            official,
            markers,
        })
    }
}

impl Score {
    pub fn outcome(&self) -> GameResult {
        let margin = self.rows[0].total - self.rows[1].total;
        if margin == 0.0 {
            return GameResult::Draw;
        }
        GameResult::Points {
            winner: if margin > 0.0 {
                Color::Black
            } else {
                Color::White
            },
            margin: margin.abs(),
        }
    }

    pub fn result(outcome: GameResult) -> String {
        let GameResult::Points { winner, margin } = outcome else {
            return "Draw".into();
        };
        let winner = if winner == Color::Black {
            "Black"
        } else {
            "White"
        };
        let unit = if margin.total_cmp(&1.0).is_eq() {
            "point"
        } else {
            "points"
        };
        format!("{winner} wins · {margin} {unit}")
    }
}
