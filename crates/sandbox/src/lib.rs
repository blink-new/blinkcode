//! Operating-system backed command execution for Blink Code.
//!
//! [`SandboxRunner`] starts the person's shell with a deliberately small environment.  A
//! sandboxed command is put behind Seatbelt on macOS or bubblewrap on Linux.  The runner
//! refuses a sandbox request when the host cannot provide the promised isolation.

#![cfg_attr(not(any(target_os = "macos", target_os = "linux", target_os = "windows")), allow(dead_code))]

mod capabilities;
mod command;
mod environment;
mod linux;
mod network;
mod output;
mod platform;
mod seatbelt;

pub use capabilities::{SandboxCapabilities, detect_capabilities};
pub use command::{SandboxCommand, SandboxOptions, SandboxRunner};
pub use environment::{clean_environment, shell_path};
pub use network::{NetworkPolicy, NetworkProxy, is_private_address};
pub use output::CaptureSummary;

/// Named exceptions for real work.  Grants are opt-in and are never inferred from a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub enum Grant {
    /// Makes the Docker socket available to a command.
    Docker,
    /// Makes host GPU devices available to a command.
    Gpu,
    /// Makes the user's SSH/keychain material available for a Git operation.
    KeychainGit,
}

/// Maximum bytes retained in the in-memory head and tail by default.
pub const DEFAULT_MEMORY_LIMIT: usize = 8 * 1024 * 1024;
/// Maximum bytes copied to a command's complete-output file by default.
pub const DEFAULT_FILE_LIMIT: u64 = 1024 * 1024 * 1024;
