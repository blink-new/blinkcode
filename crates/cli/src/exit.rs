//! How the program ends. Scripts depend on these numbers, so they never change their meaning.

use std::{
    io::{self, Write},
    process::{ExitCode, Termination},
    sync::mpsc,
    thread,
    time::Duration,
};

use blinkcode_protocol::{ErrorKind, TurnOutcome};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Exit {
    Done = 0,
    Failed = 1,
    /// The command line was wrong.
    Usage = 2,
    /// Nobody is signed in, or the key is not good.
    SignIn = 3,
    Payment = 4,
    TurnLimit = 5,
    BudgetLimit = 6,
    Unavailable = 7,
    Refused = 8,
    Schema = 9,
    OutOfTime = 10,
    /// `blinkcode review` found something.
    Findings = 11,
    /// Ctrl+C: 128 + 2.
    Interrupted = 130,
    /// Whoever read our output went away: 128 + 13.
    ReaderGone = 141,
    /// SIGTERM: 128 + 15.
    Terminated = 143,
}

impl Termination for Exit {
    fn report(self) -> ExitCode {
        // Threads of a runtime can still be at work here, and on Windows they could keep the program from ending.
        if cfg!(windows) {
            // Nobody waits for a reader that takes nothing.
            let (done, flushed) = mpsc::channel();
            thread::spawn(move || done.send(io::stdout().flush()));
            let _ = flushed.recv_timeout(Duration::from_secs(1));
            blinkcode_tui::end_now(self as i32)
        }
        ExitCode::from(self as u8)
    }
}

impl Exit {
    /// The work was done, whatever it brought to light.
    pub fn is_done(self) -> bool {
        matches!(self, Self::Done | Self::Findings)
    }

    /// The word for it in JSON output.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Usage => "usage",
            Self::SignIn => "sign_in",
            Self::Payment => "payment",
            Self::TurnLimit => "turn_limit",
            Self::BudgetLimit => "budget_limit",
            Self::Unavailable => "unavailable",
            Self::Refused => "refused",
            Self::Schema => "schema",
            Self::OutOfTime => "out_of_time",
            Self::Findings => "findings",
            Self::Interrupted => "interrupted",
            Self::ReaderGone => "reader_gone",
            Self::Terminated => "terminated",
        }
    }

    /// The name scripts for Claude Code look for.
    pub fn subtype(self) -> &'static str {
        match self {
            Self::Done | Self::Findings => "success",
            Self::TurnLimit => "error_max_turns",
            Self::BudgetLimit => "error_max_budget_usd",
            Self::Schema => "error_max_structured_output_retries",
            _ => "error_during_execution",
        }
    }

    /// How a turn ended. `error` is the last error it reported.
    pub fn of_turn(outcome: TurnOutcome, error: Option<ErrorKind>) -> Self {
        match outcome {
            TurnOutcome::Done => Self::Done,
            TurnOutcome::Interrupted => Self::Interrupted,
            TurnOutcome::TurnLimit => Self::TurnLimit,
            TurnOutcome::BudgetLimit => Self::BudgetLimit,
            TurnOutcome::Failed => match error {
                Some(ErrorKind::SignIn) => Self::SignIn,
                Some(ErrorKind::Payment) => Self::Payment,
                Some(
                    ErrorKind::RateLimited
                    | ErrorKind::Unavailable
                    | ErrorKind::Offline
                    | ErrorKind::EmptyAnswer,
                ) => Self::Unavailable,
                Some(ErrorKind::Refused) => Self::Refused,
                _ => Self::Failed,
            },
        }
    }
}
