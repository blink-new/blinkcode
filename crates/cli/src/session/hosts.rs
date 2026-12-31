//! Which hosts the commands of a session may reach at all: those of the settings as they are now, and
//! those that single commands were allowed. What one command may reach stands in its own `only_hosts`,
//! so a host that is opened for one is shut for the others.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, RunningCommand};
use blinkcode_permissions::open_hosts;
use blinkcode_protocol::Secret;
use blinkcode_sandbox::{NetworkPolicy, SandboxRunner};

use super::Live;

/// The sandbox of a session, which follows its settings.
pub struct Runner {
    sandbox: SandboxRunner,
    live: Arc<Live>,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    /// Hosts of single commands.
    opened: BTreeSet<String>,
    policy: NetworkPolicy,
}

impl Runner {
    pub fn new(sandbox: SandboxRunner, live: Arc<Live>) -> Self {
        Self { sandbox, live, known: Mutex::default() }
    }

    /// The settings are looked at before each command. A host they refuse since then is shut for those that
    /// run already, too.
    fn follow(&self, confinement: &Confinement) {
        let config = self.live.now();
        let network = &config.settings().sandbox.network;
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Confinement::Sandbox { network: true, only_hosts: Some(hosts), .. } = confinement {
            known.opened.extend(hosts.iter().cloned());
        }
        let policy = policy(&open_hosts(&config), &known.opened, &network.denied_domains);
        if policy != known.policy {
            self.sandbox.set_network_policy(policy.clone());
            known.policy = policy;
        }
    }
}

/// A refusal beats every permission, also the one of a person for a single command.
fn policy(allowed: &[String], opened: &BTreeSet<String>, denied: &[String]) -> NetworkPolicy {
    NetworkPolicy::with_denied_domains(allowed.iter().chain(opened), denied)
}

#[async_trait::async_trait]
impl CommandRunner for Runner {
    async fn start(&self, request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        self.follow(&request.confinement);
        self.sandbox.start(request).await
    }

    async fn start_with_secrets(
        &self,
        request: CommandRequest,
        secrets: Vec<(String, Secret)>,
    ) -> Result<Box<dyn RunningCommand>, CommandError> {
        self.follow(&request.confinement);
        self.sandbox.start_with_secrets(request, secrets).await
    }

    fn can_confine(&self) -> bool {
        self.sandbox.can_confine()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_beats_the_settings_and_a_yes() {
        let texts = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        let opened = texts(&["registry.npmjs.org", "evil.example"]).into_iter().collect();
        let policy = policy(&texts(&["*.crates.io"]), &opened, &texts(&["evil.example"]));
        for (host, may) in [
            ("static.crates.io", true),
            ("registry.npmjs.org", true),
            ("evil.example", false),
            ("other.example", false),
        ] {
            assert_eq!(policy.allows_domain(host), may, "{host}");
        }
    }
}
