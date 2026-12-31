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
//! The state is [`Swarm`](blinkcode_protocol::Swarm), worked out from the events of the session.

mod along;
mod claim;
mod copying;
mod home;
mod plan;
mod proof;
mod schedule;

pub use along::{Along, bring, ignored_work};
pub use claim::Claim;
pub use home::{Change, Conflict, Delivered, Delivery, Entry, Home, Made, Mode, Work};
pub use plan::{Judgement, MOST_AT_ONCE, MOST_TASKS, judge, tidy};
pub use proof::tests_gone;
pub use schedule::{LAST_START, Next, Start, attempt_after, blocked, next};
