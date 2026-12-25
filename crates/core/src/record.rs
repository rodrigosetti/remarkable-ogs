//! Finished Go records. Review edits never change the played line or its result.

mod review;
mod sgf;

pub use review::{ReviewCursor, ReviewError};

use crate::{BoardSize, Rules};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Black,
    White,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub color: Color,
    /// Row-major from the upper left, as in `BoardSize::point`. `None` is a pass.
    pub point: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub name: String,
    pub rank: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Offline,
    Remote,
    Ogs { game_id: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GameResult {
    Points { winner: Color, margin: f64 },
    Resignation { winner: Color },
    Timeout { winner: Color },
    Draw,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metadata {
    pub black: Player,
    pub white: Player,
    /// Single played date in YYYY-MM-DD form.
    pub played_date: String,
    pub source: Source,
    /// Engine level or playing profile, never a player rank or connection string.
    pub engine_settings: Option<String>,
    pub size: BoardSize,
    pub rules: Rules,
    pub komi: f64,
    /// Zero for an even game. Handicap stones, if already placed, go in `Setup`.
    pub handicap: u16,
    pub result: GameResult,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub black: BTreeSet<usize>,
    pub white: BTreeSet<usize>,
    pub to_play: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Circle,
    Cross,
    Selected,
    Square,
    Triangle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Annotation {
    pub comment: Option<String>,
    pub marks: BTreeMap<usize, Mark>,
    pub labels: BTreeMap<usize, String>,
}

/// Identifies a position within one in-memory record, not a persistent SGF ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(usize);

#[derive(Clone, Debug)]
pub struct Node {
    played_next: Option<NodeId>,
    review_children: Vec<NodeId>,
    movement: Option<Move>,
    annotation: Annotation,
}

impl Node {
    fn new(movement: Option<Move>, annotation: Annotation) -> Self {
        Self {
            played_next: None,
            review_children: Vec::new(),
            movement,
            annotation,
        }
    }

    #[must_use]
    pub fn movement(&self) -> Option<Move> {
        self.movement
    }

    #[must_use]
    pub fn annotation(&self) -> &Annotation {
        &self.annotation
    }

    #[must_use]
    pub fn played_next(&self) -> Option<NodeId> {
        self.played_next
    }

    #[must_use]
    pub fn review_children(&self) -> &[NodeId] {
        &self.review_children
    }
}

#[derive(Clone, Debug)]
pub struct GameRecord {
    metadata: Metadata,
    setup: Setup,
    nodes: Vec<Node>,
    played_end: NodeId,
    played_len: usize,
}

impl GameRecord {
    pub const ROOT: NodeId = NodeId(0);

    /// Construct a finished game from explicit moves, without replaying Go rules.
    ///
    /// # Errors
    /// Rejects unsupported terms, invalid setup and off-board moves.
    pub fn new(
        metadata: Metadata,
        setup: Setup,
        played: impl IntoIterator<Item = Move>,
    ) -> Result<Self, RecordError> {
        let mut record = Self::with_root(metadata, setup, Annotation::default())?;
        for movement in played {
            record.validate_move(movement)?;
            record.push_played(movement, Annotation::default());
        }
        Ok(record)
    }

    fn with_root(metadata: Metadata, setup: Setup, root: Annotation) -> Result<Self, RecordError> {
        sgf::validate_metadata(&metadata)?;
        for &point in setup.black.iter().chain(&setup.white) {
            validate_point(metadata.size, point)?;
        }
        if !setup.black.is_disjoint(&setup.white) {
            return Err(RecordError::Invalid("Overlapping setup stones"));
        }
        Ok(Self {
            metadata,
            setup,
            nodes: vec![Node::new(None, root)],
            played_end: Self::ROOT,
            played_len: 0,
        })
    }

    /// Read a single UTF-8 Goban FF[4] Go tree.
    ///
    /// # Errors
    /// Rejects malformed SGF and records outside the Goban format.
    pub fn from_sgf(bytes: &[u8]) -> Result<Self, RecordError> {
        sgf::read(bytes)
    }

    /// Write a single UTF-8 FF[4] Go tree. `XGOBANPL` records the number of
    /// played moves along the first variation, including when play ends at the root.
    ///
    /// # Errors
    /// Rejects off-board annotation points and NUL in annotations.
    pub fn to_sgf(&self) -> Result<String, RecordError> {
        sgf::write(self)
    }

    #[must_use]
    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    #[must_use]
    pub fn into_metadata(self) -> Metadata {
        self.metadata
    }

    #[must_use]
    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    #[must_use]
    pub fn played_len(&self) -> usize {
        self.played_len
    }

    #[must_use]
    pub fn played_end(&self) -> NodeId {
        self.played_end
    }

    pub fn played_moves(&self) -> impl Iterator<Item = Move> + '_ {
        std::iter::successors(self.nodes[0].played_next, |id| self.nodes[id.0].played_next)
            .filter_map(|id| self.nodes[id.0].movement)
    }

    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0)
    }

    pub fn annotation_mut(&mut self, id: NodeId) -> Option<&mut Annotation> {
        self.nodes.get_mut(id.0).map(|node| &mut node.annotation)
    }

    /// Append a review child after existing siblings. To extend a review line,
    /// use its last node as the parent.
    ///
    /// # Errors
    /// Rejects unknown parent IDs and off-board moves.
    pub fn add_review_move(
        &mut self,
        parent: NodeId,
        movement: Move,
    ) -> Result<NodeId, RecordError> {
        self.validate_move(movement)?;
        if self.node(parent).is_none() {
            return Err(RecordError::Invalid("Unknown review parent"));
        }
        Ok(self.push_review(parent, movement, Annotation::default()))
    }

    fn validate_move(&self, movement: Move) -> Result<(), RecordError> {
        movement
            .point
            .map_or(Ok(()), |point| validate_point(self.metadata.size, point))
    }

    fn push_played(&mut self, movement: Move, annotation: Annotation) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes[self.played_end.0].played_next = Some(id);
        self.nodes.push(Node::new(Some(movement), annotation));
        self.played_end = id;
        self.played_len += 1;
        id
    }

    fn push_review(&mut self, parent: NodeId, movement: Move, annotation: Annotation) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes[parent.0].review_children.push(id);
        self.nodes.push(Node::new(Some(movement), annotation));
        id
    }
}

impl PartialEq for GameRecord {
    fn eq(&self, other: &Self) -> bool {
        if self.metadata != other.metadata
            || self.setup != other.setup
            || self.nodes.len() != other.nodes.len()
        {
            return false;
        }
        // Edits allocate IDs in insertion order; SGF reads allocate in traversal order.
        let mut pending = vec![(Self::ROOT, Self::ROOT)];
        while let Some((left, right)) = pending.pop() {
            let (left, right) = (&self.nodes[left.0], &other.nodes[right.0]);
            if left.movement != right.movement
                || left.annotation != right.annotation
                || left.review_children.len() != right.review_children.len()
                || left.played_next.is_some() != right.played_next.is_some()
            {
                return false;
            }
            pending.extend(
                left.review_children
                    .iter()
                    .copied()
                    .zip(right.review_children.iter().copied()),
            );
            pending.extend(left.played_next.zip(right.played_next));
        }
        true
    }
}

fn validate_point(size: BoardSize, point: usize) -> Result<(), RecordError> {
    if point >= size.area() {
        return Err(RecordError::Invalid("Point is outside the board"));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordError {
    Invalid(&'static str),
    Syntax { offset: usize },
    Property(String),
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => f.write_str(message),
            Self::Syntax { offset } => write!(f, "Invalid SGF syntax at byte {offset}"),
            Self::Property(name) => write!(
                f,
                "Missing, duplicate, invalid or unsupported SGF property: {name}"
            ),
        }
    }
}

impl std::error::Error for RecordError {}
