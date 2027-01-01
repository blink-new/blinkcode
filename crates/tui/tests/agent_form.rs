//! Making, changing and deleting agents on the page of `/agents`.

mod support;

use std::path::PathBuf;

use blinkcode_protocol::Command;
use blinkcode_tui::{
    AgentCopy, AgentFile, AgentFolder, AgentFolders, AgentOf, AgentOrder, AgentRow, AgentWords, AgentsNow,
    Choice, Code, Effect, Input, Key, Model,
};
use serde_json::json;
use support::*;

fn folder(shown: &str) -> AgentFolder {
    AgentFolder { path: PathBuf::from(shown.replace('~', "/home/me")), shown: shown.into() }
}

fn words(name: &str) -> AgentWords {
    AgentWords {
        name: name.into(),
        about: "Reviews a change.".into(),
        prompt: "Read the change.\nName each fault.".into(),
        ..AgentWords::default()
    }
}

fn mine(words: AgentWords) -> AgentRow {
    let file = format!("~/.claude/agents/{}.md", words.name);
    AgentRow {
        name: words.name.clone(),
        about: words.about.clone(),
        whose: AgentOf::Mine,
        at: Some(AgentFile {
            path: PathBuf::from(file.replace('~', "/home/me")),
            text: Some("---\n".into()),
            words: Some(words),
            is_for_project: false,
        }),
        file: Some(file),
        ..AgentRow::default()
    }
}

fn now(rows: Vec<AgentRow>) -> AgentsNow {
    let folders = AgentFolders {
        mine: [folder("~/.claude/agents"), folder("~/.blinkcode/agents")],
        project: Some([folder(".claude/agents"), folder(".blinkcode/agents")]),
    };
    AgentsNow { rows, folders }
}

fn on_the_page(rows: Vec<AgentRow>) -> Person {
    let mut person = Person::new();
    person.size = (90, 30);
    person.types("/agents");
    person.press(Code::Enter);
    person.app.take_effects();
    person.app.show_kinds(now(rows));
    person.screen();
    person
}

/// Enter, once the page could be read.
fn enter(person: &mut Person) -> String {
    person.waits(1_000);
    person.press(Code::Enter)
}

/// Goes to this row of the form and opens it.
fn goes_to(person: &mut Person, row: &str) -> String {
    for _ in 0..12 {
        let screen = person.press(Code::Up);
        if screen.lines().any(|line| line.contains("›") && line.contains("Name")) {
            break;
        }
    }
    for _ in 0..12 {
        if person.screen().lines().any(|line| line.contains('›') && line.contains(row)) {
            return enter(person);
        }
        person.press(Code::Down);
    }
    panic!("no row {row}: {}", person.screen());
}

/// A new one, without a draft.
fn by_hand(person: &mut Person) -> String {
    let begin = person.types("n");
    assert!(begin.contains("Describe it") && begin.contains("Write it yourself"), "{begin}");
    person.press(Code::Down);
    enter(person)
}

fn writes(person: &mut Person, row: &str, text: &str) -> String {
    goes_to(person, row);
    person.types(text);
    person.press(Code::Enter)
}

fn orders(person: &mut Person) -> Vec<AgentOrder> {
    let effects = person.app.take_effects().into_iter();
    effects
        .filter_map(|effect| if let Effect::ChangeAgents(order) = effect { Some(order) } else { None })
        .collect()
}

/// F-0160: every part has its row, and the file is named before anything is written.
#[test]
fn a_new_agent_is_written_by_hand() {
    let mut person = on_the_page(Vec::new());
    let form = by_hand(&mut person);
    assert!(form.contains("New agent") && form.contains("~/.claude/agents/name.md"), "{form}");
    let missing = goes_to(&mut person, "Write it");
    assert!(missing.contains("It needs a name") && orders(&mut person).is_empty(), "{missing}");

    let form = writes(&mut person, "Name", "Code Reviewer");
    assert!(form.contains("~/.claude/agents/code-reviewer.md"), "{form}");
    writes(&mut person, "What for", "Reviews a change.");
    goes_to(&mut person, "Told");
    person.types("Read it.");
    person.press(Key { shift: true, ..Key::new(Code::Enter) });
    person.app.input(Input::Paste("Name each fault.\nBe short.".into()));
    let form = person.press(Code::Enter);
    assert!(form.contains("3 lines, below") && form.contains("Name each fault."), "{form}");

    let tools = goes_to(&mut person, "Tools");
    assert!(tools.contains("Only reading") && tools.contains("run commands"), "{tools}");
    person.press(Code::Down);
    let form = enter(&mut person);
    assert!(form.contains("Only reading") && form.contains("New agent"), "{form}");
    let form = goes_to(&mut person, "For");
    assert!(form.contains("Everybody in this project") && form.contains("with your next commit"), "{form}");
    goes_to(&mut person, "Write it");
    let orders = orders(&mut person);
    let [AgentOrder::Add { words, file, is_for_project: true }] = &orders[..] else { panic!("{orders:?}") };
    assert_eq!((file, &*words.name), (&PathBuf::from(".claude/agents/code-reviewer.md"), "code-reviewer"));
    assert_eq!(words.prompt, "Read it.\nName each fault.\nBe short.");
    assert_eq!(words.tools.as_ref().map(Vec::len), Some(5));
    assert!(!words.tools.as_ref().is_some_and(|tools| tools.contains(&"Bash".to_owned())));

    // What is wrong stands on the form, and nothing of it is lost.
    person.app.agents_changed(orders[0].clone(), now(Vec::new()), Err("There is an agent already".into()));
    let form = person.screen();
    assert!(form.contains("There is an agent already") && form.contains("code-reviewer"), "{form}");
    person.app.agents_changed(orders[0].clone(), now(vec![mine(words.clone())]), Ok(()));
    let list = person.screen();
    assert!(
        list.contains("Yours") && list.contains("code-reviewer") && !list.contains("New agent"),
        "{list}"
    );
}

/// Esc in a part keeps it. On the form it takes a second one, because what was written there would be gone.
#[test]
fn esc_throws_nothing_away_at_once() {
    let mut person = on_the_page(vec![mine(words("critic"))]);
    by_hand(&mut person);
    goes_to(&mut person, "What for");
    person.types("Looks.");
    assert!(person.press(Code::Escape).contains("Looks."));
    let asked = person.press(Code::Escape);
    assert!(asked.contains("esc again throws away") && asked.contains("New agent"), "{asked}");
    let list = person.press(Code::Escape);
    assert!(list.contains("critic") && !list.contains("New agent"), "{list}");
    // One that nobody wrote in just closes.
    person.types("n");
    assert!(!person.press(Code::Escape).contains("New agent"));
}

#[test]
fn one_is_changed_deleted_and_put_back() {
    let row = mine(words("critic"));
    let mut person = on_the_page(vec![row.clone()]);
    let form = person.types("e");
    assert!(form.contains("Change agent") && !form.contains("Name   "), "a file keeps its name: {form}");
    enter(&mut person);
    person.press(Key { ctrl: true, ..Key::new(Code::Char('u')) });
    person.types("Finds faults.");
    person.press(Code::Enter);
    for _ in 0..4 {
        person.press(Code::Down);
    }
    enter(&mut person);
    let orders_now = orders(&mut person);
    let [AgentOrder::Change { words: after, .. }] = &orders_now[..] else { panic!("{orders_now:?}") };
    assert_eq!(*after, AgentWords { about: "Finds faults.".into(), ..words("critic") });
    person.app.agents_changed(orders_now[0].clone(), now(vec![row.clone()]), Ok(()));
    person.screen();

    let asked = person.types("d");
    assert!(asked.contains("d again deletes ~/.claude/agents/critic.md"), "{asked}");
    assert!(orders(&mut person).is_empty());
    person.types("d");
    let delete = AgentOrder::Delete(Box::new(row.clone()));
    assert_eq!(orders(&mut person), std::slice::from_ref(&delete));
    person.app.agents_changed(delete, now(Vec::new()), Ok(()));
    let list = person.screen();
    assert!(list.contains("Deleted: critic") && list.contains("u put back"), "{list}");
    person.types("u");
    let back = AgentOrder::PutBack(Box::new(row.clone()));
    assert_eq!(orders(&mut person), std::slice::from_ref(&back));
    person.app.agents_changed(back, now(vec![row]), Ok(()));
    let list = person.screen();
    assert!(!list.contains("Deleted") && list.contains("critic"), "{list}");
}

/// One of a plugin can't be changed, and a copy of it can. What would run with it stays out, and that is said.
#[test]
fn a_copy_says_what_it_leaves_out() {
    let copy = AgentCopy { words: words("linter"), left_out: vec!["hooks".into(), "MCP servers".into()] };
    let of_plugin = AgentRow {
        name: "tidy:linter".into(),
        whose: AgentOf::Plugin("tidy".into()),
        copy: Some(copy),
        ..AgentRow::default()
    };
    let mut person = on_the_page(vec![of_plugin]);
    let list = person.screen();
    assert!(list.contains("c own copy") && !list.contains("e change") && !list.contains("delete"), "{list}");
    for letter in ["e", "d", "o"] {
        person.types(letter);
    }
    assert!(person.app.take_effects().is_empty());
    let form = person.types("c");
    assert!(
        form.contains("linter.md") && form.contains("The copy has no hooks and no MCP servers"),
        "{form}"
    );
}

/// A file that only an editor can mend is opened there, and the page has what was written.
#[test]
fn a_broken_file_opens_in_the_editor() {
    let good = mine(words("critic"));
    let file = AgentFile { words: None, ..good.at.clone().unwrap_or_default() };
    let broken = AgentRow { at: Some(file.clone()), problem: Some("Line 2: no".into()), ..good.clone() };
    let mut person = on_the_page(vec![broken]);
    let list = person.screen();
    assert!(list.contains("Line 2: no") && !list.contains("e change"), "{list}");
    person.types("o");
    assert_eq!(person.app.take_effects(), [Effect::EditFile(file.path), Effect::Kinds]);
    person.app.show_kinds(now(vec![good]));
    assert!(person.screen().contains("Reviews a change."));
}

/// A few letters are enough to find a model. Only we know its name, so the file goes into our own folder, and a tool
/// that is taken away leaves the others.
#[test]
fn a_model_and_tools_are_chosen_from_lists() {
    let mut person = on_the_page(Vec::new());
    let listed = |id: &str, name: &str| Choice {
        value: id.into(),
        label: Some(name.into()),
        model: Some(Model { id: id.into(), name: name.into(), ..Model::default() }),
        ..Choice::default()
    };
    let models = vec![listed("deep/flash-4", "Deep Flash 4"), listed("moon/k3", "Kimi K3")];
    person.app.set_models(models, false);
    by_hand(&mut person);
    let all = goes_to(&mut person, "Model");
    assert!(all.contains("Deep Flash 4") && all.contains("Kimi K3"), "{all}");
    let few = person.types("kimi");
    assert!(!few.contains("Deep Flash 4") && few.contains("moon/k3"), "{few}");
    person.press(Code::Down);
    let form = person.press(Code::Enter);
    assert!(form.contains("moon/k3") && form.contains("~/.blinkcode/agents/name.md"), "{form}");
    assert!(form.contains("only Blink Code can use it"), "{form}");

    goes_to(&mut person, "Tools");
    for _ in 0..7 {
        person.press(Code::Down);
    }
    let ticks = enter(&mut person);
    assert!(ticks.contains("○ Bash") && ticks.contains("✓ Write"), "{ticks}");
    let form = person.press(Code::Escape);
    assert!(form.contains("Read, Glob, Grep, Edit, Write, WebFetch, WebSearch"), "{form}");
}

/// A sentence is enough. The draft stands on the form like words of the person's own, and is written only after that.
#[test]
fn a_model_writes_a_draft_when_it_is_asked() {
    let mut person = on_the_page(vec![mine(words("critic"))]);
    let asks = |person: &mut Person, text: &str| {
        person.types(text);
        person.press(Code::Enter);
        let commands = person.app.take_commands();
        let [Command::Draft { question }] = &commands[..] else { panic!("{commands:?}") };
        question.clone()
    };
    let drafted = |person: &mut Person, question: &str, answer: &str, is_error: bool| {
        person.sees(
            None,
            json!({"type": "drafted", "question": question, "answer": answer, "is_error": is_error}),
        );
        person.screen()
    };
    person.types("n");
    let asks_for_it = enter(&mut person);
    assert!(asks_for_it.contains("enter write a draft"), "{asks_for_it}");
    assert!(person.app.take_commands().is_empty(), "nobody asked yet");
    let question = asks(&mut person, "Checks links.");
    assert!(question.contains("Checks links.") && question.contains("critic"), "{question}");
    let waits = person.screen();
    assert!(waits.contains("Your model writes a draft") && waits.contains("Checks links."), "{waits}");

    // An answer that came too late, or to something else, changes nothing.
    assert!(drafted(&mut person, "other", "{}", false).contains("writes a draft"));
    let again = person.press(Code::Escape);
    assert!(again.contains("Checks links.") && !again.contains("writes a draft"), "{again}");
    let ended = Command::Draft { question: String::new() };
    assert_eq!(person.app.take_commands(), [ended], "nobody waits for it any more, and a turn goes on");
    let good = r#"{"name": "link checker", "description": "Checks the links.", "tools": ["Read", "Fly"],
                   "prompt": "Open each link.\nList the broken ones."}"#;
    assert!(!drafted(&mut person, &question, good, false).contains("link-checker"));

    let question = asks(&mut person, " Often.");
    let why = drafted(&mut person, &question, "There is no answer: no credits.", true);
    assert!(why.contains("no credits") && why.contains("Checks links. Often."), "{why}");
    let question = asks(&mut person, "");
    let form = drafted(&mut person, &question, good, false);
    for words in
        ["link-checker", "Checks the links.", "List the broken ones.", "no such tool: Fly", "link-checker.md"]
    {
        assert!(form.contains(words), "{words}: {form}");
    }
    assert!(orders(&mut person).is_empty(), "it was only shown");
    goes_to(&mut person, "Write it");
    assert!(
        matches!(&orders(&mut person)[..], [AgentOrder::Add { words, .. }] if words.name == "link-checker")
    );
}

/// For the eyes: `LOOK=1 cargo nextest run -E 'test(how_the_form_looks)' --no-capture`.
#[test]
fn how_the_form_looks() {
    let of_plugin = AgentRow {
        name: "tidy:linter".into(),
        about: "Keeps the code tidy.".into(),
        whose: AgentOf::Plugin("tidy".into()),
        ..AgentRow::default()
    };
    let mut person = on_the_page(vec![mine(words("critic")), of_plugin]);
    let mut screens = vec![person.screen(), person.types("n")];
    person.press(Code::Down);
    screens.push(enter(&mut person));
    writes(&mut person, "Name", "reviewer");
    goes_to(&mut person, "Told");
    person.types("You review a change.");
    screens.push(person.press(Key { shift: true, ..Key::new(Code::Enter) }));
    screens.push(person.press(Code::Enter));
    screens.push(goes_to(&mut person, "Tools"));
    person.press(Code::Escape);
    screens.push(goes_to(&mut person, "Model"));
    let mut person = on_the_page(Vec::new());
    person.types("n");
    enter(&mut person);
    screens.push(person.types("Checks the links in my documents and lists the broken ones."));
    screens.push(person.press(Code::Enter));
    if std::env::var_os("LOOK").is_some() {
        screens.iter().for_each(|screen| println!("{screen}\n{}", "=".repeat(90)));
    }
}
