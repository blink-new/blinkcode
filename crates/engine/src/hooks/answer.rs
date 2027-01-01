//! What a hook says: its exit code, its output, and the JSON in it.

use blinkcode_protocol::Masker;
use serde_json::Value;

use super::{Hook, run::Done};

/// What one hook, or all hooks of a moment together, said.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Said {
    /// The action must not happen, or what happened needs another look. For the model.
    pub block: Option<String>,
    /// The turn ends here. For the person.
    pub stop: Option<String>,
    /// More text for the model.
    pub context: Vec<String>,
    /// For the person.
    pub messages: Vec<String>,
    /// What a hook decided about a permission question.
    pub permission: Option<Permission>,
    pub updated_input: Option<Value>,
    /// Put in place of what the tool gave.
    pub updated_output: Option<String>,
    /// The hook itself did not work.
    pub trouble: Option<String>,
    /// Each hook that did not work and stopped nothing.
    pub faults: Vec<Fault>,
}

/// A hook that did not work, though the action went on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fault {
    pub event: String,
    pub name: String,
    /// A sentence for the person.
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Permission {
    Allow,
    Ask,
}

impl Said {
    /// A hook can print anything, also a key of ours it found somewhere.
    pub fn mask(&mut self, masker: &Masker) {
        let all = [&mut self.block, &mut self.stop, &mut self.updated_output, &mut self.trouble];
        let one = all.into_iter().filter_map(Option::as_mut);
        for text in one.chain(&mut self.context).chain(&mut self.messages) {
            *text = masker.mask(text).into_owned();
        }
        for fault in &mut self.faults {
            fault.text = masker.mask(&fault.text).into_owned();
        }
    }

    /// Joins what another hook said. The stricter word wins: no before ask before yes.
    pub fn add(&mut self, other: Self) {
        join(&mut self.block, other.block);
        join(&mut self.stop, other.stop);
        self.context.extend(other.context);
        self.messages.extend(other.messages);
        self.faults.extend(other.faults);
        self.permission = self.permission.max(other.permission);
        self.updated_input = other.updated_input.or(self.updated_input.take());
        self.updated_output = other.updated_output.or(self.updated_output.take());
        join(&mut self.trouble, other.trouble);
    }
}

fn join(all: &mut Option<String>, more: Option<String>) {
    match (all.as_mut(), more) {
        (Some(all), Some(more)) => {
            all.push('\n');
            all.push_str(&more);
        }
        (None, more) => *all = more,
        (Some(_), None) => {}
    }
}

/// Moments at which plain output, without JSON, is meant for the model.
const PLAIN_OUTPUT_IS_CONTEXT: [&str; 3] = ["UserPromptSubmit", "UserPromptExpansion", "SessionStart"];

pub(super) fn read(done: Done, hook: &Hook) -> Said {
    let mut said = Said::default();
    let first_line = |text: &str| text.trim().lines().next().unwrap_or_default().to_owned();
    let trouble = match (done.trouble, done.exit_code) {
        (Some(trouble), _) => Some(trouble),
        (None, Some(0)) => {
            let output = done.output.trim();
            match serde_json::from_str::<Value>(output) {
                Ok(answer @ Value::Object(_)) => understand(&answer, hook, &mut said),
                _ if output.starts_with('{') => {
                    said.trouble = Some("its answer starts like JSON and can't be read".into());
                }
                _ if hook.event == "PreCompact" || PLAIN_OUTPUT_IS_CONTEXT.contains(&hook.event.as_str()) => {
                    said.context.extend((!output.is_empty()).then(|| output.to_owned()));
                }
                _ => {}
            }
            said.trouble.take()
        }
        (None, Some(2)) => {
            let reason = done.errors.trim();
            said.block = Some(if reason.is_empty() { "approval denied".into() } else { reason.to_owned() });
            None
        }
        (None, Some(code)) => Some(format!("exit code {code}. {}", first_line(&done.errors))),
        (None, None) => Some("the system stopped it".into()),
    };
    if let Some(mut trouble) = trouble {
        if let Some(hint) = &hook.hint {
            trouble = format!("{}. {hint}", trouble.trim_end_matches(['.', ' ']));
        }
        let name = hook.action.name();
        if hook.must_work || hook.action.must_work() {
            said.block = Some(format!("The hook `{name}` must work for this, and it failed: {trouble}"));
        } else {
            let text = format!("Hook `{name}` for {} failed: {trouble}", hook.event);
            said.faults.push(Fault { event: hook.event.clone(), name, text });
        }
        said.trouble = Some(trouble);
    }
    said
}

/// Reads the JSON answer. Fields that mean nothing at this moment are left alone.
fn understand(answer: &Value, hook: &Hook, said: &mut Said) {
    let text = |value: &Value| value.as_str().filter(|text| !text.trim().is_empty()).map(str::to_owned);
    let reason = text(&answer["reason"]);
    if answer["continue"] == Value::Bool(false) {
        said.stop = Some(text(&answer["stopReason"]).unwrap_or_else(|| "A hook ended the turn.".into()));
    }
    said.messages.extend(text(&answer["systemMessage"]));
    if answer["decision"] == "block" {
        said.block = Some(reason.clone().unwrap_or_else(|| "approval denied".into()));
    }
    let own = &answer["hookSpecificOutput"];
    said.context.extend(text(&own["additionalContext"]).or_else(|| text(&answer["additionalContext"])));
    let why = text(&own["permissionDecisionReason"]).or(reason);
    match own["permissionDecision"].as_str().or(answer["permissionDecision"].as_str()) {
        Some("deny") => said.block = Some(why.unwrap_or_else(|| "approval denied".into())),
        Some("allow") => said.permission = Some(Permission::Allow),
        // Nobody can answer later in the same run, so `defer` asks now.
        Some("ask" | "defer") => said.permission = Some(Permission::Ask),
        _ => {}
    }
    let decision = &own["decision"];
    match decision["behavior"].as_str() {
        Some("deny") => {
            said.block = Some(text(&decision["message"]).unwrap_or_else(|| "approval denied".into()))
        }
        Some("allow") => said.permission = Some(Permission::Allow),
        _ => {}
    }
    said.updated_input =
        [&own["updatedInput"], &decision["updatedInput"]].into_iter().find(|v| v.is_object()).cloned();
    said.updated_output = match (&own["updatedToolOutput"], hook.event.as_str()) {
        (Value::Null, _) => None,
        (Value::String(output), "PostToolUse") => Some(output.clone()),
        (output, "PostToolUse") => Some(output.to_string()),
        _ => None,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HookAction;
    use serde_json::json;

    fn hook(event: &str) -> Hook {
        Hook {
            event: event.into(),
            matcher: None,
            condition: None,
            action: HookAction::Http { url: "check".into(), headers: Vec::new() },
            timeout: None,
            in_background: false,
            wakes: false,
            must_work: false,
            once: false,
            status: None,
            env: Vec::new(),
            hint: None,
            is_own: true,
            may_allow: true,
        }
    }

    fn ended(code: i32, output: &str, errors: &str) -> Done {
        Done { exit_code: Some(code), output: output.into(), errors: errors.into(), trouble: None }
    }

    /// CC-618
    #[test]
    fn exit_codes_mean_yes_no_and_did_not_work() {
        assert_eq!(read(ended(0, "", "noise"), &hook("PreToolUse")), Said::default());
        let no = read(ended(2, "", "use make\n"), &hook("PreToolUse"));
        assert_eq!((no.block.as_deref(), no.trouble), (Some("use make"), None));
        let broken = read(ended(1, "", "line 3: oops\nmore"), &hook("PreToolUse"));
        assert_eq!(broken.block, None);
        assert!(broken.faults[0].text.contains("exit code 1. line 3: oops"));
        let mut kept = hook("PreToolUse");
        kept.hint = Some("It didn't get A_TOKEN.".into());
        for (code, errors, says) in [
            (1, "no token.\n", "code 1. no token. It didn't get A_TOKEN."),
            (7, "", "code 7. It didn't get A_TOKEN."),
        ] {
            let said = read(ended(code, "", errors), &kept);
            assert!(said.faults[0].text.ends_with(says), "{:?}", said.faults);
        }
        assert_eq!(read(ended(0, "", ""), &kept), Said::default(), "one that works needs no hint");
    }

    /// CC-623
    #[test]
    fn a_hook_that_must_work_blocks_when_it_fails() {
        let strict = Hook { must_work: true, ..hook("PreToolUse") };
        assert!(read(ended(127, "", "not found"), &strict).block.unwrap().contains("must work"));
        assert!(read(Done::failed("it took longer than 1 s"), &strict).block.is_some());
        assert!(read(ended(0, "{broken", ""), &strict).block.is_some());
        assert!(read(ended(0, "{broken", ""), &hook("PreToolUse")).block.is_none());
    }

    /// CC-620, CC-629, CC-630
    #[test]
    fn json_answers_are_understood() {
        let said = |event: &str, answer: Value| read(ended(0, &answer.to_string(), ""), &hook(event));
        let stop = said("PostToolUse", json!({"continue": false, "stopReason": "enough"}));
        assert_eq!(stop.stop.as_deref(), Some("enough"));
        let deny = json!({"hookSpecificOutput": {"permissionDecision": "deny", "permissionDecisionReason": "no rm"}});
        assert_eq!(said("PreToolUse", deny).block.as_deref(), Some("no rm"));
        let change =
            json!({"hookSpecificOutput": {"permissionDecision": "allow", "updatedInput": {"command": "ls"}}});
        let change = said("PreToolUse", change);
        assert_eq!(
            (change.permission, change.updated_input),
            (Some(Permission::Allow), Some(json!({"command": "ls"})))
        );
        let output = said("PostToolUse", json!({"hookSpecificOutput": {"updatedToolOutput": "short"}}));
        assert_eq!(output.updated_output.as_deref(), Some("short"));
        let block = said("Stop", json!({"decision": "block", "reason": "run the tests"}));
        assert_eq!(block.block.as_deref(), Some("run the tests"));
        let asked = json!({"hookSpecificOutput": {"decision": {"behavior": "deny", "message": "not today"}}});
        assert_eq!(said("PermissionRequest", asked).block.as_deref(), Some("not today"));
    }

    /// CC-621, CC-635, CC-638
    #[test]
    fn plain_output_is_context_only_where_it_should_be() {
        assert_eq!(read(ended(0, "branch: x\n", ""), &hook("SessionStart")).context, ["branch: x"]);
        assert_eq!(read(ended(0, "noise", ""), &hook("PreToolUse")), Said::default());
    }

    #[test]
    fn the_strictest_word_wins() {
        let mut said = Said { permission: Some(Permission::Ask), ..Said::default() };
        said.add(Said { permission: Some(Permission::Allow), block: Some("a".into()), ..Said::default() });
        said.add(Said { block: Some("b".into()), ..Said::default() });
        assert_eq!((said.permission, said.block.as_deref()), (Some(Permission::Ask), Some("a\nb")));
    }
}
