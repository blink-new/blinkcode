//! A command that was refused a host: who is asked, when it starts again, and which hosts are open then.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::sync::{Arc, Mutex};

use blinkcode_api::{Confinement, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_engine::{PermissionCheck, Permissions, Verdict};
use blinkcode_protocol::{
    Access, AnsweredBy, Command, Decision, Event, EventBody, PermissionMode, RuleScope, ToolSpec,
};
use serde_json::{Value, json};
use support::*;

/// Needs hosts one after the other, and fails at the first that is shut, as programs do.
struct Shell {
    spec: ToolSpec,
    needs: Vec<&'static str>,
    /// The hosts that were open in each run.
    runs: Mutex<Vec<Vec<String>>>,
}

#[async_trait::async_trait]
impl Tool for Shell {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }
    fn access(&self, _: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let (command, cwd) = ("npm install".into(), context.cwd.clone());
        Ok(Access::Execute { command, cwd, unconfined_reason: None, hosts: Vec::new() })
    }
    fn title(&self, _: &Value) -> String {
        "npm install".into()
    }
    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let Confinement::Sandbox { only_hosts: Some(open), .. } = context.confinement else { panic!() };
        let shut = self.needs.iter().find(|host| !open.iter().any(|open| open == *host));
        self.runs.lock().unwrap().push(open);
        let refused_hosts: Vec<String> = shut.into_iter().map(|host| (*host).to_owned()).collect();
        let is_error = !refused_hosts.is_empty() && input["goes_on"] != true;
        let text = if is_error { "failed" } else { "installed" };
        Ok(ToolOutput { is_error, refused_hosts, exit_code: Some(is_error.into()), ..ToolOutput::text(text) })
    }
}

/// Opens what the call names, after a yes.
#[derive(Default)]
struct Walls {
    refused: Option<&'static str>,
    /// A rule that is there by the time somebody asks again.
    allowed: Option<&'static str>,
}

impl Permissions for Walls {
    fn begins(&self, _: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }

    fn advice(&self, _: PermissionMode) -> Option<String> {
        None
    }

    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let Access::Execute { hosts, .. } = request.access else { panic!() };
        let confinement = Confinement::Sandbox {
            without_variables: Vec::new(),
            writable: Vec::new(),
            unreadable: Vec::new(),
            read_only: Vec::new(),
            readable: Vec::new(),
            unix_sockets: Vec::new(),
            network: true,
            only_hosts: Some(hosts.clone()),
            alone: false,
            local_ports: Vec::new(),
        };
        if hosts.iter().any(|host| Some(host.as_str()) == self.refused) {
            return Verdict::Deny { reason: "Your rule refuses it.".into() };
        }
        if hosts.iter().all(|host| Some(host.as_str()) == self.allowed) {
            return Verdict::Allow { by: "a rule".into(), confinement };
        }
        Verdict::Ask {
            reason: format!("It asked for {}.", hosts.join(" and ")),
            suggested_rule: None,
            destructive: false,
            leaves_sandbox: false,
            answered_by: AnsweredBy::Person,
            by_mode: false,
            facts: Value::Null,
            confinement,
        }
    }

    fn may_use(&self, _: PermissionMode) -> Result<(), String> {
        Ok(())
    }

    fn remember(&self, _: &str, _: RuleScope) -> Result<(), String> {
        Ok(())
    }
}

struct Seen {
    questions: Vec<Vec<String>>,
    runs: Vec<Vec<String>>,
    /// What the model read.
    told: String,
}

async fn play(needs: &[&'static str], walls: Walls, attended: bool, input: Value, answers: &[bool]) -> Seen {
    let mut stage = Stage::new([call(&[("c1", "Bash", &input.to_string())]), say("done")]);
    let input_schema = json!({"type": "object"});
    let spec = ToolSpec { name: "Bash".into(), description: "Runs a command.".into(), input_schema };
    let shell = Arc::new(Shell { spec, needs: needs.to_vec(), runs: Mutex::default() });
    stage.more_tools = vec![shell.clone()];
    stage.permissions = Some(Arc::new(walls));
    stage.attended = attended;
    let session = stage.start();
    session.send(prompt_of("go")).await;
    let (mut questions, mut answers) = (Vec::new(), answers.iter());
    loop {
        let Event { body, .. } = session.next_event().await.unwrap();
        match body {
            EventBody::PermissionRequested { request_id, access: Access::Execute { hosts, .. }, .. } => {
                questions.push(hosts);
                let decision = match answers.next() {
                    Some(true) => Decision::Allow,
                    Some(false) => Decision::Deny { feedback: None },
                    None => panic!("nobody expected a question: {questions:?}"),
                };
                session.send(Command::Permission { request_id, decision }).await;
            }
            EventBody::TurnFinished { .. } => break,
            _ => {}
        }
    }
    let told = results(&stage.requests()[1]).iter().map(text_of).collect();
    let runs = shell.runs.lock().unwrap().clone();
    Seen { questions, runs, told }
}

fn names(hosts: &[&[&str]]) -> Vec<Vec<String>> {
    hosts.iter().map(|hosts| hosts.iter().map(|host| (*host).to_owned()).collect()).collect()
}

/// Each yes opens what was asked for, beside what is open already, and starts the command again.
#[tokio::test]
async fn a_yes_to_a_refused_host_starts_the_command_again() {
    let seen = play(&["a.test", "b.test"], Walls::default(), true, json!({}), &[true, true]).await;
    assert_eq!(seen.questions, names(&[&["a.test"], &["a.test", "b.test"]]));
    assert_eq!(seen.runs, names(&[&[], &["a.test"], &["a.test", "b.test"]]));
    assert!(seen.told.starts_with("installed") && seen.told.contains("a.test, b.test"), "{}", seen.told);
    assert!(seen.told.contains("ran again from the beginning"), "{}", seen.told);
}

/// Without that yes it never runs twice: after a no, without a person, where a rule refuses the host, and also
/// where a rule allows it by now. The model hears each time what was refused.
#[tokio::test]
async fn nothing_but_that_yes_starts_a_command_again() {
    let refused = || Walls { refused: Some("a.test"), ..Walls::default() };
    let allowed = || Walls { allowed: Some("a.test"), ..Walls::default() };
    for (case, walls, attended, answers, said) in [
        ("no", Walls::default(), true, &[false][..], "The person said no to that"),
        ("nobody", Walls::default(), false, &[], "sandbox.network.allowedDomains"),
        ("refused", refused(), true, &[], "Your rule refuses it."),
        ("allowed", allowed(), true, &[], "It may now."),
    ] {
        let seen = play(&["a.test"], walls, attended, json!({}), answers).await;
        assert_eq!(seen.questions.len(), answers.len(), "{case}");
        assert_eq!(seen.runs, names(&[&[]]), "{case}");
        assert!(seen.told.starts_with("failed"), "{case}: {}", seen.told);
        assert!(
            seen.told.contains("kept it from reaching a.test.") && seen.told.contains(said),
            "{case}: {}",
            seen.told
        );
    }
}

/// A command that got along without the host has done its work.
#[tokio::test]
async fn a_command_that_did_not_fail_is_no_question() {
    let seen = play(&["a.test"], Walls::default(), true, json!({"goes_on": true}), &[]).await;
    assert_eq!((seen.runs, seen.told.as_str()), (names(&[&[]]), "installed"));
}
