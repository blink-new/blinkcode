//! Finding text and files, without any other program.

mod glob;
mod grep;

use std::time::Duration;

pub use glob::Glob;
pub use grep::Grep;

/// A search that takes longer gives what it has, and says so.
const LONGEST: Duration = Duration::from_secs(20);
const TEXT: usize = 40_000;
