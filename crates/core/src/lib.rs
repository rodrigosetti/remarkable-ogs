mod board;
mod clock;
mod metadata;
pub mod record;

pub use board::{Board, BoardSize};
pub use clock::{Clock, Display, PauseReason, Projection, duration};
pub use metadata::{ClockSystem, GameTerms, Rules, Speed, score_accepted};
