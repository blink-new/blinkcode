//! What a hook says: its exit code, its output, and the JSON in it.

use std::path::PathBuf;

use blinkcode_protocol::Masker;
use serde_json::Value;

use super::{Hook, HookAction, given::text_of_output, judge::Verdict, run::Done};

/// What one hook, or all hooks of a moment together, said.
#[derive(Debug, Default, PartialEq)]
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
    /// The hook that said yes.
    pub allowed_by: Option<String>,
    /// Why a hook wants the person to decide.
    pub asks: Option<String>,
    pub updated_input: Option<Value>,
    /// Its own yes doesn't count, and it changed the arguments. So nobody else's yes was for these.
    pub voids_yes: bool,
    /// Put in place of what the tool gave.
    pub updated_output: Option<String>,
    /// Files whose changes a hook wants to hear about from now on.
    pub watch: Option<Vec<PathBuf>>,
    /// The hook itself did not work.
    pub trouble: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Permission {
    Allow,
    Ask,
}

impl Said {
    /// A hook can print anything, also a key of ours it found somewhere.
    pub fn mask(&mut self, masker: &Masker) {
        let all =
            [&mut self.block, &mut self.stop, &mut self.asks, &mut self.updated_output, &mut self.trouble];
        let one = all.into_iter().filter_map(Option::as_mut);
        for text in one.chain(&mut self.context).chain(&mut self.messages) {
            *text = masker.mask(text).into_owned();
        }
    }

    /// Joins what another hook said. The stricter word wins: no before ask before yes.
    pub fn add(&mut self, other: Self) {
        join(&mut self.block, other.block);
        join(&mut self.stop, other.stop);
        self.context.extend(other.context);
        self.messages.extend(other.messages);
        self.permission = self.permission.max(other.permission);
        self.allowed_by = other.allowed_by.or(self.allowed_by.take());
        join(&mut self.asks, other.asks);
        self.updated_input = other.updated_input.or(self.updated_input.take());
        self.voids_yes |= other.voids_yes;
        if self.voids_yes && self.permission == Some(Permission::Allow) {
            self.permission = None;
        }
        self.updated_output = other.updated_output.or(self.updated_output.take());
        self.watch = other.watch.or(self.watch.take());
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
const PLAIN_OUTPUT_IS_CONTEXT: [&str; 4] =
    ["UserPromptSubmit", "UserPromptExpansion", "SessionStart", "PostModelSwitch"];

/// Moments at which a no sends the agent back to work. It can't mend a hook, so one that doesn't
/// work never holds it there.
const NO_IS_MORE_WORK: [&str; 4] = ["Stop", "SubagentStop", "TaskCompleted", "TeammateIdle"];

/// What the answer of a model means at this moment. A yes only means that nothing speaks against
/// it: the rules are asked all the same. No answer is a hook that did not work.
pub(super) fn judged(answer: Result<Verdict, String>, hook: &Hook, goes_on: bool) -> Said {
    let verdict = match answer {
        Ok(verdict) => verdict,
        Err(trouble) => return read(Done::failed(trouble), hook),
    };
    let mut said = Said::default();
    if verdict.ok {
        return said;
    }
    let name = hook.action.name();
    let reason = verdict.reason.unwrap_or_else(|| format!("the answer to “{name}” is no"));
    match hook.event.as_str() {
        "Stop" | "SubagentStop" if verdict.impossible => {
            said.messages.push(format!("The hook `{name}` says that this can't be reached: {reason}"));
        }
        // The question goes to the person all the same, who should know.
        "PermissionRequest" => said.messages.push(format!("The hook `{name}` speaks against it: {reason}")),
        // It was refused already.
        "PermissionDenied" => {}
        "PreToolUse" | "PostToolUse" if !goes_on => {
            said.stop = Some(format!("A hook ended the turn: {reason}"));
            said.block = Some(reason);
        }
        _ => said.block = Some(reason),
    }
    said
}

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
                _ if !output.is_empty() && needs_json(hook) => {
                    said.trouble = Some("its answer is no JSON object".into());
                }
                _ if matches!(hook.action, HookAction::Tool { .. }) => {}
                _ if hook.event == "PreCompact" || PLAIN_OUTPUT_IS_CONTEXT.contains(&hook.event.as_str()) => {
                    said.context.extend((!output.is_empty()).then(|| output.to_owned()));
                }
                _ => {}
            }
            said.trouble.take()
        }
        (None, Some(2)) => {
            // What it prints can add words and reasons. A yes in there is none.
            if let Ok(answer @ Value::Object(_)) = serde_json::from_str::<Value>(done.output.trim()) {
                understand(&answer, hook, &mut said);
                (said.permission, said.updated_input) = (None, None);
            }
            let reason = [done.errors.as_str(), if hook.wakes { &done.output } else { "" }];
            let reason = reason.into_iter().map(str::trim).find(|text| !text.is_empty());
            said.block.get_or_insert_with(|| reason.unwrap_or("a hook said no").to_owned());
            None
        }
        // A script that ends with another code and prints an answer has answered, unless the
        // person wants to rely on it.
        (None, Some(_)) if !hook.must_work && is_answer(&done.output) => {
            if let Ok(answer) = serde_json::from_str(done.output.trim()) {
                understand(&answer, hook, &mut said);
            }
            None
        }
        (None, Some(code)) => Some(format!("it ended with exit code {code}. {}", first_line(&done.errors))),
        (None, None) => Some("it was ended by the system".into()),
    };
    if let Some(trouble) = trouble {
        let name = hook.action.name();
        // Nobody waits longer for a word about another model, and without it the old one stays.
        let must_answer = done.is_late && hook.event == "PreModelSwitch";
        if must_answer || hook.must_work && !NO_IS_MORE_WORK.contains(&hook.event.as_str()) {
            said.block = Some(format!("The hook `{name}` must work for this, and it failed: {trouble}"));
        } else {
            said.messages.push(format!("The hook `{name}` for {} did not work: {trouble}", hook.event));
        }
        said.trouble = Some(trouble);
    }
    said
}

/// Whether this is a JSON object with a field that means something.
fn is_answer(output: &str) -> bool {
    const FIELDS: [&str; 6] = [
        "continue",
        "decision",
        "hookSpecificOutput",
        "systemMessage",
        "permissionDecision",
        "additionalContext",
    ];
    let Ok(Value::Object(answer)) = serde_json::from_str(output.trim()) else { return false };
    FIELDS.iter().any(|field| answer.contains_key(*field))
}

/// Whether words that are no JSON are no answer. What a tool says to a model may be anything, so
/// that counts only where the hook has to work.
fn needs_json(hook: &Hook) -> bool {
    match hook.action {
        HookAction::Http { .. } => true,
        HookAction::Tool { .. } => hook.must_work,
        _ => false,
    }
}

/// Reads the JSON answer. Fields that mean nothing at this moment are left alone.
fn understand(answer: &Value, hook: &Hook, said: &mut Said) {
    let text = |value: &Value| value.as_str().filter(|text| !text.trim().is_empty()).map(str::to_owned);
    let reason = text(&answer["reason"]);
    if answer["continue"] == Value::Bool(false) {
        said.stop = Some(text(&answer["stopReason"]).unwrap_or_else(|| "A hook ended the turn.".into()));
    }
    said.messages.extend(text(&answer["systemMessage"]));
    match answer["decision"].as_str() {
        Some("block") => said.block = Some(reason.clone().unwrap_or_else(|| "a hook said no".into())),
        // The older word, which many scripts still use before a tool.
        Some("approve") if hook.event == "PreToolUse" => said.permission = Some(Permission::Allow),
        _ => {}
    }
    let own = &answer["hookSpecificOutput"];
    said.context.extend(text(&own["additionalContext"]).or_else(|| text(&answer["additionalContext"])));
    let why = text(&own["permissionDecisionReason"]).or(reason);
    match own["permissionDecision"].as_str().or(answer["permissionDecision"].as_str()) {
        Some("deny") => said.block = Some(why.unwrap_or_else(|| "a hook said no".into())),
        Some("allow") => said.permission = Some(Permission::Allow),
        // Nobody can answer later in the same run, so `defer` asks now.
        Some("ask" | "defer") => (said.permission, said.asks) = (Some(Permission::Ask), why),
        _ => {}
    }
    let decision = &own["decision"];
    match decision["behavior"].as_str() {
        Some("deny") => {
            let why = text(&decision["message"]).unwrap_or_else(|| "a hook said no".into());
            if decision["interrupt"] == true {
                said.stop = Some(format!("A hook ended the turn: {why}"));
            }
            said.block = Some(why);
        }
        Some("allow") => said.permission = Some(Permission::Allow),
        _ => {}
    }
    said.updated_input =
        [&own["updatedInput"], &decision["updatedInput"]].into_iter().find(|v| v.is_object()).cloned();
    if let ("SessionStart" | "CwdChanged" | "FileChanged", Some(paths)) =
        (hook.event.as_str(), own["watchPaths"].as_array())
    {
        said.watch = Some(paths.iter().filter_map(|path| path.as_str().map(PathBuf::from)).collect());
    }
    if hook.event == "PostToolUse" {
        let outputs = ["updatedToolOutput", "updatedMCPToolOutput"];
        said.updated_output = outputs.iter().find_map(|name| text_of_output(&own[*name]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HookCommand, StartHook, Started};
    use serde_json::json;
    use std::sync::Arc;

    struct Check;

    #[async_trait::async_trait]
    impl HookCommand for Check {
        fn shown(&self) -> String {
            "check".into()
        }

        async fn start(&self, _: StartHook<'_>) -> Result<Started, String> {
            Err("only its answers are read here".into())
        }
    }

    fn hook(event: &str) -> Hook {
        Hook {
            event: event.into(),
            matcher: None,
            condition: None,
            action: HookAction::Command(Arc::new(Check)),
            timeout: None,
            in_background: false,
            wakes: false,
            must_work: false,
            once: false,
            status: None,
            env: Vec::new(),
            is_own: true,
            may_allow: true,
        }
    }

    fn ended(code: i32, output: &str, errors: &str) -> Done {
        Done { exit_code: Some(code), output: output.into(), errors: errors.into(), ..Done::default() }
    }

    /// CC-618
    #[test]
    fn exit_codes_mean_yes_no_and_did_not_work() {
        assert_eq!(read(ended(0, "", "noise"), &hook("PreToolUse")), Said::default());
        let no = read(ended(2, "", "use make\n"), &hook("PreToolUse"));
        assert_eq!((no.block.as_deref(), no.trouble), (Some("use make"), None));
        let broken = read(ended(1, "", "line 3: oops\nmore"), &hook("PreToolUse"));
        assert_eq!(broken.block, None);
        assert!(broken.messages[0].contains("exit code 1. line 3: oops"));
    }

    /// CC-623
    #[test]
    fn a_hook_that_must_work_blocks_when_it_fails() {
        let strict = Hook { must_work: true, ..hook("PreToolUse") };
        assert!(read(ended(127, "", "not found"), &strict).block.unwrap().contains("must work"));
        assert!(read(Done::failed("it took longer than 1 s"), &strict).block.is_some());
        assert!(read(ended(0, "{broken", ""), &strict).block.is_some());
        assert!(read(ended(0, "{broken", ""), &hook("PreToolUse")).block.is_none());
        // The agent can't mend a hook, so it isn't sent back to work for one.
        let at_the_end = Hook { must_work: true, ..hook("Stop") };
        let said = read(ended(127, "", "not found"), &at_the_end);
        assert_eq!((said.block, said.messages.len()), (None, 1));
    }

    /// CC-614, CC-617: what a web address says must be JSON. What a tool says may be anything, and
    /// means nothing then.
    #[test]
    fn words_of_an_address_or_a_tool_are_no_answer() {
        let http = HookAction::Http { url: "check".into(), headers: Vec::new() };
        let tool = HookAction::Tool { server: "s".into(), tool: "t".into(), input: Value::Null };
        let of = |action: &HookAction, must_work| Hook {
            action: action.clone(),
            must_work,
            ..hook("UserPromptSubmit")
        };
        let said = |hook: Hook| read(ended(0, "all fine", ""), &hook);
        assert!(said(of(&http, false)).trouble.is_some() && said(of(&http, true)).block.is_some());
        assert_eq!(said(of(&tool, false)), Said::default());
        assert!(said(of(&tool, true)).block.is_some());
        assert_eq!(read(ended(0, "", ""), &of(&http, true)), Said::default());
    }

    /// CC-615, CC-616: what a no means depends on the moment. A yes never lets anything through
    /// that the rules hold back.
    #[test]
    fn a_no_means_what_the_moment_makes_of_it() {
        let no = |impossible| Verdict { ok: false, reason: Some("not yet".into()), impossible };
        let at = |event: &str, verdict: Verdict, goes_on| judged(Ok(verdict), &hook(event), goes_on);
        let yes = Verdict { ok: true, reason: Some("fine".into()), impossible: false };
        assert_eq!(at("PreToolUse", yes, false), Said::default());

        let ends = at("PreToolUse", no(false), false);
        assert!(ends.block.as_deref() == Some("not yet") && ends.stop.is_some());
        let goes_on = at("PostToolUse", no(false), true);
        assert!(goes_on.block.is_some() && goes_on.stop.is_none());
        assert!(at("PostToolUseFailure", no(false), false).stop.is_none());

        assert!(at("Stop", no(false), false).block.is_some());
        let never = at("Stop", no(true), false);
        assert_eq!((never.block, never.messages.len()), (None, 1), "going on would be of no use");
        assert!(at("PreToolUse", no(true), false).block.is_some());

        let asked = at("PermissionRequest", no(false), false);
        assert_eq!((asked.block, asked.permission, asked.messages.len()), (None, None, 1));
        assert_eq!(at("PermissionDenied", no(false), false), Said::default());

        let unclear =
            |must_work| judged(Err("unclear".into()), &Hook { must_work, ..hook("PreToolUse") }, true);
        assert!(unclear(true).block.is_some());
        assert_eq!((unclear(false).block, unclear(false).messages.len()), (None, 1));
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

    /// CC-618, CC-629: the words of a script count beside its exit code, and never as a yes when it
    /// says no.
    #[test]
    fn an_answer_counts_beside_the_exit_code() {
        let yes = json!({"hookSpecificOutput": {"permissionDecision": "allow", "additionalContext": "note",
            "updatedInput": {"command": "ls"}}})
        .to_string();
        let no = read(ended(2, &yes, "use make"), &hook("PreToolUse"));
        assert_eq!((no.block.as_deref(), no.permission, no.updated_input), (Some("use make"), None, None));
        assert_eq!(no.context, ["note"]);
        let deny = json!({"decision": "block", "reason": "not on main"}).to_string();
        assert_eq!(read(ended(2, &deny, "noise"), &hook("PreToolUse")).block.as_deref(), Some("not on main"));

        let odd = read(ended(1, &deny, "noise"), &hook("PreToolUse"));
        assert_eq!((odd.block.as_deref(), odd.trouble), (Some("not on main"), None));
        let strict = Hook { must_work: true, ..hook("PreToolUse") };
        assert!(read(ended(1, &yes, ""), &strict).block.unwrap().contains("must work"));
        assert!(read(ended(1, "{}", ""), &hook("PreToolUse")).trouble.is_some());

        let old = json!({"decision": "approve"}).to_string();
        assert_eq!(read(ended(0, &old, ""), &hook("PreToolUse")).permission, Some(Permission::Allow));
        assert_eq!(read(ended(0, &old, ""), &hook("Stop")), Said::default());
        let wakes = Hook { wakes: true, ..hook("PostToolUse") };
        assert_eq!(read(ended(2, "2 tests fail", ""), &wakes).block.as_deref(), Some("2 tests fail"));
        assert_eq!(
            read(ended(2, "2 tests fail", ""), &hook("Stop")).block.as_deref(),
            Some("a hook said no")
        );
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
