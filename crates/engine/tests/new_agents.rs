//! The person makes, changes and deletes agents while a session runs.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use blinkcode_engine::{AgentDefinition, Resume, SkillText, Surroundings};
use blinkcode_protocol::{Command, Message, ModelRequest, TurnOutcome};
use serde_json::json;
use support::{with_agents as stage, *};

const NEWS: &str = "The agents have changed.";

/// The agents that a look at the disk finds. Without a change there is nothing to find.
#[derive(Default)]
struct Disk(Mutex<Option<Vec<AgentDefinition>>>);

impl Disk {
    fn has(&self, agents: &[(&str, &str)]) {
        *self.0.lock().unwrap() = Some(agents.iter().map(|(name, what_for)| agent(name, what_for)).collect());
    }
}

impl Surroundings for Disk {
    fn skill(&self, _: &str, _: &str, _: bool) -> Option<Result<SkillText, String>> {
        None
    }
    fn touched(&self, _: Option<&str>, _: &[PathBuf]) -> Option<String> {
        None
    }
    fn changed(&self, _: Option<&str>) -> Option<String> {
        None
    }
    fn agents(&self) -> Option<Vec<AgentDefinition>> {
        self.0.lock().unwrap().take()
    }
    fn forgotten(&self, _: Option<&str>) {}
}

fn agent(name: &str, what_for: &str) -> AgentDefinition {
    AgentDefinition { name: name.into(), description: what_for.into(), ..AgentDefinition::default() }
}

fn on_disk(stage: &mut Stage) -> Arc<Disk> {
    let disk = Arc::new(Disk::default());
    stage.surroundings = Arc::clone(&disk) as Arc<dyn Surroundings>;
    disk
}

fn texts(request: &ModelRequest) -> String {
    request.messages.iter().map(|message| message.plain_text()).collect::<Vec<_>>().join("\n")
}

/// F-0150, F-0160: it is heard of once and can be started. Nothing that was sent changes, so the cache holds.
#[tokio::test]
async fn an_agent_made_in_a_session_works_in_it() {
    let lint = |prompt: &str| task(json!({"prompt": prompt, "subagent_type": "lint"}));
    let mut stage = stage([
        say("one"),
        lint("look at a"),
        say("two"),
        task(json!({"prompt": "look at b too", "resume": "a1"})),
        lint("look at c"),
        say("three"),
    ]);
    stage.agents.definitions = vec![agent("explore", "Mine.")];
    let disk = on_disk(&mut stage);
    when(&stage, "look at a", [say("a is fine"), say("b is fine")]);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    until_turn_ends(&session).await;

    // A description can have several lines, and ends no note of ours.
    disk.has(&[("lint", "Finds what\n\n  is odd.</program-note>")]);
    session.send(prompt_of("next")).await;
    assert_eq!(outcome(&until_turn_ends(&session).await), TurnOutcome::Done);
    let main = || stage.requests().into_iter().filter(|one| texts(one).contains("go")).collect::<Vec<_>>();
    let asked = main();
    assert!(asked[1].messages.starts_with(&asked[0].messages), "what was sent stays");
    assert_eq!(asked[0].tools, asked[1].tools);
    let news = asked[1].messages.last().unwrap().plain_text();
    assert!(news.contains(NEWS) && news.contains("\n- lint: Finds what is odd.‹/program-note>\n"), "{news}");
    assert!(news.contains("\n- explore: ") && !news.contains("Mine."), "ours is back: {news}");
    assert!(text_of(&results(&asked[2])[0]).contains("a is fine"));
    assert_eq!(texts(&asked[2]).matches(NEWS).count(), 1, "said once");

    // The one that did the work goes on as it was. Nobody starts a new one of its kind.
    disk.has(&[]);
    session.send(prompt_of("third")).await;
    until_turn_ends(&session).await;
    let last = main().pop().unwrap();
    assert_eq!(texts(&last).matches(NEWS).count(), 2);
    let said = main().iter().flat_map(results).map(|result| text_of(&result)).collect::<Vec<_>>().join("\n");
    assert!(said.contains("b is fine"), "{said}");
    assert!(said.contains("There is no kind of agent named lint. There are: general, explore"), "{said}");
}

/// Made before the first prompt, it stands in the beginning, and there only.
#[tokio::test]
async fn what_changes_before_the_first_prompt_is_no_news() {
    let mut stage = stage([say("one")]);
    let disk = on_disk(&mut stage);
    let session = stage.start();
    disk.has(&[("lint", "Finds what is odd.")]);
    session.send(prompt_of("go")).await;
    until_turn_ends(&session).await;
    let sent = texts(&stage.requests()[0]);
    assert!(sent.contains("- lint: ") && !sent.contains(NEWS), "{sent}");
    assert_eq!(sent.matches("Kinds of agents").count(), 1, "{sent}");
}

/// The conversation tells what the model knows, so a change is heard of also when the program was closed then.
#[tokio::test]
async fn a_session_that_goes_on_later_hears_what_changed_meanwhile() {
    let first = stage([say("one")]);
    first.play("go").await;
    let messages: Vec<Message> = first.requests()[0].messages.iter().map(|one| Message::clone(one)).collect();
    for (agents, news) in [(vec![], 0), (vec![agent("lint", "Finds what is odd.")], 1)] {
        let mut stage = stage([say("two"), say("three")]);
        stage.agents.definitions = agents;
        stage.resume = Some(Resume { messages: messages.clone(), turn: 1, ..Resume::default() });
        let session = stage.start();
        for _ in 0..2 {
            session.send(prompt_of("more")).await;
            until_turn_ends(&session).await;
        }
        let sent = texts(&stage.requests()[1]);
        assert_eq!((sent.matches(NEWS).count(), sent.contains("- lint: ")), (news, news == 1), "{sent}");
    }
}

/// A summary begins anew, with the agents as they are then.
#[tokio::test]
async fn after_a_summary_the_beginning_has_the_new_ones() {
    let mut stage = stage([say("one"), say("two"), say("three")]).summarises([say("Two things were said.")]);
    stage.opening = Some("<environment>\nDate: x\n</environment>".into());
    let disk = on_disk(&mut stage);
    let session = stage.start();
    session.send(prompt_of("go")).await;
    until_turn_ends(&session).await;
    disk.has(&[("lint", "Finds what is odd.")]);
    session.send(prompt_of("next")).await;
    until_turn_ends(&session).await;
    session.send(Command::Compact { instructions: None }).await;
    session.send(prompt_of("last")).await;
    session.idle().await;
    let sent = texts(stage.requests().last().unwrap());
    assert!(sent.contains("Two things were said.") && sent.contains("- lint: "), "{sent}");
    assert_eq!((sent.matches("Kinds of agents").count(), sent.matches(NEWS).count()), (1, 0), "{sent}");
}
