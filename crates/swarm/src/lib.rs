//! One large job, done by several agents side by side.
//!
//! **The program runs the schedule, not a model.** Models plan, write and review. The code here
//! says what may start, gives each worker a copy of the project, brings finished work onto the
//! result one piece at a time, and keeps only what its check proved. The person's own folder and
//! repository are read and never changed.
//!
//! ```text
//! judge(plan) ─▶ next(state) ─▶ Home::copy ─▶ a worker ─▶ Home::work ─▶ bring ─▶ check ─▶ keep
//! ```
//!
//! [`run`] is the loop that does this. It knows agents and commands only as a [`Crew`], which the
//! engine implements.
//!
//! The state is [`Swarm`](blinkcode_protocol::Swarm), worked out from the events of the session.

mod along;
mod claim;
mod command;
mod copying;
mod crew;
mod files;
mod folder;
mod guess;
mod home;
mod landing;
mod places;
mod plan;
mod proof;
mod run;
mod schedule;
mod tools;
mod words;

pub use along::{Along, bring, ignored_work};
pub use claim::Claim;
pub use command::run_to_end;
pub use crew::{Crew, Done, Hire, Kept, Place, Price, Ran, Role, Words, Working};
pub use files::CopyFiles;
pub use guess::guess;
pub use home::{
    Change, Conflict, Delivered, Delivery, Entry, Home, Left, Made, Mode, Work, delete_home, left_in, real,
};
pub use places::places;
pub use plan::{Judgement, MOST_AT_ONCE, MOST_TASKS, judge, tidy};
pub use proof::tests_gone;
pub use run::{Settings, in_shell, run, summary};
pub use schedule::{LAST_START, Next, Start, attempt_after, blocked, next};
