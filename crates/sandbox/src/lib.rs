//! Runs the commands of the agent and holds each to its [`Confinement`](blinkcode_api::Confinement)
//! through the operating system, so that a mistake of a model can't harm the person's computer.
//!
//! What holds inside the sandbox, and what doesn't: `docs/sandbox.md`.

#[cfg(any(target_os = "macos", all(test, unix)))]
mod doors;
mod environment;
mod grant;
mod network;
mod own;
mod runner;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
mod folders;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(unix)]
mod guard;
#[cfg(unix)]
mod hello;
#[cfg(unix)]
mod java;
#[cfg(unix)]
mod neighbours;
#[cfg(unix)]
mod plan;
#[cfg(unix)]
mod private;
#[cfg(unix)]
mod proxy;
#[cfg(all(test, unix))]
mod proxy_tests;
#[cfg(unix)]
mod repository;
#[cfg(unix)]
mod running;
#[cfg(unix)]
mod spawn;
#[cfg(unix)]
mod upstream;

/// What is published has this memory, and at each `fork` it takes its locks.
#[cfg(all(test, target_env = "musl"))]
#[used]
static MEMORY: unsafe extern "C" fn() -> std::ffi::c_int = libmimalloc_sys::mi_version;

/// Whether this is one of the empty folders, or files that say nothing, which the sandbox puts into
/// a project on Linux while a command runs, also one of another session. Nobody has made it and it
/// goes by itself, so what looks for changes in a project counts it as not there.
#[cfg_attr(not(target_os = "linux"), allow(unused_variables, reason = "there are none"))]
pub fn is_placeholder(path: &std::path::Path) -> bool {
    #[cfg(target_os = "linux")]
    return linux::is_placeholder(path);
    #[cfg(not(target_os = "linux"))]
    false
}

#[cfg(unix)]
pub use folders::{cache as cache_folder, shared as temporary_folder};
pub use grant::Grant;
pub use network::NetworkPolicy;
pub use own::{hide_own_variables, parents_that_show_keys, shows_own_variables};
#[cfg(unix)]
pub use private::{homes, private_places};
#[cfg(unix)]
pub use repository::repository_of;
pub use runner::{SandboxOptions, SandboxRunner};
