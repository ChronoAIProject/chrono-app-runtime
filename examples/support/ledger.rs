//! Minimal domain fold. Retain both receipts for this two-event stream.
use super::booking::{Change, Command};
use chrono_app_runtime::commands::History;
use chrono_kameo_es::{Aggregate, StoreResult};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
pub struct Ledger {
    pub reserved: Option<Command>,
    pub withdrawn: Option<Command>,
}

impl Ledger {
    pub fn history(&self, incoming: &Command) -> History {
        let slots = [(1, self.reserved.as_ref()), (2, self.withdrawn.as_ref())];
        History {
            head: i64::from(self.reserved.is_some()) + i64::from(self.withdrawn.is_some()),
            previous: slots.into_iter().find_map(|(version, stored)| {
                let event = stored?;
                (event.key == incoming.key).then_some((version, event == incoming))
            }),
        }
    }
}

impl Aggregate for Ledger {
    type Event = Command;

    fn apply(&mut self, event: Command) -> StoreResult<()> {
        match (event.expected_revision, &event.input) {
            (0, Change::Reserve(1..)) if self.reserved.is_none() => self.reserved = Some(event),
            (1, Change::Withdraw) if self.reserved.is_some() && self.withdrawn.is_none() => {
                self.withdrawn = Some(event)
            }
            _ => return Err("invalid reservation event".into()),
        }
        Ok(())
    }
}
