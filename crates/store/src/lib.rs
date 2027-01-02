//! Nothing a person did with the agent is lost, and everything the agent did to their files
//! can be taken back.
//!
//! * [`Store`] finds, lists, searches, forks, exports and deletes sessions.
//! * [`SessionWriter`] adds events to one session. One program at a time holds it.
//! * [`SessionReader`] reads a session, also while another program writes it, and touches
//!   only the part that is asked for.
//! * [`ChangeJournal`] is the [`FileJournal`](blinkcode_api::FileJournal) of the program. It
//!   covers edits and what shell commands changed, and takes both back.
//! * [`foreign`] reads the sessions other agents keep on this disk, and never changes them.
//!
//! On disk:
//!
//! ```text
//! sessions/<project>/project.json     where the project is, and how to know it again
//! sessions/<project>/<id>.jsonl       the session: a header, then one event a line
//! sessions/<project>/<id>.meta.json   name, tags, archived, deleted
//! sessions/<project>/<id>.big         long texts and pictures the lines only point to
//! sessions/<project>/<id>.out/        complete output of tools, as plain files
//! sessions/<project>/<id>.idx         where each line starts; can be rebuilt
//! sessions/index-v3.sqlite            lists and search; can be rebuilt
//! changes/<project>/undo-v1.sqlite    old contents of files, once each, compressed
//! changes/<project>/clones/           large ones, on disks that can share their space
//! ```
//!
//! Every call here blocks for as long as the disk takes. Appending an event is a single
//! small write. Call the rest from `spawn_blocking`.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod changes;
mod database;
mod error;
mod export;
pub mod foreign;
mod fsio;
mod index;
mod live;
mod meta;
mod project;
mod session;
mod store;

pub use changes::{
    BEYOND_UNDO, Backwards, BaselineState, ChangeJournal, ChangeLimits, ChangeSource, ChangedFile,
    CommandChanges, CommandWatch, Conflict, ContentId, Encoding, FileState, Fingerprint, HeadMove, LineEnd,
    ObjectId, OnConflict, ProjectCopy, RewindPlan, RewindReport, RewindScope, Skips, TextFormat, Uncovered,
    UncoveredReason, branch, copy_project, head_moves, open_folders,
};
pub use error::{Result, StoreError};
pub use export::{ExportFormat, ExportOptions};
pub use fsio::open_output;
pub use index::{IndexState, ListQuery, Page, SearchHit, SearchQuery, SessionSummary};
pub use live::{LiveList, LiveSession, SessionState, WaitsFor};
pub use meta::MadeFolder;
pub use project::{Project, ProjectId};
pub use session::{
    AgentLeft, Appended, BrokenLine, CommandLeft, EventKind, ForkPoint, LongText, NewSession, OutputFile,
    Prompt, Record, RecordBody, Recovery, Replay, SaveProblem, SessionId, SessionReader, SessionWriter,
    Spent,
};
pub use store::{CleanReport, CleanRules, Fork, Store};
