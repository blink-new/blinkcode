//! How the program ends. Scripts depend on these numbers, so they never change their meaning.

use std::process::{ExitCode, Termination};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Exit {
    Done = 0,
    Failed = 1,
    /// The command line was wrong.
    Usage = 2,
    /// Nobody is signed in, or the key is not good.
    SignIn = 3,
}

impl Termination for Exit {
    fn report(self) -> ExitCode {
        ExitCode::from(self as u8)
    }
}
