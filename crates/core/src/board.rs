use serde_json::Value;
use std::collections::HashSet;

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

// Two bits per point keep the full superko history exact. Chinese rules
// key on stones alone (turn 0); AGA also compares the next player.
type Position = [u64; AREA.div_ceil(32)];
const SUPERKO: &str = "Superko: that move repeats an earlier position";

#[derive(Debug, Clone)]
struct Positions {
    current: Position,
    seen: HashSet<(Position, u8)>,
    situational: bool,
}

impl Positions {
    fn new(cells: &[u8; AREA], turn: u8, situational: bool) -> Self {
        let mut current = [0; AREA.div_ceil(32)];
        for (p, &stone) in cells.iter().enumerate() {
            current[p / 32] |= u64::from(stone) << (2 * (p % 32));
        }
        let mut positions = Self {
            current,
            seen: HashSet::new(),
            situational,
        };
        positions.seen.insert(positions.key(current, turn));
        positions
    }

    fn key(&self, stones: Position, turn: u8) -> (Position, u8) {
        (stones, if self.situational { turn } else { 0 })
    }

    fn next(&self, p: usize, color: u8, captures: &[usize]) -> Position {
        let mut next = self.current;
        next[p / 32] |= u64::from(color) << (2 * (p % 32));
        for &q in captures {
            next[q / 32] &= !(3 << (2 * (q % 32)));
        }
        next
    }
}

pub struct Count {
    pub territory: [usize; 2],
    pub stones: [usize; 2],
    pub prisoners: [usize; 2],
    /// Empty intersections only: 0 neutral, 1 Black, 2 White.
    pub owners: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Board {
    cells: [u8; AREA],
    turn: u8,
    ko: Option<usize>,
    positions: Option<Positions>,
    handicap_left: u8,
    history: Vec<Option<usize>>,
    last_moves: [usize; 2],
    prisoners: [usize; 2],
}

impl Board {
    fn empty(turn: u8, handicap_left: u8) -> Self {
        Self {
            cells: [0; AREA],
            turn,
            ko: None,
            positions: None,
            handicap_left,
            history: Vec::new(),
            prisoners: [0; 2],
            last_moves: [0; 2],
        }
    }

    pub fn chinese() -> Self {
        Self::area_game(false)
    }

    pub fn aga() -> Self {
        Self::area_game(true)
    }

    fn area_game(situational: bool) -> Self {
        let mut board = Self::empty(BLACK, 0);
        board.positions = Some(Positions::new(&board.cells, BLACK, situational));
        board
    }

    /// Count after virtual removal. A dead stone is a prisoner and its
    /// intersection can score, but its cross takes priority over a square.
    pub fn count(&self, marks: &std::collections::BTreeSet<usize>) -> Count {
        let mut count = Count {
            territory: [0; 2],
            stones: [0; 2],
            prisoners: self.prisoners,
            owners: vec![0; AREA],
        };
        let mut cells = self.cells;
        for &p in marks {
            if cells[p] != 0 {
                count.prisoners[usize::from(2 - cells[p])] += 1;
            }
            cells[p] = 0;
        }
        let mut region = Groups::new();
        for (p, &color) in cells.iter().enumerate() {
            if color != 0 {
                count.stones[usize::from(color - 1)] += 1;
            } else if !region.seen[p] {
                region.len = 0;
                region.push(p);
                let mut borders = 0;
                let mut cursor = 0;
                while cursor < region.len {
                    let q = region.queue[cursor];
                    cursor += 1;
                    for n in neighbors(q) {
                        borders |= cells[n];
                        if cells[n] == 0 && !region.seen[n] {
                            region.push(n);
                        }
                    }
                }
                if matches!(borders, BLACK | WHITE) {
                    for &q in region.stones() {
                        if self.cells[q] == 0 {
                            if marks.contains(&q) {
                                continue;
                            }
                            count.owners[q] = borders;
                        }
                        count.territory[usize::from(borders - 1)] += 1;
                    }
                }
            }
        }
        count
    }

    pub fn from_data(data: &Value) -> Result<Self, String> {
        if data["width"] != SIZE || data["height"] != SIZE {
            return Err("Only 19×19 games are supported".into());
        }
        let rules = data["rules"].as_str().unwrap_or("unspecified");
        if !matches!(rules, "japanese" | "chinese" | "aga") {
            return Err(format!(
                "Unsupported rules: {rules}. Choose Japanese, Chinese or AGA"
            ));
        }
        if data["allow_self_capture"] == true {
            return Err("Games allowing self-capture are not supported".into());
        }
        if data["allow_ko"] == true {
            return Err("Games allowing immediate ko recapture are not supported".into());
        }
        if rules == "chinese" {
            if data["allow_superko"] == true
                || data
                    .get("superko_algorithm")
                    .is_some_and(|v| v != "csk" && v != "psk")
            {
                return Err("Chinese rules require positional superko".into());
            }
        } else if rules == "aga" {
            if data["allow_superko"] == true
                || data.get("superko_algorithm").is_some_and(|v| v != "ssk")
            {
                return Err("AGA rules require situational superko".into());
            }
        } else if data["allow_superko"] == false {
            return Err("Japanese rules require simple ko".into());
        }
        if data["rengo"] == true {
            return Err("Team games are not supported".into());
        }
        let handicap = match data.get("handicap") {
            Some(v) => v.as_u64().filter(|&h| h <= 9).ok_or("Invalid handicap")? as u8,
            None => 0,
        };
        let free = data["free_handicap_placement"]
            .as_bool()
            .unwrap_or(rules == "chinese");
        let fixed = handicap >= 2 && !free;
        let turn = match data.get("initial_player").map(Value::as_str) {
            Some(Some("white")) => WHITE,
            Some(Some("black")) => BLACK,
            None if fixed => WHITE,
            None => BLACK,
            _ => return Err("Invalid initial player".into()),
        };
        let mut board = Self::empty(turn, if free { handicap } else { 0 });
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
        if rules != "japanese" {
            board.positions = Some(Positions::new(&board.cells, board.turn, rules == "aga"));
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
    /// One-based, or zero if this color has not played (setup stones don't count).
    pub fn last_move_number(&self, color: u8) -> usize {
        self.last_moves[usize::from(color - 1)]
    }

    pub fn replay(&mut self, moves: &[Option<usize>]) -> Result<(), String> {
        self.history.reserve(moves.len());
        for &point in moves {
            self.apply(point, |_, _| {})?;
        }
        Ok(())
    }

    pub fn group(&self, index: usize) -> Vec<usize> {
        if index >= AREA || self.cells[index] == 0 {
            return Vec::new();
        }
        let mut groups = Groups::new();
        groups.scan(&self.cells, index, AREA);
        groups.stones().to_vec()
    }

    pub fn handicap_left(&self) -> u8 {
        self.handicap_left
    }

    fn next_turn(&self) -> u8 {
        if self.handicap_left > 1 {
            self.turn
        } else {
            3 - self.turn
        }
    }

    pub fn check(&self, point: Option<usize>) -> Result<(), String> {
        let mut captures = Groups::new();
        self.inspect(point, &mut captures)?;
        if let (Some(p), Some(positions)) = (point, &self.positions) {
            let next = positions.next(p, self.turn, captures.stones());
            let key = positions.key(next, self.next_turn());
            if positions.seen.contains(&key) {
                return Err(SUPERKO.into());
            }
        }
        Ok(())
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
        let ko = self.inspect(point, &mut captures)?;
        let next_turn = self.next_turn();
        if let Some(p) = point {
            if let Some(positions) = &mut self.positions {
                let next = positions.next(p, self.turn, captures.stones());
                if !positions.seen.insert(positions.key(next, next_turn)) {
                    return Err(SUPERKO.into());
                }
                positions.current = next;
            }
            self.cells[p] = self.turn;
            changed(p, self.turn);
            self.prisoners[usize::from(self.turn - 1)] += captures.len;
            for &stone in captures.stones() {
                self.cells[stone] = 0;
                changed(stone, 0);
            }
        } else if let Some(positions) = &mut self.positions
            && positions.situational
        {
            // Passes are always legal, but the resulting turn counts for later plays.
            positions.seen.insert((positions.current, next_turn));
        }
        self.ko = ko;
        self.history.push(point);
        self.last_moves[usize::from(self.turn - 1)] = self.history.len();
        self.handicap_left = self.handicap_left.saturating_sub(1);
        self.turn = next_turn;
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
