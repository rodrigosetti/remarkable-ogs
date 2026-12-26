//! Device-local browsing. Keep the sorted summaries while a review is open;
//! only the selected record and the visible page cross their respective boundaries.
use super::{Intent, Session};
use crate::{game::RecordSave, gtp, settings::Settings};
use goban_app::library::{GameId, Library, Summary};
use goban_core::{
    Board,
    record::{Annotation, Color, GameResult, Mark, ReviewCursor, Source},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const PAGE_SIZE: usize = 8;
const LIST_ERROR: &str = "Could not read the Game Library. Try again.";
const OPEN_ERROR: &str = "Could not open this game. Try again or choose another game.";
const SAVE_ERROR: &str = "Could not save this game. Try again.";
const VARIATION_ERROR: &str = "Could not save variation. Try again or discard.";

impl Session {
    pub(super) fn result_save(&self) -> Option<RecordSave> {
        let game = self.current_game()?;
        (game.has_record() && self.record_source().is_some() && self.submitted().is_none())
            .then_some(game.record_save)
    }

    pub(super) fn save_game(&mut self) -> Result<(), String> {
        let id = match self.result_save() {
            Some(RecordSave::Unsaved) => None,
            Some(RecordSave::Retry(id)) => Some(id),
            _ => return Ok(()),
        };
        let record = self.finished_record().map_err(|_| SAVE_ERROR)?;
        let record = record.expect("saveable result");
        let id = id.unwrap_or_else(|| GameId::for_record(&record));
        let game = match &mut self.offline {
            Some(offline) => offline.game.as_mut(),
            None => self.game.as_mut(),
        }
        .expect("saveable board");
        game.record_save = RecordSave::Retry(id);
        let store = self.settings.library().ok_or(SAVE_ERROR)?;
        store.save(id, &record).map_err(|_| SAVE_ERROR)?;
        game.record_save = RecordSave::Saved(id);
        Ok(())
    }

    pub(super) fn review_saved_game(&mut self) -> Result<(), String> {
        let Some(RecordSave::Saved(id)) = self.result_save() else {
            return Ok(());
        };
        let mut browser = Browser::new(&self.settings)?;
        let review = Review::open(&browser.store, id)?;
        if let Some(index) = browser.games.iter().position(|game| game.id == id) {
            browser.set_page(index / PAGE_SIZE);
        }
        // Leave the finished board only after the saved file opened successfully.
        if self.offline.take().is_none() {
            self.leave();
        }
        self.library = Some(browser);
        self.review = Some(Box::new(review));
        Ok(())
    }
}

pub(super) struct Browser {
    store: Library,
    games: Vec<Summary>,
    page: usize,
    selection: Option<Selection>,
}

#[derive(Default)]
struct Selection {
    ids: BTreeSet<GameId>,
    confirmation: Option<String>,
}

impl Browser {
    pub fn new(settings: &Settings) -> Result<Self, String> {
        let store = settings.library().ok_or(LIST_ERROR)?;
        let games = store.list().map_err(|_| LIST_ERROR)?;
        Ok(Self {
            store,
            games,
            page: 0,
            selection: None,
        })
    }

    pub fn set_page(&mut self, page: usize) {
        self.page = page.min(self.games.len().saturating_sub(1) / PAGE_SIZE);
    }

    fn rows(&self) -> &[Summary] {
        let start = self.page * PAGE_SIZE;
        &self.games[start..self.games.len().min(start + PAGE_SIZE)]
    }

    pub fn selecting(&self) -> bool {
        self.selection.is_some()
    }

    pub fn confirming(&self) -> bool {
        self.selection
            .as_ref()
            .is_some_and(|selection| selection.confirmation.is_some())
    }

    pub fn select(&mut self) {
        if !self.games.is_empty() && !self.selecting() {
            self.selection = Some(Selection::default());
        }
    }

    pub fn cancel_selection(&mut self) {
        self.selection = None;
    }

    pub fn toggle(&mut self, id: &str) {
        let Ok(id) = id.parse::<GameId>() else { return };
        if self.rows().iter().any(|game| game.id == id)
            && let Some(selection) = &mut self.selection
            && !selection.ids.remove(&id)
        {
            selection.ids.insert(id);
        }
    }

    pub fn request_delete(&mut self) {
        let Some(selection) = &mut self.selection else {
            return;
        };
        selection.confirmation = match selection.ids.len() {
            0 => None,
            1 => self
                .games
                .iter()
                .find(|game| selection.ids.contains(&game.id))
                .map(|game| format!("Delete {} vs {}?", game.black.name, game.white.name)),
            count => Some(format!("Delete {count} saved games?")),
        };
    }

    pub fn cancel_delete(&mut self) {
        if let Some(selection) = &mut self.selection {
            selection.confirmation = None;
        }
    }

    pub fn confirm_delete(&mut self) -> String {
        let Some(mut selection) = self.selection.take() else {
            return String::new();
        };
        let count = selection.ids.len();
        selection.ids.retain(|&id| self.store.delete(id).is_ok());
        let deleted = selection.ids.len();
        let failed = count - deleted;
        let mut note = match (deleted, failed) {
            (1, 0) => "Deleted 1 saved game.".into(),
            (_, 0) => format!("Deleted {deleted} saved games."),
            (0, 1) => "Could not delete the selected game.".into(),
            (0, _) => format!("Could not delete any of the {failed} selected games."),
            (_, _) => {
                format!("Deleted {deleted} of {count} selected games. Could not delete {failed}.")
            }
        };
        if let Ok(games) = self.store.list() {
            self.games = games;
        } else {
            self.games.retain(|game| !selection.ids.contains(&game.id));
            note.push_str(" Could not refresh the library. Reopen it to retry.");
        }
        self.set_page(self.page);
        note
    }

    pub fn page(&self) -> Value {
        let rows = self.rows().iter().map(|game| {
            let source = match game.source {
                Source::Offline => "Offline",
                Source::Remote => "Remote engine",
                Source::Ogs { .. } => "OGS",
            };
            json!({"id":game.id.to_string(), "date":game.played_date, "source":source,
                "size":game.size.side(), "result":result_label(game.result),
                "black":game.black.name, "blackRank":game.black.rank,
                "white":game.white.name, "whiteRank":game.white.rank,
                "selected":self.selection.as_ref().is_some_and(|selection| selection.ids.contains(&game.id))})
        });
        let mut page = json!({"page":self.page, "pages":self.games.len().div_ceil(PAGE_SIZE),
            "count":self.games.len(), "selecting":self.selecting(),
            "selectedCount":self.selection.as_ref().map_or(0, |selection| selection.ids.len()),
            "confirmation":self.selection.as_ref().and_then(|selection| selection.confirmation.as_deref())});
        page["rows"] = Value::Array(rows.collect());
        page
    }

    pub fn open(&self, id: &str) -> Result<Review, String> {
        let id = id.parse().map_err(|_| OPEN_ERROR)?;
        if !self.rows().iter().any(|game| game.id == id) {
            return Err(OPEN_ERROR.into());
        }
        Review::open(&self.store, id)
    }
}

fn result_label(result: GameResult) -> String {
    let side = |color| if color == Color::Black { 'B' } else { 'W' };
    match result {
        GameResult::Points { winner, margin } => format!("{}+{margin}", side(winner)),
        GameResult::Resignation { winner } => format!("{}+R", side(winner)),
        GameResult::Timeout { winner } => format!("{}+T", side(winner)),
        GameResult::Draw => "Draw".into(),
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    First,
    BackTen,
    Previous,
    Next,
    ForwardTen,
    Last,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkTool {
    Triangle,
    Circle,
    Square,
    Cross,
    Erase,
}

impl MarkTool {
    fn mark(self) -> Option<Mark> {
        match self {
            Self::Triangle => Some(Mark::Triangle),
            Self::Circle => Some(Mark::Circle),
            Self::Square => Some(Mark::Square),
            Self::Cross => Some(Mark::Cross),
            Self::Erase => None,
        }
    }
}

const ANNOTATION_ERROR: &str = "Could not save annotations. Try again or cancel.";

pub(super) struct Review {
    id: GameId,
    cursor: ReviewCursor<'static>,
    trial: Option<Board>,
    annotation: Option<Annotation>,
    confirming_exit: bool,
}

impl Review {
    pub fn open(store: &Library, id: GameId) -> Result<Self, String> {
        let record = store.load(id).map_err(|_| OPEN_ERROR)?;
        let mut cursor = ReviewCursor::from_owned(record).map_err(|_| OPEN_ERROR)?;
        cursor.end();
        Ok(Self {
            id,
            cursor,
            trial: None,
            annotation: None,
            confirming_exit: false,
        })
    }

    // Only an explicit exit returns true. While trying moves, neither normal
    // navigation nor a stale live-board intent may move the branch point.
    pub fn handle(&mut self, intent: &Intent, library: &Browser) -> Result<bool, String> {
        if self.confirming_exit {
            match intent {
                Intent::KeepTrying => self.confirming_exit = false,
                Intent::DiscardAndExit => return Ok(true),
                _ => {}
            }
        } else if let Some(draft) = &mut self.annotation {
            match intent {
                Intent::AnnotationMark { point, tool }
                    if *point < self.cursor.metadata().size.area() =>
                {
                    if let Some(mark) = tool
                        .mark()
                        .filter(|mark| draft.marks.get(point) != Some(mark))
                    {
                        draft.marks.insert(*point, mark);
                    } else {
                        draft.marks.remove(point);
                    }
                }
                Intent::SaveAnnotation { comment } => {
                    draft.comment = (!comment.is_empty()).then(|| comment.clone());
                    let update = library
                        .store
                        .begin_update(self.id, self.cursor.record())
                        .map_err(|error| {
                            if error.kind() == std::io::ErrorKind::AlreadyExists {
                                "Game changed elsewhere. Cancel and reopen it before editing."
                            } else {
                                ANNOTATION_ERROR
                            }
                        })?;
                    self.cursor.save_annotation(draft, |record| {
                        update
                            .publish(record)
                            .map_err(|_| ANNOTATION_ERROR.to_owned())
                    })?;
                    self.annotation = None;
                }
                Intent::CancelAnnotation => self.annotation = None,
                _ => {}
            }
        } else if let Intent::TrialStone { point } = intent {
            self.follow_or_try(Some(*point))?;
        } else if matches!(intent, Intent::TrialPass) {
            self.follow_or_try(None)?;
        } else if let Some(board) = &mut self.trial {
            let moves = &board.history()[self.cursor.move_number()..];
            match intent {
                Intent::TrialBack if moves.len() == 1 => self.trial = None,
                Intent::TrialBack => {
                    let mut previous = self.cursor.position().clone();
                    previous.replay(&moves[..moves.len() - 1])?;
                    *board = previous;
                }
                Intent::SaveVariation => {
                    let update = library
                        .store
                        .begin_update(self.id, self.cursor.record())
                        .map_err(|error| {
                            if error.kind() == std::io::ErrorKind::AlreadyExists {
                                "Game changed elsewhere. Reopen it before saving new moves."
                            } else {
                                VARIATION_ERROR
                            }
                        })?;
                    self.cursor.save_variation(moves, |record| {
                        update
                            .publish(record)
                            .map_err(|_| VARIATION_ERROR.to_owned())
                    })?;
                    self.trial = None;
                }
                Intent::DiscardTrial => self.trial = None,
                Intent::BackToLibrary => self.confirming_exit = true,
                _ => {}
            }
        } else {
            match intent {
                Intent::Navigate { step } => self.navigate(*step),
                Intent::JumpToStone { point } => self.cursor.jump_to_stone(*point),
                Intent::MainLine => self.cursor.return_to_played(),
                Intent::Annotate => self.annotation = Some(self.cursor.annotation().clone()),
                Intent::BackToLibrary => return Ok(true),
                _ => {}
            }
        }
        Ok(false)
    }

    fn navigate(&mut self, step: Step) {
        match step {
            Step::First => self.cursor.start(),
            Step::BackTen => self.cursor.back_ten(),
            Step::Previous => self.cursor.step_back(),
            Step::Next => self.cursor.step_forward(),
            Step::ForwardTen => self.cursor.forward_ten(),
            Step::Last => self.cursor.end(),
        }
    }

    // Don't reveal ordinary next moves. At the recorded end even a single
    // continuation needs a marker because Next stops at the result.
    fn show_choices(&self) -> bool {
        let mut choices = self.cursor.continuations();
        choices.next().is_some()
            && (self.cursor.current_node() == self.cursor.record().played_end()
                || choices.next().is_some())
    }

    fn follow_or_try(&mut self, point: Option<usize>) -> Result<(), String> {
        if let Some(board) = &mut self.trial {
            return board.replay(&[point]);
        }
        if self.show_choices() {
            let record = self.cursor.record();
            let child = self
                .cursor
                .continuations()
                .find(|&id| record.node(id).unwrap().movement().unwrap().point == point);
            if let Some(child) = child {
                self.cursor.select_continuation(child);
                return Ok(());
            }
        }
        // Only enter the unsaved state once the first move succeeds.
        let mut board = self.cursor.position().clone();
        board.replay(&[point])?;
        self.trial = Some(board);
        Ok(())
    }

    fn choices(&self) -> Value {
        if self.trial.is_some() || !self.show_choices() {
            return Value::Array(Vec::new());
        }
        let cursor = &self.cursor;
        let record = cursor.record();
        let played = record.node(cursor.current_node()).unwrap().played_next();
        cursor
            .continuations()
            .map(|id| {
                let movement = record.node(id).unwrap().movement().unwrap();
                json!({"point":movement.point, "actual":Some(id) == played,
                   "selected":Some(id) == cursor.selected_continuation()})
            })
            .collect()
    }

    // Publish the destination and its labels together, never intermediate boards.
    pub fn present(&self, status: &mut Value) {
        let cursor = &self.cursor;
        let meta = cursor.metadata();
        let board = self.trial.as_ref().unwrap_or_else(|| cursor.position());
        let last = board.history().last().copied();
        status["size"] = json!(meta.size.side());
        status["moveNo"] = json!(board.history().len());
        status["turn"] = json!(board.turn());
        status["black"] = json!(meta.black.name);
        status["white"] = json!(meta.white.name);
        status["blackRank"] = json!(meta.black.rank);
        status["whiteRank"] = json!(meta.white.rank);
        status["result"] = json!(result_label(meta.result));
        let annotation = self.trial.is_none().then(|| {
            self.annotation
                .as_ref()
                .unwrap_or_else(|| cursor.annotation())
        });
        let marks = annotation
            .into_iter()
            .flat_map(|a| &a.marks)
            .map(|(point, mark)| {
                let name = match mark {
                    Mark::Triangle => "triangle",
                    Mark::Circle => "circle",
                    Mark::Square => "square",
                    Mark::Cross => "cross",
                    Mark::Selected => "selected",
                };
                (point.to_string(), Value::from(name))
            })
            .collect::<serde_json::Map<_, _>>();
        status["review"] = json!({"total":cursor.line_total(), "cells":board.cells(),
            "annotating":self.annotation.is_some(), "marks":marks,
            "comment":annotation.and_then(|a| a.comment.as_deref()).unwrap_or_default(),
            "last":last.flatten(), "vertex":last.map(|point| gtp::vertex(meta.size, point)),
            "lastBlack":last.is_some() && board.turn() == 2,
            "variation":cursor.variation_selected(), "choices":self.choices(),
            "trialCount":board.history().len() - cursor.move_number(),
            "confirmingExit":self.confirming_exit});
    }
}

#[cfg(test)]
mod tests;
