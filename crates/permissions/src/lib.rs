//! Decides before a tool runs: allow, ask or deny, with a reason a person understands.
//!
//! ```text
//! line ─ syntax ▶ tree ─ facts ▶ commands with their real words ─ judge + table ▶ what each does
//!                                                 rules + mode + places ─ engine ▶ Evaluation
//! ```
//!
//! [`PermissionEngine::decide`] takes a [`Call`] and gives an [`Evaluation`]. It only looks at
//! files, never runs anything and never reaches the network. Whatever it can't read or doesn't
//! know is a question, never a guess.
//!
//! The order: a refusal of the company, any refusal, a question of the company, any question,
//! a permission, and then the mode. Some things no permission lifts: deleting a disk, a home
//! folder or a project, writing where programs are started from, and leaving the sandbox.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod behind;
mod code;
mod deeds;
mod elsewhere;
mod engine;
mod facts;
mod folders;
mod glob;
mod ignored;
mod judge;
mod led;
mod made;
mod paths;
mod policy;
mod project;
mod rules;
mod scripts;
mod sums;
mod syntax;
mod table;
mod windows;

pub use deeds::{Deed, Does, Facts, Name, Script, Touched};
pub use engine::{Action, Call, Evaluation, Hold, Offer, PermissionEngine, RefusedFiles, Sandbox, Shell};
pub use facts::{CommandFacts, Place, Word};
pub use led::{Led, Named, Turned, known_in_worktree};
pub use made::Made;
pub use paths::{Outside, Places, common_at_home};
pub use policy::{PolicyCheck, PolicyExample, PolicyFailure, PolicyFile, PolicyFileError};
pub use rules::{NotTaken, Rule, RuleProblem, RuleSet};
pub use syntax::{Dialect, Joint, RedirectKind, Unreadable};

use std::path::Path;

/// Reads a shell line into its simple commands, each with the words the program really gets.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShellParser;

impl ShellParser {
    /// The commands in the order they stand, those in substitutions, loops and functions
    /// included. An error says what can't be read; nothing is known about such a line.
    pub fn parse(&self, line: &str, cwd: &Path, places: &Places) -> Result<Vec<CommandFacts>, Unreadable> {
        self.parse_as(Dialect::Bash, line, cwd, places)
    }

    /// The same for a line that another shell reads.
    pub fn parse_as(
        &self,
        dialect: Dialect,
        line: &str,
        cwd: &Path,
        places: &Places,
    ) -> Result<Vec<CommandFacts>, Unreadable> {
        facts::facts(syntax::parse(line, dialect)?, facts::Cwds::one(cwd.to_path_buf()), places, false)
    }
}
