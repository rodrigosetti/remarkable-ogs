use super::{Color, GameRecord, Move, Node, NodeId};
use crate::Board;
use std::{borrow::Cow, fmt};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewError {
    pub node: NodeId,
    pub reason: String,
}

impl fmt::Display for ReviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Invalid review position at {:?}: {}",
            self.node, self.reason
        )
    }
}

impl std::error::Error for ReviewError {}

/// An independent board and selected line through a finished record.
///
/// Node IDs refer to the record, including the root at move zero.
/// Walking backward keeps the selected line; it does not select a new variation.
#[derive(Debug)]
pub struct ReviewCursor<'a> {
    record: Cow<'a, GameRecord>,
    board: Board,
    line: Vec<NodeId>,
    // Index of the first divergence, i.e. the last node shared with play.
    played_fork: Option<usize>,
}

impl<'a> ReviewCursor<'a> {
    /// Open at the setup position on the played line, not an analysis continuation.
    ///
    /// # Errors
    /// Rejects unsupported handicap or illegal moves anywhere in the tree.
    pub fn new(record: &'a GameRecord) -> Result<Self, ReviewError> {
        Self::open(Cow::Borrowed(record))
    }

    /// Keep a loaded record alive for the lifetime of the review session.
    ///
    /// # Errors
    /// Rejects the same records as [`Self::new`].
    pub fn from_owned(record: GameRecord) -> Result<Self, ReviewError> {
        Self::open(Cow::Owned(record))
    }

    fn open(record: Cow<'a, GameRecord>) -> Result<Self, ReviewError> {
        let handicap = u8::try_from(record.metadata().handicap).map_err(|_| ReviewError {
            node: GameRecord::ROOT,
            reason: "Unsupported handicap".into(),
        })?;
        let board = initial_board(&record, handicap);
        validate(&record, board.clone())?;

        let mut cursor = Self {
            line: Vec::with_capacity(record.played_len() + 1),
            record,
            board,
            played_fork: None,
        };
        cursor.extend_line(GameRecord::ROOT, Node::played_next);
        Ok(cursor)
    }

    #[must_use]
    pub fn metadata(&self) -> &super::Metadata {
        self.record.metadata()
    }

    #[must_use]
    pub fn position(&self) -> &Board {
        &self.board
    }

    #[must_use]
    pub fn to_play(&self) -> Color {
        self.board.player_color()
    }

    #[must_use]
    pub fn move_number(&self) -> usize {
        self.board.history().len()
    }

    #[must_use]
    pub fn line_total(&self) -> usize {
        self.line.len() - 1
    }

    #[must_use]
    pub fn current_node(&self) -> NodeId {
        self.line[self.move_number()]
    }

    /// `None` at setup; a pass is a colored move with no point.
    #[must_use]
    pub fn last_move(&self) -> Option<Move> {
        node(&self.record, self.current_node()).movement()
    }

    /// The child Next will visit, including after stepping back over a fork.
    #[must_use]
    pub fn selected_continuation(&self) -> Option<NodeId> {
        self.line.get(self.move_number() + 1).copied()
    }

    /// The played child (when present), then the saved review children in order.
    /// Children at the played endpoint are choices, not implicit next moves.
    pub fn continuations(&self) -> impl Iterator<Item = NodeId> + '_ {
        children(node(&self.record, self.current_node()))
    }

    #[must_use]
    pub fn record(&self) -> &GameRecord {
        &self.record
    }

    /// True even when stepping back along the shared prefix of a selected variation.
    #[must_use]
    pub fn variation_selected(&self) -> bool {
        self.played_fork.is_some()
    }

    /// Follow matching children, then publish only the new suffix. The selected
    /// line and position change only on success. A fully known line needs no write.
    ///
    /// # Errors
    /// Leaves the cursor and record unchanged on illegal play or failed publication.
    pub fn save_variation(
        &mut self,
        points: &[Option<usize>],
        publish: impl FnOnce(&GameRecord) -> Result<(), String>,
    ) -> Result<(), String> {
        if points.is_empty() {
            return Ok(());
        }
        let start = self.move_number();
        let mut parent = self.current_node();
        if let Err(error) = self.board.replay(points) {
            self.seek(start);
            return Err(error);
        }

        let mut fork = self.played_fork.filter(|&ply| ply < start);
        let mut path = Vec::with_capacity(points.len());
        let mut attachment = None;
        for movement in self.board.record_line().1.skip(start) {
            let current = node(&self.record, parent);
            let existing =
                children(current).find(|&id| node(&self.record, id).movement() == Some(movement));
            if existing.is_none() || existing != current.played_next() {
                fork.get_or_insert(start + path.len());
            }
            path.push(parent);
            parent = existing.unwrap_or_else(|| {
                attachment.get_or_insert((parent, self.record.nodes.len()));
                self.record
                    .to_mut()
                    .push_review(parent, movement, super::Annotation::default())
            });
        }
        // A linear trial adds exactly one edge to the previously saved tree.
        if let Some((base, count)) = attachment
            && let Err(error) = publish(&self.record)
        {
            let record = self.record.to_mut();
            record.nodes[base.0].review_children.pop();
            record.nodes.truncate(count);
            self.seek(start);
            return Err(error);
        }

        self.played_fork = fork;
        self.line.truncate(start);
        self.line.extend(path);
        if fork.is_some() {
            self.extend_line(parent, |n| n.review_children().first().copied());
        } else {
            self.extend_line(parent, Node::played_next);
        }
        Ok(())
    }

    /// Select and enter a child of the current node. An explicitly selected
    /// review child follows first children to the next leaf by default.
    /// Returns false without changing the cursor if the ID is not a choice here.
    pub fn select_continuation(&mut self, child: NodeId) -> bool {
        let current = node(&self.record, self.current_node());
        let ply = self.move_number();
        let follow: fn(&Node) -> Option<NodeId> = if current.played_next() == Some(child) {
            self.played_fork = None;
            Node::played_next
        } else if current.review_children().contains(&child) {
            self.played_fork = Some(self.played_fork.map_or(ply, |fork| fork.min(ply)));
            |n| n.review_children().first().copied()
        } else {
            return false;
        };
        self.line.truncate(ply + 1);
        self.extend_line(child, follow);
        self.step_forward();
        true
    }

    /// Restore the played line at the fork where the current line diverged.
    /// On the played line this does nothing.
    pub fn return_to_played(&mut self) {
        if let Some(fork) = self.played_fork.take() {
            let node = self.line[fork];
            self.line.truncate(fork);
            self.extend_line(node, Node::played_next);
            self.seek(fork);
        }
    }

    pub fn start(&mut self) {
        self.seek(0);
    }

    pub fn step_back(&mut self) {
        self.seek(self.move_number().saturating_sub(1));
    }

    pub fn step_forward(&mut self) {
        self.seek(self.move_number() + 1);
    }

    pub fn back_ten(&mut self) {
        self.seek(self.move_number().saturating_sub(10));
    }

    pub fn forward_ten(&mut self) {
        self.seek(self.move_number().saturating_add(10));
    }

    pub fn end(&mut self) {
        self.seek(self.line_total());
    }

    /// Go to a move on the selected line, clamping to its endpoint.
    ///
    /// # Panics
    /// Panics if the board cannot replay a move that passed validation at construction.
    pub fn seek(&mut self, move_number: usize) {
        let target = move_number.min(self.line_total());
        if target < self.move_number() {
            // Replaying only the ancestor path restores captures and repetition
            // history without retaining a full Board (and history) per move.
            self.board = initial_board(&self.record, self.board.handicap());
        }
        for &id in &self.line[1..][self.move_number()..target] {
            apply(&self.record, &mut self.board, id).expect("review tree was validated");
        }
    }

    fn extend_line(&mut self, start: NodeId, next: impl Fn(&Node) -> Option<NodeId>) {
        self.line.extend(std::iter::successors(Some(start), |&id| {
            next(node(&self.record, id))
        }));
    }
}

fn initial_board(record: &GameRecord, handicap: u8) -> Board {
    let metadata = record.metadata();
    Board::from_record_setup(metadata.size, metadata.rules, handicap, record.setup())
}

fn node(record: &GameRecord, id: NodeId) -> &Node {
    record.node(id).expect("node ID from record tree")
}

fn children(node: &Node) -> impl Iterator<Item = NodeId> + '_ {
    node.played_next()
        .into_iter()
        .chain(node.review_children().iter().copied())
}

fn apply(record: &GameRecord, board: &mut Board, id: NodeId) -> Result<(), ReviewError> {
    let movement = node(record, id).movement().expect("non-root has a move");
    let reason = if movement.color == board.player_color() {
        match board.replay(&[movement.point]) {
            Ok(()) => return Ok(()),
            Err(reason) => reason,
        }
    } else {
        "Move color does not match the player to move".into()
    };
    Err(ReviewError { node: id, reason })
}

fn validate(record: &GameRecord, initial: Board) -> Result<(), ReviewError> {
    let mut pending = vec![(initial, children(node(record, GameRecord::ROOT)).peekable())];
    while let Some((mut board, mut choices)) = pending.pop() {
        while let Some(id) = choices.next() {
            // Only a fork needs a saved board. Each sibling starts with the
            // parent's captures, ko and repetition history, not its sibling's.
            if choices.peek().is_some() {
                pending.push((board.clone(), choices));
            }
            apply(record, &mut board, id)?;
            choices = children(node(record, id)).peekable();
        }
    }
    Ok(())
}
