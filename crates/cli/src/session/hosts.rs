//! Which hosts the commands of a session may reach at all: those of the settings as they are now, and
//! those that single commands were allowed. What one command may reach stands in its own `only_hosts`,
//! so a host that is opened for one is shut for the others.

use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_api::{
    CommandError, CommandOutput, CommandRequest, CommandRunner, Confinement, LetGo, RunningCommand, Unreached,
};
use blinkcode_permissions::{open_hosts, refused_hosts};
use blinkcode_protocol::Secret;
use blinkcode_sandbox::{NetworkPolicy, SandboxRunner};
use tokio::sync::mpsc::Receiver;

use super::{Live, live::Runs};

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

    fn runs(&self, request: &CommandRequest) -> Option<Runs> {
        (request.confinement != Confinement::None).then(|| self.live.begins())
    }

    /// The settings are looked at before each command. A host they refuse since then is shut for those that
    /// run already, too.
    fn follow(&self, confinement: &Confinement) {
        let config = self.live.now();
        let network = &config.settings().sandbox.network;
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Confinement::Sandbox { network: true, only_hosts: Some(hosts), .. } = confinement {
            // Since nobody opens one any more, what a yes has opened before is shut for those that run already, too.
            if network.only_allowed || network.only_company {
                known.opened.clear();
            }
            known.opened.extend(hosts.iter().cloned());
        }
        let policy = policy(&open_hosts(&config), &known.opened, &network.denied_domains)
            .refusing(refused_hosts(&config));
        if policy != known.policy {
            self.sandbox.set_network_policy(policy.clone());
            known.policy = policy;
        }
    }
}

/// Counts a command for as long as anything of it runs.
fn counted(command: Box<dyn RunningCommand>, runs: Option<Runs>) -> Box<dyn RunningCommand> {
    if runs.is_some() { Box::new(Counted { command, runs }) } else { command }
}

struct Counted {
    command: Box<dyn RunningCommand>,
    runs: Option<Runs>,
}

#[async_trait::async_trait]
impl RunningCommand for Counted {
    fn output(&mut self) -> &mut Receiver<CommandOutput> {
        self.command.output()
    }

    async fn write(&mut self, input: &[u8]) -> Result<(), CommandError> {
        self.command.write(input).await
    }

    async fn stop(&mut self, grace: Duration) -> Result<(), CommandError> {
        self.command.stop(grace).await
    }

    async fn wait(&mut self) -> Result<i32, CommandError> {
        let code = self.command.wait().await;
        // At once, and not when somebody drops it: the next command can follow right away.
        if !self.command.is_alive() {
            self.runs = None;
        }
        code
    }

    fn is_alive(&mut self) -> bool {
        self.command.is_alive()
    }

    fn detach(self: Box<Self>) {
        // It goes on, so it counts for as long as we run.
        std::mem::forget(self.runs);
        self.command.detach();
    }

    async fn let_go(self: Box<Self>) -> Option<LetGo> {
        let gone = self.command.let_go().await;
        if gone.is_some() {
            std::mem::forget(self.runs);
        }
        gone
    }

    fn refused_hosts(&self) -> Vec<String> {
        self.command.refused_hosts()
    }

    fn unreached_hosts(&self) -> Vec<(String, Unreached)> {
        self.command.unreached_hosts()
    }

    fn own_secrets(&self) -> Vec<Secret> {
        self.command.own_secrets()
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
        let runs = self.runs(&request);
        Ok(counted(self.sandbox.start(request).await?, runs))
    }

    async fn start_with_secrets(
        &self,
        request: CommandRequest,
        secrets: Vec<(String, Secret)>,
    ) -> Result<Box<dyn RunningCommand>, CommandError> {
        self.follow(&request.confinement);
        let runs = self.runs(&request);
        Ok(counted(self.sandbox.start_with_secrets(request, secrets).await?, runs))
    }

    fn can_confine(&self) -> bool {
        self.sandbox.can_confine()
    }

    fn kept_empty(&self, project: &Path, confinement: &Confinement) -> Vec<&'static str> {
        self.sandbox.kept_empty(project, confinement)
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
