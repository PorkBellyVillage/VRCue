//! The desktop is the only management client. The game-facing pipe has a
//! separate protocol and cannot construct any of these operations.
mod client;
pub use client::Client;
use serde::{Deserialize, Serialize};
use vrcue_core::{
    LibraryQuery,
    logs::Filter,
    model::{GroupChange, Preferences},
};

pub const COMMAND_LIMIT: usize = 2 * 1024 * 1024;
pub const RESPONSE_LIMIT: usize = 24 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
pub enum Op {
    Attach(String),
    Snapshot,
    PlaybackBusy,
    Chart(u32),
    Library(LibraryQuery),
    Item(String),
    Sources,
    EditGroup(GroupChange),
    Logs(Filter),
    CopyLogs(Filter),
    Export(Filter, bool),
    Add(String, String, Option<i32>),
    Recent(String),
    Task(String, String),
    Policy(String, i32),
    Pause(bool),
    Clean(bool),
    CleanInvalid(bool),
    DeleteSelected(Vec<String>),
    Session(String, bool),
    Thumbnail(String),
    Revoke(String),
    Folder(String, String),
    Login(Option<String>),
    WebLogin(String, bool),
    WebEligible,
    EnableExtension,
    WebNext,
    WebReply(String, Option<String>),
    Configure(Preferences, String),
    Route(Preferences),
    Cover(String),
    SaveCover(String, Vec<u8>),
    Integration(String),
}
