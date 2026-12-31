//! Runs the commands of the agent and holds each to its [`Confinement`](blinkcode_api::Confinement)
//! through the operating system, so that a mistake of a model can't harm the person's computer.
//!
//! What holds inside the sandbox, and what doesn't: `docs/sandbox.md`.

mod environment;
mod grant;
mod network;
mod runner;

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
mod hello;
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

#[cfg(unix)]
pub use folders::cache as cache_folder;
pub use grant::Grant;
pub use network::NetworkPolicy;
#[cfg(unix)]
pub use private::private_places;
#[cfg(unix)]
pub use repository::repository_of;
pub use runner::{SandboxOptions, SandboxRunner};
