//! The loop that turns a model, tools and a person's words into finished work.
//!
//! A front end starts a [`Session`], sends it [`Command`](blinkcode_protocol::Command)s and
//! reads [`Event`](blinkcode_protocol::Event)s. Everything the engine needs from outside comes
//! in through [`Parts`], so each part can be replaced, also by a fake in a test.
//!
//! ```text
//! Session ─▶ Agent ─▶ ask the model ─▶ run its calls ─▶ ask again … until it stops calling
//!               └── Outbox: every event, numbered, to the session file and the front end
//! ```

// The fakes of the tests outside are also used by those inside.
#[cfg(test)]
extern crate self as blinkcode_engine;

mod agent;
mod answer;
mod arguments;
mod asides;
mod calls;
mod change;
mod checks;
mod compaction;
mod copies;
mod crew;
mod delivery;
mod direct;
mod envelope;
mod filling;
mod fit;
mod goal;
mod history;
mod hooks;
mod host;
mod in_use;
mod listen;
mod loop_guard;
mod mentions;
mod meter;
mod outbox;
mod own;
mod place;
mod ports;
mod prompt;
mod receipt;
mod record;
mod repeat;
mod retry;
mod review;
mod rules;
mod schedule;
mod secrets;
mod session;
mod steps;
mod swarm;
mod switch;
mod toolbox;
mod unseen;
mod words;

pub use arguments::parse_arguments;
pub use blinkcode_api::Price;
pub use change::NOT_SHOWN;
pub use compaction::Compaction;
pub use crew::{AgentDefinition, CrewLimits};
pub use hooks::{CommandLine, Hook, HookAction, HookCommand, Hooks, StartHook, Started};
pub use meter::{Limits, Spent};
pub use own::PersonShell;
pub use ports::{
    Author, Claim, Does, Files, FromTill, HooksNow, Lending, Loan, MayUse, ModelCatalog, ModelInfo, Nothing,
    Parts, PermissionCheck, Permissions, RewindWish, Room, Servers, SessionLog, SkillText, Surcharge,
    Surroundings, Till, ToolSource, Touched, Unrecorded, Verdict, Watch, WentBack,
};
pub use prompt::{Opening, SystemPrompt};
pub use retry::RetryPolicy;
pub use review::{ReviewOptions, ReviewWhen};
pub use secrets::{Allowed, GivenSecret, KeptSecret, Safe, SecretInfo, SecretOptions, StartAgain};
pub use session::{Agents, EarlierAgent, EarlierCommand, Resume, Session, SessionOptions};
pub use swarm::SwarmSetup;

/// Locks without caring whether another thread panicked: the data is still whole, because
/// nothing here panics between two related changes.
fn lock<T: ?Sized>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
