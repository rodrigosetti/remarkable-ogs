use crate::{
    Rules,
    record::{Color, Move, Setup},
};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};

const BLACK: u8 = 1;
const WHITE: u8 = 2;
const BAD_POINT: &str = "Invalid move coordinate";
const BAD_SIZE: &str = "Only 9×9, 13×13 and 19×19 games are supported";
const MAX_AREA: usize = BoardSize::Nineteen.area();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoardSize {
    Nine = 9,
    Thirteen = 13,
    #[default]
    Nineteen = 19,
}

fn unsigned(value: &Value) -> Option<usize> {
    usize::try_from(value.as_u64()?).ok()
}

impl BoardSize {
    /// # Errors
    /// Returns an error unless `side` is 9, 13 or 19.
    pub fn new(side: usize) -> Result<Self, String> {
        match side {
            9 => Ok(Self::Nine),
            13 => Ok(Self::Thirteen),
            19 => Ok(Self::Nineteen),
            _ => Err(BAD_SIZE.into()),
        }
    }

    /// # Errors
    /// Returns an error for a non-square board or unsupported side length.
    pub fn from_dimensions(width: usize, height: usize) -> Result<Self, String> {
        if width != height {
            return Err(BAD_SIZE.into());
        }
        Self::new(width)
    }

    #[must_use]
    pub const fn side(self) -> usize {
        self as usize
    }

    #[must_use]
    pub const fn area(self) -> usize {
        self.side() * self.side()
    }

    /// Row-major from the upper left. Check both axes before flattening.
    ///
    /// # Errors
    /// Returns an error if either coordinate is outside the board.
    pub fn point(self, x: usize, y: usize) -> Result<usize, String> {
        if x >= self.side() || y >= self.side() {
            return Err(BAD_POINT.into());
        }
        Ok(y * self.side() + x)
    }

    fn neighbors(self, p: usize) -> impl Iterator<Item = usize> {
        let n = self.side();
        let x = p % n;
        [
            (x > 0).then(|| p - 1),
            (x + 1 < n).then_some(p + 1),
            p.checked_sub(n),
            (p + n < self.area()).then_some(p + n),
        ]
        .into_iter()
        .flatten()
    }

    /// OGS wire coordinates are x then y, including 'i'.
    ///
    /// # Errors
    /// Returns an error for an off-board point. `None` encodes a pass.
    pub fn encode(self, point: Option<usize>) -> Result<String, String> {
        match point {
            None => Ok("..".into()),
            Some(p) => self.encode_points([p]),
        }
    }

    /// Concatenate OGS coordinates in the given order.
    ///
    /// # Errors
    /// Returns an error if any point is outside the board.
    pub fn encode_points(self, points: impl IntoIterator<Item = usize>) -> Result<String, String> {
        const AXIS: &[u8; BoardSize::Nineteen.side()] = b"abcdefghijklmnopqrs";
        let points = points.into_iter();
        let mut text = String::with_capacity(2 * points.size_hint().0.min(self.area()));
        for p in points {
            if p >= self.area() {
                return Err(BAD_POINT.into());
            }
            text.push(char::from(AXIS[p % self.side()]));
            text.push(char::from(AXIS[p / self.side()]));
        }
        Ok(text)
    }

    /// Decode one OGS coordinate or `..` for a pass.
    ///
    /// # Errors
    /// Returns an error for a malformed or off-board coordinate.
    pub fn decode(self, s: &str) -> Result<Option<usize>, String> {
        self.decode_pair(s.as_bytes())
    }

    fn decode_pair(self, pair: &[u8]) -> Result<Option<usize>, String> {
        match pair {
            b".." => Ok(None),
            [x @ b'a'..=b'z', y @ b'a'..=b'z'] => self
                .point(usize::from(x - b'a'), usize::from(y - b'a'))
                .map(Some),
            _ => Err(BAD_POINT.into()),
        }
    }

    /// Packed moves may have a time delta, color slot and extra metadata after x,y.
    ///
    /// # Errors
    /// Rejects edited moves, unsupported formats and invalid coordinates.
    pub fn unpack(self, mv: &Value) -> Result<Option<usize>, String> {
        let (x, y) = match mv {
            Value::String(s) => return self.decode(s),
            Value::Array(_) if mv[4]["edited"] != true => (&mv[0], &mv[1]),
            Value::Object(_) if mv["edited"] != true => (&mv["x"], &mv["y"]),
            _ => return Err("Unsupported OGS move format".into()),
        };
        if x == -1 && y == -1 {
            return Ok(None);
        }
        self.point(unsigned(x).ok_or(BAD_POINT)?, unsigned(y).ok_or(BAD_POINT)?)
            .map(Some)
    }

    fn pairs(self, text: &str) -> impl Iterator<Item = Result<Option<usize>, String>> {
        text.as_bytes()
            .chunks(2)
            .map(move |pair| self.decode_pair(pair))
    }

    /// Decode the marked intersections in an OGS score proposal.
    ///
    /// # Errors
    /// Rejects passes and malformed or off-board coordinates.
    pub fn decode_points(self, text: &str) -> Result<BTreeSet<usize>, String> {
        self.pairs(text)
            .map(|p| p?.ok_or_else(|| "Pass in score proposal".into()))
            .collect()
    }
}

// Two bits per point keep the full superko history exact. Chinese rules
// key on stones alone (turn 0); AGA also compares the next player.
// Unused bits stay zero for the lifetime of a game.
type Position = [u64; MAX_AREA.div_ceil(32)];
const SUPERKO: &str = "Superko: that move repeats an earlier position";

#[derive(Debug, Clone)]
struct Positions {
    current: Position,
    seen: HashSet<(Position, u8)>,
    rules: Rules,
}

impl Positions {
    fn new(cells: &[u8], turn: u8, rules: Rules) -> Self {
        let mut current = [0; MAX_AREA.div_ceil(32)];
        for (p, &stone) in cells.iter().enumerate() {
            current[p / 32] |= u64::from(stone) << (2 * (p % 32));
        }
        let mut positions = Self {
            current,
            seen: HashSet::new(),
            rules,
        };
        positions.seen.insert(positions.key(current, turn));
        positions
    }

    fn key(&self, stones: Position, turn: u8) -> (Position, u8) {
        (stones, if self.rules == Rules::Aga { turn } else { 0 })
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
    size: BoardSize,
    cells: Box<[u8]>,
    turn: u8,
    ko: Option<usize>,
    positions: Option<Positions>,
    handicap: u8,
    handicap_left: u8,
    setup: Setup,
    setup_moves: usize,
    history: Vec<Option<usize>>,
    last_moves: [usize; 2],
    prisoners: [usize; 2],
}

impl Board {
    fn empty(size: BoardSize, turn: u8, handicap_left: u8) -> Self {
        Self {
            size,
            cells: vec![0; size.area()].into_boxed_slice(),
            turn,
            ko: None,
            positions: None,
            handicap: 0,
            handicap_left,
            setup: Setup {
                black: BTreeSet::new(),
                white: BTreeSet::new(),
                to_play: Color::Black,
            },
            setup_moves: 0,
            history: Vec::new(),
            prisoners: [0; 2],
            last_moves: [0; 2],
        }
    }

    #[must_use]
    pub fn chinese(size: BoardSize) -> Self {
        Self::area_game(size, Rules::Chinese)
    }

    #[must_use]
    pub fn aga(size: BoardSize) -> Self {
        Self::area_game(size, Rules::Aga)
    }

    fn area_game(size: BoardSize, rules: Rules) -> Self {
        let mut board = Self::empty(size, BLACK, 0);
        board.positions = Some(Positions::new(&board.cells, BLACK, rules));
        board
    }

    #[must_use]
    pub fn rules(&self) -> Rules {
        self.positions.as_ref().map_or(Rules::Japanese, |p| p.rules)
    }

    /// Count after virtual removal. A dead stone is a prisoner and its
    /// intersection can score, but its cross takes priority over a square.
    ///
    /// # Errors
    /// Returns an error if any mark is outside the board.
    pub fn count(&self, marks: &BTreeSet<usize>) -> Result<Count, String> {
        if marks.last().is_some_and(|&p| p >= self.size.area()) {
            return Err(BAD_POINT.into());
        }
        let mut count = Count {
            territory: [0; 2],
            stones: [0; 2],
            prisoners: self.prisoners,
            owners: vec![0; self.size.area()],
        };
        let mut cells = Cow::Borrowed(self.cells());
        for &p in marks {
            if cells[p] != 0 {
                count.prisoners[usize::from(2 - cells[p])] += 1;
                cells.to_mut()[p] = 0;
            }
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
                    for n in self.size.neighbors(q) {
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
        Ok(count)
    }

    fn validate_rules(data: &Value) -> Result<Rules, String> {
        let name = data["rules"].as_str().unwrap_or("unspecified");
        let rules = Rules::from(name);
        if rules == Rules::Unsupported {
            return Err(format!(
                "Unsupported rules: {name}. Choose Japanese, Chinese or AGA"
            ));
        }
        if data["allow_self_capture"] == true {
            return Err("Games allowing self-capture are not supported".into());
        }
        if data["allow_ko"] == true {
            return Err("Games allowing immediate ko recapture are not supported".into());
        }
        if rules == Rules::Chinese {
            if data["allow_superko"] == true
                || data
                    .get("superko_algorithm")
                    .is_some_and(|v| v != "csk" && v != "psk")
            {
                return Err("Chinese rules require positional superko".into());
            }
        } else if rules == Rules::Aga {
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
        Ok(rules)
    }

    /// Reconstruct an OGS game from its setup stones and move history.
    ///
    /// # Errors
    /// Rejects unsupported board sizes, rules and team games, invalid setup
    /// data, and malformed or illegal moves.
    pub fn from_data(data: &Value) -> Result<Self, String> {
        let size = BoardSize::from_dimensions(
            unsigned(&data["width"]).ok_or(BAD_SIZE)?,
            unsigned(&data["height"]).ok_or(BAD_SIZE)?,
        )?;
        let rules = Self::validate_rules(data)?;
        let handicap = match data.get("handicap") {
            Some(v) => v
                .as_u64()
                .and_then(|h| u8::try_from(h).ok())
                .filter(|&h| h <= 9)
                .ok_or("Invalid handicap")?,
            None => 0,
        };
        let free = data["free_handicap_placement"]
            .as_bool()
            .unwrap_or(rules == Rules::Chinese);
        let fixed = handicap >= 2 && !free;
        let turn = match data.get("initial_player").map(Value::as_str) {
            Some(Some("white")) => WHITE,
            None if fixed => WHITE,
            Some(Some("black")) | None => BLACK,
            _ => return Err("Invalid initial player".into()),
        };
        let mut board = Self::empty(size, turn, if free { handicap } else { 0 });
        board.handicap = handicap;
        if let Some(state) = data.get("initial_state") {
            let state = state.as_object().ok_or("Invalid initial position")?;
            for (name, color) in [("black", BLACK), ("white", WHITE)] {
                if let Some(stones) = state.get(name) {
                    for point in size.pairs(stones.as_str().ok_or("Invalid initial stones")?) {
                        let p = point?.ok_or("Pass in initial position")?;
                        if board.cells[p] != 0 {
                            return Err("Overlapping initial stones".into());
                        }
                        board.setup_stone(p, color);
                    }
                }
            }
        } else if fixed {
            // OGS places the third stone at lower right. Odd counts from five
            // add the center to the preceding even layout.
            let low = if size == BoardSize::Nine { 2 } else { 3 };
            let high = size.side() - 1 - low;
            let mid = size.side() / 2;
            let stars = [
                (high, low),
                (low, high),
                (high, high),
                (low, low),
                (low, mid),
                (high, mid),
                (mid, low),
                (mid, high),
            ];
            let center = matches!(handicap, 5 | 7 | 9);
            for (x, y) in stars
                .into_iter()
                .take(usize::from(handicap) - usize::from(center))
            {
                board.setup_stone(size.point(x, y)?, BLACK);
            }
            if center {
                board.setup_stone(size.point(mid, mid)?, BLACK);
            }
            board.turn = WHITE;
        }
        // A resumed game can supply the completed handicap as initial stones.
        if free && handicap > 0 && board.setup.black.len() >= usize::from(handicap) {
            board.handicap_left = 0;
            if data.get("initial_player").is_none() {
                board.turn = WHITE;
            }
        }
        board.setup.to_play = board.player_color();
        if rules != Rules::Japanese {
            board.positions = Some(Positions::new(&board.cells, board.turn, rules));
        }

        match data.get("moves") {
            Some(Value::Array(moves)) => {
                board.history.reserve(moves.len());
                for mv in moves {
                    board.apply(size.unpack(mv)?, |_, _| {})?;
                }
            }
            Some(Value::String(s)) => {
                board.history.reserve(s.len() / 2);
                for point in size.pairs(s) {
                    board.apply(point?, |_, _| {})?;
                }
            }
            None => (),
            _ => return Err("Invalid move history".into()),
        }
        Ok(board)
    }

    pub(crate) fn from_record_setup(
        size: BoardSize,
        rules: Rules,
        handicap: u8,
        setup: &Setup,
    ) -> Self {
        let turn = match setup.to_play {
            Color::Black => BLACK,
            Color::White => WHITE,
        };
        let mut board = Self::empty(size, turn, 0);
        board.handicap = handicap;
        for (stones, color) in [(&setup.black, BLACK), (&setup.white, WHITE)] {
            for &point in stones {
                board.cells[point] = color;
            }
        }
        board.setup = setup.clone();
        if rules != Rules::Japanese {
            board.positions = Some(Positions::new(&board.cells, turn, rules));
        }
        board
    }

    pub(crate) fn player_color(&self) -> Color {
        if self.turn == WHITE {
            Color::White
        } else {
            Color::Black
        }
    }

    fn setup_stone(&mut self, p: usize, color: u8) {
        self.cells[p] = color;
        if color == BLACK {
            self.setup.black.insert(p);
        } else {
            self.setup.white.insert(p);
        }
    }

    #[must_use]
    pub fn handicap(&self) -> u8 {
        self.handicap
    }

    /// OGS numbers free placements as moves. SGF stores them once, in AB,
    /// and starts the played line with the player after placement.
    pub fn record_line(&self) -> (&Setup, impl Iterator<Item = Move> + '_) {
        let mut color = self.setup.to_play;
        let moves = self.history[self.setup_moves..].iter().map(move |&point| {
            let movement = Move { color, point };
            color = match color {
                Color::Black => Color::White,
                Color::White => Color::Black,
            };
            movement
        });
        (&self.setup, moves)
    }

    #[must_use]
    pub fn size(&self) -> BoardSize {
        self.size
    }

    #[must_use]
    pub fn cells(&self) -> &[u8] {
        &self.cells
    }

    #[must_use]
    pub fn turn(&self) -> u8 {
        self.turn
    }

    #[must_use]
    pub fn history(&self) -> &[Option<usize>] {
        &self.history
    }

    /// Row-major ASCII cells: empty/black/white (0/1/2), or last black/white (3/4).
    #[must_use]
    pub fn thumbnail(&self) -> String {
        let last = self.history.last().copied().flatten();
        let mut cells = String::with_capacity(self.cells.len());
        for (point, &color) in self.cells.iter().enumerate() {
            cells.push(char::from(b'0' + color + 2 * u8::from(last == Some(point))));
        }
        cells
    }

    /// One-based, or zero if this color has not played (setup stones don't count).
    ///
    /// # Panics
    /// Panics unless `color` is 1 (Black) or 2 (White).
    #[must_use]
    pub fn last_move_number(&self, color: u8) -> usize {
        self.last_moves[usize::from(color - 1)]
    }

    /// Apply moves in order, discarding the cell changes.
    ///
    /// # Errors
    /// Stops at the first illegal move, keeping all preceding moves.
    pub fn replay(&mut self, moves: &[Option<usize>]) -> Result<(), String> {
        self.history.reserve(moves.len());
        for &point in moves {
            self.apply(point, |_, _| {})?;
        }
        Ok(())
    }

    #[must_use]
    pub fn group(&self, index: usize) -> Vec<usize> {
        if index >= self.size.area() || self.cells[index] == 0 {
            return Vec::new();
        }
        let mut groups = Groups::new();
        groups.scan(self, index, self.size.area());
        groups.stones().to_vec()
    }

    #[must_use]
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

    /// Check a play or pass without modifying the board.
    ///
    /// # Errors
    /// Rejects off-board or occupied points, suicide, ko or superko
    /// violations, and passes during handicap placement.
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

    /// Apply a play or pass and return the changed cells and their new colors.
    ///
    /// # Errors
    /// Leaves the board unchanged if [`Self::check`] would reject the move.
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
            if self.handicap_left > 0 {
                self.setup_stone(p, self.turn);
                for &stone in captures.stones() {
                    self.setup.black.remove(&stone);
                    self.setup.white.remove(&stone);
                }
            } else {
                self.cells[p] = self.turn;
            }
            changed(p, self.turn);
            self.prisoners[usize::from(self.turn - 1)] += captures.len;
            for &stone in captures.stones() {
                self.cells[stone] = 0;
                changed(stone, 0);
            }
        } else if let Some(positions) = &mut self.positions
            && positions.rules == Rules::Aga
        {
            // Passes are always legal, but the resulting turn counts for later plays.
            positions.seen.insert((positions.current, next_turn));
        }
        self.ko = ko;
        self.history.push(point);
        self.last_moves[usize::from(self.turn - 1)] = self.history.len();
        self.turn = next_turn;
        if self.handicap_left > 0 {
            self.handicap_left -= 1;
            self.setup_moves += 1;
            self.setup.to_play = self.player_color();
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
        if p >= self.size.area() {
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
        for n in self.size.neighbors(p) {
            let color = self.cells[n];
            if color == 0 {
                has_liberty = true;
                surrounded = false;
            } else if !groups.seen[n] {
                let start = groups.len;
                let alive = groups.scan(self, n, p);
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

/// Bounded flood-fill scratch space, also used to retain the captured chains.
struct Groups {
    seen: [bool; MAX_AREA],
    queue: [usize; MAX_AREA],
    len: usize,
}

impl Groups {
    fn new() -> Self {
        Self {
            seen: [false; MAX_AREA],
            queue: [0; MAX_AREA],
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

    fn scan(&mut self, board: &Board, start: usize, blocked: usize) -> bool {
        let cells = board.cells();
        let mut cursor = self.len;
        self.push(start);
        let mut alive = false;
        while cursor < self.len {
            for n in board.size.neighbors(self.queue[cursor]) {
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
