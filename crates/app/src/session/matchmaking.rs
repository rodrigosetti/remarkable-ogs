//! A live search belongs to one socket. Listing restores it without requeueing.
use super::{Activity, Operation, Session, board::Origin};
use crate::settings::BoardMode;
use goban_core::BoardSize;
use serde_json::{Value, json};
use uuid::Uuid;

fn match_size(size: BoardSize) -> &'static str {
    match size {
        BoardSize::Nine => "9x9",
        BoardSize::Thirteen => "13x13",
        BoardSize::Nineteen => "19x19",
    }
}

pub(super) struct Search {
    uuid: String,
    // OGS may list a search started elsewhere with several board sizes.
    pub sizes: Vec<usize>,
}

impl Search {
    fn from_entry(data: &Value) -> Option<Self> {
        let uuid = data["uuid"].as_str().filter(|id| !id.is_empty())?;
        let options = data["size_speed_options"].as_array()?;
        let sizes: Vec<_> = [BoardSize::Nine, BoardSize::Thirteen, BoardSize::Nineteen]
            .into_iter()
            .filter(|&size| {
                options.iter().any(|v| {
                    v["speed"] == "live"
                        && v["size"] == match_size(size)
                        && matches!(v["system"].as_str(), Some("fischer" | "byoyomi"))
                })
            })
            .map(BoardSize::side)
            .collect();
        (!sizes.is_empty()).then(|| Self {
            uuid: uuid.into(),
            sizes,
        })
    }
}

impl Session {
    pub(super) fn search(&self) -> Option<&Search> {
        match &self.activity {
            Activity::Search(search) => Some(search),
            _ => None,
        }
    }

    pub(super) fn list_searches(&mut self) {
        self.activity = Activity::Lobby;
        self.send(json!(["automatch/list", {}]));
    }

    pub(super) fn find_match(&mut self, size: BoardSize, now: u64) {
        if self.local || !self.roster.show_live || self.roster.has_live(self.account.user) {
            return;
        }
        if size != self.quick_match_size {
            self.quick_match_size = size;
            if self
                .settings
                .save_size(BoardMode::QuickMatch, size)
                .is_err()
            {
                self.note = "Could not save the Quick Match size.".into();
            }
        }
        let uuid = Uuid::new_v4().to_string();
        let wire = match_size(size);
        self.command(
            Operation::Find,
            "automatch/find_match",
            json!({
                "uuid": uuid,
                "size_speed_options": [
                    {"size":wire,"speed":"live","system":"fischer"},
                    {"size":wire,"speed":"live","system":"byoyomi"}
                ],
                "lower_rank_diff": 3,
                "upper_rank_diff": 3,
                "rules": {"condition":"preferred","value":"aga"},
                "handicap": {"condition":"required","value":"disabled"}
            }),
            now,
        );
        self.activity = Activity::Search(Search {
            uuid,
            sizes: vec![size.side()],
        });
    }

    pub(super) fn cancel_search(&mut self, now: u64) {
        if let Some(search) = self.search()
            && self.op() != Some(Operation::Cancel)
        {
            self.command(
                Operation::Cancel,
                "automatch/cancel",
                json!({"uuid":search.uuid}),
                now,
            );
        }
    }

    pub(super) fn automatch(
        &mut self,
        event: &str,
        data: &Value,
        now: u64,
    ) -> Result<bool, String> {
        match event {
            "automatch/entry" if self.subscription().is_none() => {
                let Some(search) = Search::from_entry(data) else {
                    return Ok(false);
                };
                if self.search().is_some_and(|s| s.uuid != search.uuid) {
                    return Ok(false);
                }
                self.activity = Activity::Search(search);
                if self.op() == Some(Operation::Find) {
                    self.pending = None;
                }
            }
            "automatch/cancel"
                if self
                    .search()
                    .is_some_and(|s| data["uuid"].is_null() || data["uuid"] == s.uuid) =>
            {
                self.activity = Activity::Lobby;
                self.pending = None;
                self.roster.show_live = false;
                self.note = "Search canceled.".into();
            }
            "automatch/start" if self.search().is_some_and(|s| data["uuid"] == s.uuid) => {
                let id = data["game_id"]
                    .as_u64()
                    .filter(|id| *id != 0)
                    .ok_or("Missing game ID")?;
                self.join(id, Origin::Automatch, now);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
