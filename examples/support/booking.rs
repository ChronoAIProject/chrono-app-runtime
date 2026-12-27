//! One reservation payload for both publication paths.
use chrono_app_runtime::commands::Request;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub tenant: u32,
    pub resource: u32,
    pub request: u32,
}

impl Key {
    pub fn stream(&self) -> String {
        format!("reserve/{}/{}", self.tenant, self.resource)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Change {
    Reserve(u32),
    Withdraw,
}

pub type Command = Request<Key, Change>;

pub fn reservation(tenant: u32) -> Command {
    Request {
        key: Key {
            tenant,
            resource: 4,
            request: 1,
        },
        expected_revision: 0,
        input: Change::Reserve(2),
    }
}
