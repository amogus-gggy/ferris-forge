//! Typed messages shared with the desktop Git panel. Only UTF-8 data crosses Wasm.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    File(String, bool),
    Commit(String),
    History(String),
    Blame(String),
    ProjectHistory(String),
    ProjectDiff(String),
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub enum Operation {
    #[default]
    Refresh,
    View(Target),
    Init,
    Stage(Option<String>),
    Unstage(Option<String>, bool),
    Hunk(bool),
    Commit(bool),
    Check,
    Switch(String, bool),
    Fetch(String),
    Pull(String, String),
    Push(String, String),
    Stash,
    ApplyStash(String),
}

#[derive(Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub files: BTreeMap<String, [char; 2]>,
    pub head: String,
    pub branch: String,
    pub tracking: String,
    pub branches: Vec<String>,
    pub log: Vec<String>,
    pub stashes: Vec<String>,
    pub remotes: Vec<String>,
}
