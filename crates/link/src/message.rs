use serde::{Deserialize, Serialize};
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;

pub const MOST_ASKED: usize = 512 * 1024;
pub const MOST_ANSWERED: usize = 48 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grant {
    Read,
    Full,
}

pub type Grants = BTreeMap<String, Grant>;

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Action {
    Look,
    Join { name: String, grants: Grants },
    Choose { grants: Grants },
    Ask { chain: String, method: String, params: Vec<Value> },
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub chain: String,
    pub name: String,
    pub working: bool,
    pub height: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Answer {
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<String>,
}
