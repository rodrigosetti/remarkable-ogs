use serde_json::Value;

const SIZE: usize = 19;
const AREA: usize = SIZE * SIZE;
const BLACK: u8 = 1;
const WHITE: u8 = 2;
const BAD_POINT: &str = "Invalid 19×19 move coordinate";

/// OGS wire coordinates are x then y, from the upper left, including 'i'.
pub fn encode(point: Option<usize>) -> String {
    let Some(p) = point else { return "..".into() };
    assert!(p < AREA, "{BAD_POINT}");
    let mut text = String::with_capacity(2);
    text.push((b'a' + (p % SIZE) as u8) as char);
    text.push((b'a' + (p / SIZE) as u8) as char);
    text
}

pub fn decode(s: &str) -> Result<Option<usize>, String> {
    decode_pair(s.as_bytes())
}

fn decode_pair(pair: &[u8]) -> Result<Option<usize>, String> {
    match pair {
        b".." => Ok(None),
        [x @ b'a'..=b's', y @ b'a'..=b's'] => {
            Ok(Some(usize::from(y - b'a') * SIZE + usize::from(x - b'a')))
        }
        _ => Err(BAD_POINT.into()),
    }
}

/// Packed moves may have a time delta, color slot and extra metadata after x,y.
pub fn unpack(mv: &Value) -> Result<Option<usize>, String> {
    let (x, y) = match mv {
        Value::String(s) => return decode(s),
        Value::Array(_) if mv[4]["edited"] != true => (&mv[0], &mv[1]),
        Value::Object(_) if mv["edited"] != true => (&mv["x"], &mv["y"]),
        _ => return Err("Unsupported OGS move format".into()),
    };
    match (x.as_i64(), y.as_i64()) {
        (Some(-1), Some(-1)) => Ok(None),
        (Some(x @ 0..=18), Some(y @ 0..=18)) => Ok(Some(y as usize * SIZE + x as usize)),
        _ => Err(BAD_POINT.into()),
    }
}

fn pairs(
    text: &str,
    mut visit: impl FnMut(Option<usize>) -> Result<(), String>,
) -> Result<(), String> {
    for pair in text.as_bytes().chunks(2) {
        visit(decode_pair(pair)?)?;
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Board {
    cells: [u8; AREA],
    turn: u8,
    ko: Option<usize>,
    handicap_left: u8,
    history: Vec<Option<usize>>,
}

impl Board {
    pub fn from_data(data: &Value) -> Result<Self, String> {
        if data["width"] != SIZE || data["height"] != SIZE {
            return Err("Only 19×19 games are supported".into());
        }
        if data["rules"] != "japanese"
            || data["allow_self_capture"] == true
            || data["allow_ko"] == true
            || data["allow_superko"] == false
        {
            return Err("Only Japanese rules with simple ko and no suicide are supported".into());
        }
        if data["rengo"] == true {
            return Err("Team games are not supported".into());
        }
        let handicap = match data.get("handicap") {
            Some(v) => v.as_u64().filter(|&h| h <= 9).ok_or("Invalid handicap")? as u8,
            None => 0,
        };
        let free = data["free_handicap_placement"] == true;
        let fixed = handicap >= 2 && !free;
        let turn = match data.get("initial_player").map(Value::as_str) {
            Some(Some("white")) => WHITE,
            Some(Some("black")) => BLACK,
            None if fixed => WHITE,
            None => BLACK,
            _ => return Err("Invalid initial player".into()),
        };
        let mut board = Self {
            cells: [0; AREA],
            turn,
            ko: None,
            handicap_left: if free { handicap } else { 0 },
            history: Vec::new(),
        };
        if let Some(state) = data.get("initial_state") {
            let state = state.as_object().ok_or("Invalid initial position")?;
            for (name, color) in [("black", BLACK), ("white", WHITE)] {
                if let Some(stones) = state.get(name) {
                    pairs(stones.as_str().ok_or("Invalid initial stones")?, |point| {
                        let p = point.ok_or("Pass in initial position")?;
                        if board.cells[p] != 0 {
                            return Err("Overlapping initial stones".into());
                        }
                        board.cells[p] = color;
                        Ok(())
                    })?;
                }
            }
        } else if fixed {
            // OGS places the third stone at lower right. Odd counts from five
            // add the center to the preceding even layout.
            let stars = [
                (15, 3),
                (3, 15),
                (15, 15),
                (3, 3),
                (3, 9),
                (15, 9),
                (9, 3),
                (9, 15),
            ];
            let center = matches!(handicap, 5 | 7 | 9);
            for (x, y) in stars
                .into_iter()
                .take(handicap as usize - usize::from(center))
            {
                board.cells[y * SIZE + x] = BLACK;
            }
            if center {
                board.cells[9 * SIZE + 9] = BLACK;
            }
            board.turn = WHITE;
        }

        match data.get("moves") {
            Some(Value::Array(moves)) => {
                board.history.reserve(moves.len());
                for mv in moves {
                    board.apply(unpack(mv)?, |_, _| {})?;
                }
            }
            Some(Value::String(s)) => {
                board.history.reserve(s.len() / 2);
                pairs(s, |point| board.apply(point, |_, _| {}))?;
            }
            None => (),
            _ => return Err("Invalid move history".into()),
        }
        Ok(board)
    }

    pub fn cells(&self) -> &[u8] {
        &self.cells
    }
    pub fn turn(&self) -> u8 {
        self.turn
    }
    pub fn history(&self) -> &[Option<usize>] {
        &self.history
    }

    pub fn group(&self, index: usize) -> Vec<usize> {
        if index >= AREA || self.cells[index] == 0 {
            return Vec::new();
        }
        let mut groups = Groups::new();
        groups.scan(&self.cells, index, AREA);
        groups.stones().to_vec()
    }

    pub fn check(&self, point: Option<usize>) -> Result<(), String> {
        self.inspect(point, &mut Groups::new()).map(|_| ())
    }

    pub fn play(&mut self, point: Option<usize>) -> Result<Vec<(usize, u8)>, String> {
        let mut changes = Vec::new();
        self.apply(point, |p, color| changes.push((p, color)))?;
        Ok(changes)
    }

    fn apply(
        &mut self,
        point: Option<usize>,
        mut changed: impl FnMut(usize, u8),
    ) -> Result<(), String> {
        let mut captures = Groups::new();
        self.ko = self.inspect(point, &mut captures)?;
        if let Some(p) = point {
            self.cells[p] = self.turn;
            changed(p, self.turn);
            for &stone in captures.stones() {
                self.cells[stone] = 0;
                changed(stone, 0);
            }
        }
        self.history.push(point);
        self.handicap_left = self.handicap_left.saturating_sub(1);
        if self.handicap_left == 0 {
            self.turn = 3 - self.turn;
        }
        Ok(())
    }

    /// Determine all captures and the next forbidden recapture before mutating anything.
    fn inspect(&self, point: Option<usize>, groups: &mut Groups) -> Result<Option<usize>, String> {
        let Some(p) = point else {
            return if self.handicap_left > 0 {
                Err("Place all handicap stones before passing".into())
            } else {
                Ok(None)
            };
        };
        if p >= AREA {
            return Err(BAD_POINT.into());
        }
        if self.cells[p] != 0 {
            return Err("That intersection is occupied".into());
        }
        if self.ko == Some(p) {
            return Err("Ko: immediate recapture is not allowed".into());
        }

        let mut has_liberty = false;
        let mut surrounded = true;
        for n in neighbors(p) {
            let color = self.cells[n];
            if color == 0 {
                has_liberty = true;
                surrounded = false;
            } else if !groups.seen[n] {
                let start = groups.len;
                let alive = groups.scan(&self.cells, n, p);
                if color == self.turn {
                    surrounded = false;
                    has_liberty |= alive;
                }
                // Keep only captured chains, but never scan a chain twice.
                if alive || color == self.turn {
                    groups.len = start;
                }
            }
        }
        if !has_liberty && groups.len == 0 {
            return Err("Suicide is not allowed".into());
        }
        // Only a lone stone whose sole liberty is the captured point can be
        // recaptured to restore the previous position. Snapback remains legal.
        Ok(if surrounded && groups.len == 1 {
            Some(groups.queue[0])
        } else {
            None
        })
    }
}

fn neighbors(p: usize) -> impl Iterator<Item = usize> {
    let x = p % SIZE;
    [
        (x > 0).then(|| p - 1),
        (x + 1 < SIZE).then_some(p + 1),
        p.checked_sub(SIZE),
        (p + SIZE < AREA).then_some(p + SIZE),
    ]
    .into_iter()
    .flatten()
}

/// Bounded flood-fill scratch space, also used to retain the captured chains.
struct Groups {
    seen: [bool; AREA],
    queue: [usize; AREA],
    len: usize,
}

impl Groups {
    fn new() -> Self {
        Self {
            seen: [false; AREA],
            queue: [0; AREA],
            len: 0,
        }
    }
    fn stones(&self) -> &[usize] {
        &self.queue[..self.len]
    }

    fn push(&mut self, point: usize) {
        self.seen[point] = true;
        self.queue[self.len] = point;
        self.len += 1;
    }

    fn scan(&mut self, cells: &[u8], start: usize, blocked: usize) -> bool {
        let mut cursor = self.len;
        self.push(start);
        let mut alive = false;
        while cursor < self.len {
            for n in neighbors(self.queue[cursor]) {
                if cells[n] == 0 {
                    alive |= n != blocked;
                } else if !self.seen[n] && cells[n] == cells[start] {
                    self.push(n);
                }
            }
            cursor += 1;
        }
        alive
    }
}
