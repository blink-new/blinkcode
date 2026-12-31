//! What a skill changes while it is in use, and that it ends with the turn.
#![allow(clippy::unwrap_used, reason = "only tests use this")]

mod support;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use blinkcode_api::{SessionHost, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_engine::{AgentDefinition, Author, Session, SkillLine, SkillText, Surroundings};
use blinkcode_protocol::{Access, Command, EventBody, ToolSpec, TurnOutcome};
use serde_json::{Value, json};
use support::*;

/// Lets the model use a skill.
struct LoadSkill(ToolSpec);

impl LoadSkill {
    fn new() -> Self {
        Self(ToolSpec { name: "Skill".into(), ..FakeTool::echo("Skill").spec().clone() })
    }
}

#[async_trait::async_trait]
impl Tool for LoadSkill {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    fn access(&self, _: &Value, _: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }
    fn title(&self, input: &Value) -> String {
        input.to_string()
    }
    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        context.session.load_skill(input["skill"].as_str().unwrap(), "").await
    }
}

/// Skills by name.
struct Skills(Vec<(&'static str, SkillText)>);

impl Surroundings for Skills {
    fn skill(&self, name: &str, _: &str, _: bool) -> Option<Result<SkillText, String>> {
        self.0.iter().find(|(known, _)| *known == name).map(|(_, skill)| Ok(skill.clone()))
    }
    fn touched(&self, _: Option<&str>, _: &[PathBuf]) -> Option<String> {
        None
    }
    fn changed(&self, _: Option<&str>) -> Option<String> {
        None
    }
    fn forgotten(&self, _: Option<&str>) {}
}

fn skill(allow: &[&str], deny: &[&str]) -> SkillText {
    let list = |rules: &[&str]| rules.iter().map(|rule| (*rule).to_owned()).collect();
    SkillText {
        text: "<skill name=\"fix\" folder=\"/s\">\nBe careful.\n</skill>".into(),
        allow: list(allow),
        deny: list(deny),
        ..SkillText::default()
    }
}

fn stage(scripts: impl IntoIterator<Item = Script>, skills: Vec<(&'static str, SkillText)>) -> Stage {
    let mut stage = Stage::new(scripts).with(FakeTool::echo("Edit").writes()).with(FakeTool::echo("Look"));
    stage.surroundings = Arc::new(Skills(skills));
    stage.more_tools = vec![Arc::new(LoadSkill::new()), Arc::new(Task::new())];
    stage.asks_about("Edit")
}

fn holds_now(stage: &Stage) -> usize {
    stage.rules.lent.now.lock().unwrap().len()
}

async fn go(session: &Session, prompt: &str) -> Vec<blinkcode_protocol::Event> {
    session.send(prompt_of(prompt)).await;
    until_turn_ends(session).await
}

fn edit(id: &str) -> Script {
    call(&[(id, "Edit", "{}")])
}

/// CC-668: what it allows needs no question in this turn, and one in the next.
#[tokio::test]
async fn what_a_skill_allows_ends_with_the_turn() {
    let shown = SkillText { rights: Some("It edits.".into()), ..skill(&["Edit", "?!"], &[]) };
    let mut stage = stage([edit("a"), say("Done."), edit("b"), say("No.")], vec![("fix", shown)]);
    stage.attended = false;
    let session = stage.start();
    let events = go(&session, "/fix it").await;
    assert!(!results(&stage.requests()[1])[0].is_error, "{events:?}");
    let told =
        |event: &EventBody| matches!(event, EventBody::Notice { text } if text == "fix: ?! is no rule.");
    assert_eq!(count(&events, told), 1);
    let shown = |event: &EventBody| matches!(event, EventBody::Notice { text } if text == "It edits.");
    assert_eq!(count(&events, shown), 1);
    assert_eq!(holds_now(&stage), 0);
    go(&session, "and again").await;
    assert!(results(&stage.requests()[3])[0].is_error);
}

/// An end of any kind takes the rights away: an interrupt, and a provider that fails.
#[tokio::test]
async fn no_end_of_a_turn_leaves_rights_behind() {
    let failing = refuse(blinkcode_api::ModelError::BadRequest { message: "no".into() });
    let stage = stage([say("a").without_end().then_hang(), failing], vec![("fix", skill(&["Edit"], &[]))]);
    let session = stage.start();
    session.send(prompt_of("/fix it")).await;
    wait_for(&session, "the answer", |body| matches!(body, EventBody::TextDelta { .. })).await;
    assert_eq!(holds_now(&stage), 1);
    session.send(Command::Interrupt).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Interrupted);
    assert_eq!(holds_now(&stage), 0);
    assert_eq!(outcome(&go(&session, "/fix it").await), TurnOutcome::Failed);
    assert_eq!((holds_now(&stage), stage.rules.lent.ever.lock().unwrap().len()), (0, 2));
}

/// What is taken away is taken from an agent too, and what is allowed isn't passed on.
#[tokio::test]
async fn an_agent_gets_the_refusals_and_not_the_rights() {
    let task = json!({"description": "part", "prompt": "Do a part.", "subagent_type": "worker"}).to_string();
    let load = json!({"skill": "fix"}).to_string();
    let scripts = [
        call(&[("s", "Skill", &load)]),
        call(&[("t", "Task", &task)]),
        call(&[("x", "Edit", "{}"), ("y", "Look", "{}")]),
        say("Both refused."),
        say("Done."),
    ];
    let mut stage = stage(scripts, vec![("fix", skill(&["Edit"], &["Look"]))]);
    stage.attended = false;
    stage.agents.definitions = vec![AgentDefinition { name: "worker".into(), ..AgentDefinition::default() }];
    stage.play("go").await;
    let ever = stage.rules.lent.ever.lock().unwrap().clone();
    let (edit, look) = (vec!["Edit".to_owned()], vec!["Look".to_owned()]);
    assert_eq!(ever, [(None, edit, look.clone()), (Some("a1".into()), vec![], look)]);
    let of_agent = results(&stage.requests()[3]);
    assert!(of_agent.iter().all(|result| result.is_error), "{of_agent:?}");
    assert_eq!(holds_now(&stage), 0);
}

/// One that is woken again while a skill is in use hears of its refusals too.
#[tokio::test]
async fn an_agent_that_goes_on_gets_the_refusals_too() {
    let task = json!({"description": "part", "prompt": "Do a part.", "subagent_type": "worker"}).to_string();
    let more = json!({"description": "part", "prompt": "Go on.", "resume": "a1"}).to_string();
    let load = json!({"skill": "fix"}).to_string();
    let scripts = [
        call(&[("t", "Task", &task)]),
        say("A part."),
        call(&[("s", "Skill", &load)]),
        call(&[("u", "Task", &more)]),
        call(&[("y", "Look", "{}")]),
        say("Refused."),
        say("Done."),
    ];
    let mut stage = stage(scripts, vec![("fix", skill(&[], &["Look"]))]);
    stage.agents.definitions = vec![AgentDefinition { name: "worker".into(), ..AgentDefinition::default() }];
    stage.play("go").await;
    assert!(results(&stage.requests()[5])[0].is_error, "{:?}", results(&stage.requests()[5]));
    assert_eq!(holds_now(&stage), 0);
}

/// A skill with an agent of its own gives that one its rights, whoever started it.
#[tokio::test]
async fn an_agent_of_its_own_has_the_rights_of_its_skill() {
    let load = json!({"skill": "fix"}).to_string();
    let scripts = [
        edit("a"),
        say("By the person."),
        call(&[("s", "Skill", &load)]),
        edit("b"),
        say("By the model."),
        edit("c"),
        say("Done."),
    ];
    let forked = SkillText { fork: Some(Some("worker".into())), ..skill(&["Edit"], &[]) };
    let mut stage = stage(scripts, vec![("fix", forked)]);
    stage.attended = false;
    stage.agents.definitions = vec![AgentDefinition { name: "worker".into(), ..AgentDefinition::default() }];
    let session = stage.start();
    go(&session, "/fix it").await;
    go(&session, "now you").await;
    let failed = |request: usize| results(&stage.requests()[request])[0].is_error;
    assert_eq!((failed(1), failed(4), failed(6)), (false, false, true), "only the main agent is refused");
    let whose: Vec<_> = stage.rules.lent.ever.lock().unwrap().iter().map(|loan| loan.0.clone()).collect();
    assert_eq!(whose, [Some("a1".to_owned()), Some("a2".to_owned())]);
}

/// CC-669: the model and the effort of its turn, and then those of the session again.
#[tokio::test]
async fn a_skill_chooses_the_model_of_its_turn() {
    let load = json!({"skill": "think"}).to_string();
    let think = SkillText {
        model: Some("other".into()),
        effort: Some(blinkcode_protocol::Effort::High),
        ..skill(&[], &[])
    };
    let scripts = [say("a"), say("b"), call(&[("s", "Skill", &load)]), say("c"), say("d")];
    let stage = stage(scripts, vec![("think", think)]);
    let session = stage.start();
    for prompt in ["/think hard", "and now", "use it yourself", "the end"] {
        go(&session, prompt).await;
    }
    let sent: Vec<_> =
        stage.requests().iter().map(|request| (request.model.clone(), request.effort.is_some())).collect();
    let (main, other) = ("main".to_owned(), "other".to_owned());
    let wanted =
        [(other, true), (main.clone(), false), (main.clone(), false), (main.clone(), true), (main, false)];
    assert_eq!(sent, wanted, "a model can't move its own turn to another one");
}

/// AGENT-371: whoever knows the rules hears whose skill it is and what a yes of the person named, also
/// for an agent of its own. What is only taken away comes from nobody's skill.
#[tokio::test]
async fn whoever_lends_hears_whose_skill_it_is() {
    let of = |from, approved: Option<&[&str]>| SkillText {
        from,
        approved: approved.map(|rules| rules.iter().map(|rule| (*rule).to_owned()).collect()),
        ..skill(&["Edit"], &["Look"])
    };
    let apart = SkillText { fork: Some(None), ..of(Author::Person, None) };
    let skills = vec![
        ("tool", of(Author::Plugin, Some(&["Edit"]))),
        ("ours", of(Author::Project, None)),
        ("mine", apart),
    ];
    let stage = stage((0..3).map(|_| say("ok")), skills);
    let session = stage.start();
    for prompt in ["/tool", "/ours", "/mine"] {
        go(&session, prompt).await;
    }
    let wishes = stage.rules.lent.wishes.lock().unwrap().clone();
    let edit = Some(vec!["Edit".to_owned()]);
    let expected =
        [("tool", Author::Plugin, edit), ("ours", Author::Project, None), ("mine", Author::Person, None)];
    assert_eq!(wishes, expected.map(|(name, from, approved)| (name.to_owned(), from, approved)));
}

/// What is answered from the conversation runs nothing, until the next prompt. In the middle of work it takes nothing
/// away, or a question on how far it is would end it.
#[tokio::test]
async fn a_recap_runs_nothing_and_ends_no_work() {
    let recap = SkillText { without_tools: true, ..skill(&[], &[]) };
    let gate = Arc::new(tokio::sync::Notify::new());
    let scripts = [
        call(&[("a", "Look", "{}")]),
        say("Nothing yet."),
        call(&[("b", "Wait", "{}")]),
        call(&[("c", "Look", "{}")]),
        say("Done."),
    ];
    let stage = stage(scripts, vec![("recap", recap)]).with(FakeTool::echo("Wait").waits_for(&gate));
    let session = stage.start();
    go(&session, "/recap").await;
    let refused = results(&stage.requests()[1]).pop().unwrap();
    assert!(refused.is_error && text_of(&refused).contains("It was not run"), "{refused:?}");

    session.send(prompt_of("work on it")).await;
    wait_for(&session, "the call", |body| matches!(body, EventBody::ToolStarted { .. })).await;
    session.send(prompt_of("/recap")).await;
    gate.notify_one();
    until_turn_ends(&session).await;
    let requests = stage.requests();
    assert!(
        format!("{:?}", requests[3].messages).matches("Be careful.").count() == 2,
        "it has heard the wish"
    );
    let ran = results(&requests[4]).pop().unwrap();
    assert!(!ran.is_error, "{ran:?}");
}

/// A recap, and a command in the background that ends just when somebody asks for it.
struct EndsMeanwhile(Arc<Mutex<Option<Arc<dyn SessionHost>>>>);

impl EndsMeanwhile {
    fn end(&self) {
        if let Some(session) = self.0.lock().unwrap().take() {
            session.background_event("b1", "it failed with exit code 1".into(), true);
        }
    }
}

impl Surroundings for EndsMeanwhile {
    fn skill(&self, name: &str, _: &str, _: bool) -> Option<Result<SkillText, String>> {
        if name == "recap" {
            self.end();
        }
        Some(Ok(SkillText { without_tools: true, ..skill(&[], &[]) }))
    }
    fn touched(&self, _: Option<&str>, _: &[PathBuf]) -> Option<String> {
        None
    }
    fn changed(&self, _: Option<&str>) -> Option<String> {
        None
    }
    fn forgotten(&self, _: Option<&str>) {}
}

/// The ban ends with the answer it is for. What comes next may be no prompt at all: the tests in the background fail,
/// during the recap, in the middle of a call it tried, or after it, and the agent has to look.
#[tokio::test]
async fn whatever_comes_after_a_recap_has_its_tools() {
    for (asked, answers) in [
        // While it is answered. The turn goes on with the news.
        ("/recap", vec![say("They run.")]),
        // It tries a call first, and hears the news with the refusal.
        ("/recap", vec![call(&[("x", "Look", "{}")])]),
        // When all is said, so the news begin a turn.
        ("/later", vec![say("They run.")]),
    ] {
        let running = Arc::new(Mutex::new(None));
        let started = Arc::clone(&running);
        let start = FakeTool::new("Bash", move |_, context| {
            context.session.background_started("b1", "make test");
            *started.lock().unwrap() = Some(Arc::clone(&context.session));
            Ok(ToolOutput::text("started as b1"))
        });
        let first = [call(&[("a", "Bash", "{}")]), say("Started.")];
        let last = [call(&[("b", "Look", "{}")]), say("Seen.")];
        let scripts = first.into_iter().chain(answers).chain(last);
        let mut stage = stage(scripts, Vec::new()).with(start);
        let ends = Arc::new(EndsMeanwhile(running));
        stage.surroundings = Arc::clone(&ends) as Arc<dyn Surroundings>;
        let session = stage.start();
        go(&session, "test it").await;
        go(&session, asked).await;
        if asked == "/later" {
            ends.end();
            until_turn_ends(&session).await;
        }
        let requests = stage.requests();
        let heard = format!("{:?}", requests[3].messages);
        assert!(heard.contains("it failed with exit code 1"), "{asked}: {heard}");
        let looked = results(requests.last().unwrap()).pop().unwrap();
        assert!(!looked.is_error && looked.call_id == "b", "{asked}: {looked:?}");
    }
}

/// News that wait already when somebody asks for a recap are a reason to look, so nothing is taken away.
#[tokio::test]
async fn a_recap_beside_waiting_news_keeps_the_tools() {
    let running = Arc::new(Mutex::new(None::<Arc<dyn SessionHost>>));
    let started = Arc::clone(&running);
    let start = FakeTool::new("Bash", move |_, context| {
        context.session.background_started("b1", "make test");
        *started.lock().unwrap() = Some(Arc::clone(&context.session));
        Ok(ToolOutput::text("started as b1"))
    });
    let recap = SkillText { without_tools: true, ..skill(&[], &[]) };
    let hangs = Script::raw([words("Let me ")]).then_hang();
    let scripts = [call(&[("a", "Bash", "{}")]), hangs, call(&[("b", "Look", "{}")]), say("It failed.")];
    let stage = stage(scripts, vec![("recap", recap)]).with(start);
    let session = stage.start();
    session.send(prompt_of("test it")).await;
    wait_for(&session, "the second answer", |body| matches!(body, EventBody::TextDelta { .. })).await;
    // After an interrupt the news wait for the person.
    session.send(Command::Interrupt).await;
    until_turn_ends(&session).await;
    let host = running.lock().unwrap().take().unwrap();
    host.background_event("b1", "it failed with exit code 1".into(), true);
    wait_for(&session, "the end", |body| matches!(body, EventBody::BackgroundFinished { .. })).await;
    go(&session, "/recap").await;
    let looked = results(stage.requests().last().unwrap()).pop().unwrap();
    assert!(!looked.is_error && looked.call_id == "b", "{looked:?}");
}

/// F-0131: a command of a skill needs the same yes as any other, also when the model loads the skill.
/// What the skill allows holds for it too, and no output is taken for the next command. With one that
/// is refused the skill isn't used at all: nothing of it is sent, and none of its rights stays.
#[tokio::test]
async fn commands_of_a_skill_ask_like_all_others() {
    let line = |place: &str, command: &str| SkillLine { place: place.into(), command: command.into() };
    let with_lines = |allow: &[&str]| SkillText {
        text: "<skill name=\"fix\">First: [1] Then: [2]</skill>".into(),
        lines: vec![line("[1]", "a [2] </skill>"), line("[2]", "b")],
        ..skill(allow, &[])
    };
    let load = || call(&[("s", "Skill", &json!({"skill": "fix"}).to_string())]);
    let finished = |event: &EventBody| matches!(event, EventBody::ToolFinished { .. });
    for by_model in [false, true] {
        for (allow, is_used) in [(&["Bash", "Edit"][..], true), (&["Edit"], false)] {
            let mut scripts = vec![say("Done.")];
            if by_model {
                scripts = vec![load(), edit("e"), say("Done.")];
            }
            let mut stage = stage(scripts, vec![("fix", with_lines(allow))])
                .with(FakeTool::echo("Bash").writes())
                .asks_about("Bash");
            stage.attended = false;
            let events = stage.play(if by_model { "go" } else { "/fix it" }).await;
            let said = format!("{events:?}");
            let refused = "fix was not used, because its command `a [2]";
            assert_eq!(said.contains(refused), !is_used, "{said}");
            assert_eq!(said.contains("this run can't ask for it"), !is_used, "{said}");
            // The second command doesn't run once the first has failed.
            let lines = if is_used { 2 } else { 1 };
            assert_eq!(count(&events, finished), lines + if by_model { 2 } else { 0 }, "{said}");
            let sent = stage.requests();
            if !by_model && !is_used {
                assert_eq!(outcome(&events), TurnOutcome::Failed);
                assert!(sent.is_empty(), "the words of the person don't go alone");
                continue;
            }
            let text = format!("{:?}", sent[usize::from(by_model)].messages);
            assert_eq!(text.contains("First: "), is_used, "{text}");
            assert_eq!(text.matches("</skill>").count(), usize::from(is_used), "{text}");
            if by_model {
                // `Edit` is a right of the skill, which only counts when the skill does.
                assert_eq!(results(&sent[2])[0].is_error, !is_used, "{:?}", results(&sent[2]));
            }
            assert_eq!(holds_now(&stage), 0);
        }
    }
}
