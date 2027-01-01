//! The lists over the prompt: what stands first in them, and the keys that change what is looked for.

#![allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]

mod support;

use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Choice, Code, CustomCommand, Effect, Model};
use support::*;

const KEYS: &str = "↑↓ move    enter choose    esc back";

fn skill(name: &str) -> CustomCommand {
    CustomCommand {
        name: name.into(),
        also: Vec::new(),
        argument: String::new(),
        description: "Theirs.".into(),
        finds: false,
    }
}

/// The names in the open list, from the top, without what was typed.
fn names(person: &mut Person, typed: &str) -> Vec<String> {
    let screen = person.screen();
    let first = |row: &str| row.split_whitespace().find(|word| word.starts_with('/')).map(str::to_owned);
    screen.lines().filter_map(first).filter(|name| name != typed && name != "/").collect()
}

/// 2K2: a skill of somebody else that begins like one of our commands never takes its place, or Tab and Enter
/// run what nobody asked for. Only the whole name of a skill goes before the beginning of one of ours.
#[test]
fn our_own_commands_stand_first() {
    let mut person = Person::new();
    person.app.set_commands(["docs-page", "docx", "use-models", "release", "mod"].map(skill).to_vec());
    person.types("/doc");
    let screen = person.press(Code::Tab);
    assert!(screen.contains("/doctor"), "{screen}");

    let mut person = Person::new();
    person.app.set_commands(["resume-writer", "research", "redo-all", "mod"].map(skill).to_vec());
    person.types("/re");
    let all = names(&mut person, "/re");
    let is_skill = |name: &String| ["/resume-writer", "/research", "/redo-all"].contains(&name.as_str());
    let first_skill = all.iter().position(is_skill).unwrap_or(all.len());
    for ours in ["/redo", "/resume", "/rename"] {
        let at = all.iter().position(|name| name == ours).unwrap_or_else(|| panic!("{ours}: {all:?}"));
        assert!(at < first_skill, "{ours}: {all:?}");
    }
    person.ctrl('u');
    person.types("/mod");
    let screen = person.press(Code::Tab);
    assert!(screen.contains("/mod ") && !screen.contains("/mode"), "its whole name was typed: {screen}");
}

/// 4P23: where no name fits, a skill is found by what it is for, from the beginning of a word on. Enter puts it into
/// the prompt and sends nothing. As long as a name fits, the list stays as short as it was.
#[test]
fn a_skill_is_found_by_what_it_is_for() {
    let about = |name: &str, description: &str| CustomCommand {
        also: Vec::new(),
        description: description.into(),
        ..skill(name)
    };
    let mut person = Person::new();
    person.app.set_commands(vec![
        about("acme-delegate", "Hands work to another agent and opens the pull request at the end"),
        about("ship", "Open a pull request for this branch"),
        about("weather", "Fetch the forecast, the wind, etc. Never use it for a pull request or for voice"),
        about("notes", "Write release notes and help with the undo log"),
    ]);
    person.types("/pull");
    assert_eq!(names(&mut person, "/pull"), ["/ship", "/acme-delegate"], "{}", person.screen());
    let screen = person.press(Code::Enter);
    assert!(screen.contains("/ship ") && !screen.contains("Open a pull"), "{screen}");
    assert!(person.sent().is_empty(), "it waits for words");
    for (typed, found) in [("/hel", "/help"), ("/undo", "/undo")] {
        person.ctrl('u');
        person.types(typed);
        let screen = person.screen();
        assert!(screen.contains(found) && !screen.contains("/notes"), "{screen}");
    }
    person.ctrl('u');
    person.types("/voice");
    let screen = person.screen();
    assert!(screen.contains("doesn't support this command") && !screen.contains("/weather"), "{screen}");
    person.ctrl('u');
    person.types("/tch");
    assert!(person.screen().contains("No command fits"), "within a word is no word: {}", person.screen());
}

/// 4P8 and 4P10: what fits best stands on top, and Tab and Enter take it. A command we don't have never goes before
/// something that fits, and of what may follow a command the one that begins like it comes first.
#[test]
fn what_fits_best_is_taken() {
    for (typed, theirs, taken) in [
        ("/access", "accessibility", "/accessibility"),
        ("/voice", "my-voice", "/my-voice"),
        ("/vim", "vim-maker", "/vim-maker"),
        // Letters within a word are no fit for a name that somebody knows.
        ("/voice", "invoices", "/voice"),
        ("/memory", "inmemory", "/memory"),
        ("/mode ask", "ask", "/mode Ask first"),
        ("/mode dont", "ask", "/mode Allowed only"),
        ("/mode default", "ask", "/mode Ask first"),
        ("/effort high", "ask", "/effort high"),
    ] {
        let mut person = Person::new();
        person.app.set_commands(vec![skill(theirs)]);
        person.types(typed);
        let screen = person.press(Code::Tab);
        assert!(screen.contains(taken), "{typed}: {screen}");
    }
}

fn models() -> Vec<Choice> {
    let model = |id: &str, name: &str| Choice {
        value: id.into(),
        model: Some(Model { id: id.into(), name: name.into(), ..Model::default() }),
        ..Choice::default()
    };
    vec![model("c/plum", "Plum Two"), model("d/pear", "Pear Two")]
}

/// 2K1: the keys that cut words cut those that are looked for, and those that move the cursor move it there.
/// The list stays, and all is in it again.
#[test]
fn keys_of_an_editor_change_the_words_of_a_search() {
    for cut in ['u', 'w'] {
        let mut person = Person::new();
        person.size = (100, 30);
        person.app.set_models(models(), false);
        person.types("/model pear");
        assert!(!person.screen().contains("Plum Two"), "{}", person.screen());
        let screen = person.ctrl(cut);
        assert!(screen.contains("Plum Two") && screen.contains("Pear Two"), "ctrl+{cut}: {screen}");
        assert!(person.types("plum").contains("Plum Two"), "{}", person.screen());
        person.ctrl('a');
        let screen = person.types("the ");
        assert!(!screen.contains("Pear Two") && !screen.contains("/themodel"), "ctrl+a: {screen}");

        let mut person = Person::new();
        for said in ["count the plums", "bake the bread"] {
            person.types(said);
            person.press(Code::Enter);
        }
        person.turn_ends();
        person.ctrl('r');
        let screen = person.types("plums");
        assert!(screen.contains("count the plums") && !screen.contains("bake"), "{screen}");
        person.ctrl('a');
        let screen = person.ctrl('e');
        assert!(
            screen.contains("count the plums") && !screen.contains("bake"),
            "a cursor key closes nothing: {screen}"
        );
        let screen = person.ctrl(cut);
        assert!(
            screen.contains("count the plums") && screen.contains("bake the bread"),
            "ctrl+{cut}: {screen}"
        );
        assert!(screen.contains("Type to search"), "{screen}");
        person.press(Code::Escape);
        assert!(!person.screen().contains("Type to search"), "{}", person.screen());

        let mut person = Person::new();
        person.types("/theme li");
        let screen = person.ctrl(cut);
        assert!(screen.contains("light") && screen.contains("dark"), "ctrl+{cut}: {screen}");
        let screen = person.ctrl(cut);
        assert!(
            !screen.contains("dark") && !screen.contains("/theme"),
            "nothing was left but that: {screen}"
        );
    }
}

/// 2K3: as long as a new key is waited for, that stands where the prompt was, and Esc gives it back.
#[test]
fn a_wait_for_a_new_key_is_seen() {
    let mut person = Person::new();
    person.types("/keys agents");
    person.press(Code::Enter);
    person.waits(60_000);
    let waits = "Press the new key to show agents";
    assert!(person.screen().contains(waits), "{}", person.screen());
    assert!(person.screen().contains("esc cancel"), "{}", person.screen());
    let screen = person.types("hello");
    assert!(screen.contains(waits) && !screen.contains("hello"), "{screen}");
    person.waits(60_000);
    assert!(person.screen().contains(waits), "{}", person.screen());
    let screen = person.press(Code::Escape);
    assert!(!screen.contains(waits), "{screen}");
    assert!(person.types("hello").contains("hello"), "{}", person.screen());

    // A question goes before it, and the key is for that.
    person.ctrl('u');
    person.types("/keys agents");
    person.press(Code::Enter);
    person.asks(None, "c1", "rm -r build");
    person.waits(5_000);
    person.screen();
    person.press(Code::Escape);
    assert!(!person.screen().contains("rm -r build"), "{}", person.screen());
    assert!(!person.screen().contains(waits), "{}", person.screen());
}

/// 2K12: an action has one name, in the list of `/keys`, in `?` and in `/help`. It is found by that and by its
/// name in the file.
#[test]
fn an_action_has_one_name_everywhere() {
    let mut person = Person::new();
    person.size = (120, 80);
    let quick = person.types("?");
    person.press(Code::Escape);
    let mut names = 0;
    for action in ["agents", "aside", "background", "mode", "model", "read", "editor", "steps", "effort"] {
        let list = person.types(&format!("/keys {action}"));
        let row = list.lines().find(|row| row.contains('›') && !row.contains("/keys")).unwrap().to_owned();
        let name = row.replace('›', " ");
        let name = name.trim().split("   ").next().unwrap().to_owned();
        assert!(quick.contains(&name), "{action}: {name:?} is not in {quick}");
        names += usize::from(name != action);
        person.press(Code::Escape);
    }
    assert_eq!(names, 9, "none is called as it is in the file");
    let screen = person.types("/keys show agents");
    assert!(screen.contains("ctrl+t"), "{screen}");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("Press the new key to show agents"), "{screen}");
}

/// 2F20: a list to choose from says how. In a low window all that can be chosen goes first. The one that completes a word
/// in a sentence has no such row.
#[test]
fn a_list_to_choose_from_has_its_keys() {
    for command in ["/mode ", "/theme ", "/effort ", "/view ", "/statusline "] {
        for size in [(80, 24), (100, 30), (120, 50)] {
            for has_talked in [false, true] {
                let mut person = if has_talked { Person::with_agents(0) } else { Person::new() };
                person.size = size;
                let screen = person.types(command);
                let has_all = !screen.contains("more ↓");
                assert!(
                    screen.contains(KEYS) || size.1 == 24 && has_all,
                    "{command} {size:?} {has_talked}\n{screen}"
                );
                // The same place while it gets shorter, and nothing to move to when nothing fits.
                let is_there = screen.contains("esc back");
                let screen = person.types("zzzz");
                assert!(!screen.contains("enter choose"), "{command}\n{screen}");
                assert_eq!(screen.contains("esc back"), is_there, "{command}\n{screen}");
            }
        }
    }
    let mut person = Person::new();
    person.size = (80, 24);
    assert!(!person.types("/").contains("enter choose"));
}

/// 2K8: on the first screen a list opens below the prompt as soon as there is room for a few of its rows, and covers
/// neither the name nor the prompt.
#[test]
fn a_list_opens_where_there_is_room() {
    let named = |n: usize| CustomCommand {
        also: Vec::new(),
        name: format!("mine-{n:02}"),
        argument: String::new(),
        description: "x".into(),
        finds: false,
    };
    for height in 20..50 {
        for typed in ["/", "/mode ", "/mine"] {
            let mut person = Person::new();
            person.app.set_commands((0..30).map(named).collect());
            person.size = (80, height);
            let before = person.screen();
            let prompt = |screen: &str| screen.lines().position(|row| row.contains('›')).unwrap();
            let above: Vec<&str> = before.lines().take(prompt(&before)).collect();
            let screen = person.types(typed);
            // From a height of 24 rows on there is room below. In a lower window it opens above.
            if height >= 24 {
                let is_there = |row: &str| row.contains('›') && row.contains(typed.trim());
                assert!(screen.lines().nth(above.len()).is_some_and(is_there), "{height} {typed}\n{screen}");
                let is_same = screen.lines().zip(&above).all(|(now, before)| now == *before);
                assert!(is_same, "it covers the head at {height} with {typed}\n{screen}");
            }
            // The marked one is always there, however far somebody goes.
            for _ in 0..12 {
                person.press(Code::Down);
            }
            let screen = person.screen();
            assert!(
                screen.lines().filter(|row| row.contains('›')).count() >= 2,
                "{height} {typed}\n{screen}"
            );
        }
    }
}

/// 4P21: what people bring from Codex does what it does there. Behind a draft the file is named in that, and a command
/// of the person's own with such a name goes before ours.
#[test]
fn mention_and_import_do_something() {
    let mut person = Person::new();
    let looks_for = |person: &mut Person| {
        let effects = person.app.take_effects();
        effects.into_iter().rev().find_map(|effect| match effect {
            Effect::FindFiles { query, .. } => Some(query),
            _ => None,
        })
    };
    person.types("/mention");
    let screen = person.press(Code::Enter);
    let is_there = screen.lines().any(|row| row.trim_end().ends_with("›   @"));
    assert!(is_there && looks_for(&mut person).as_deref() == Some(""), "{screen}");
    person.ctrl('u');
    person.types("look at");
    person.ctrl('p');
    person.types("mention src");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("look at @src") && looks_for(&mut person).as_deref() == Some("src"), "{screen}");

    person.ctrl('u');
    person.types("/import");
    person.press(Code::Enter);
    assert_eq!(person.app.take_effects().pop(), Some(Effect::Import));
    assert!(person.sent().is_empty());
    person.app.set_commands(["import", "mention"].map(skill).to_vec());
    for theirs in ["/import", "/mention"] {
        person.types(theirs);
        person.press(Code::Enter);
        let sent = format!("{:?}", person.sent());
        assert!(sent.contains("Prompt") && sent.contains(theirs), "{sent}");
    }
}

/// 5A1: Enter behind the whole name of a command does the same whether its list is still open or not, and however the
/// line got there.
#[test]
fn a_whole_command_needs_no_list() {
    let review = CustomCommand { finds: true, ..skill(blinkcode_tui::REVIEW) };
    for name in [
        "model",
        "effort",
        "theme",
        "mode",
        "resume",
        "view",
        "keys",
        "rename",
        "login",
        "permissions",
        "plan",
        "mention",
        "import",
        "review",
    ] {
        let line = format!("/{name}");
        let does = |write: &dyn Fn(&mut Person)| {
            let mut person = Person::new();
            person.app.set_commands(vec![review.clone()]);
            write(&mut person);
            person.press(Code::Enter);
            // What was said about Esc has gone.
            person.waits(10_000);
            let effects = format!("{:?}", person.app.take_effects());
            (person.screen(), effects, format!("{:?}", person.sent()))
        };
        let typed = does(&|person| drop(person.types(&line)));
        assert!(!typed.0.contains("lists them") && !typed.2.contains("Prompt"), "{}", typed.0);
        let closed = does(&|person| {
            person.types(&line);
            person.press(Code::Escape);
        });
        assert_eq!(closed, typed, "{line} after esc");
    }
}

/// The same for one that comes back with Up.
#[test]
fn a_command_from_the_history_needs_no_list() {
    let mut person = Person::new();
    person.app.set_models(Vec::new(), false);
    person.types("/model nothing/like-it");
    person.press(Code::Enter);
    person.sent();
    let screen = person.press(Code::Up);
    assert!(screen.marks("/model nothing/like-it"), "{screen}");
    (0.." nothing/like-it".len()).for_each(|_| drop(person.press(Code::Backspace)));
    let screen = person.press(Code::Enter);
    assert!(!screen.contains("lists them"), "{screen}");
    assert!(screen.contains("Choose a model"), "its list is open\n{screen}");
    assert!(person.sent().is_empty());
}

/// 5A3: with the prompts to go back to on the screen, a slash begins a command. Nobody looks for a prompt with it, and
/// what was being written is there again afterwards. Later in the words it is a letter like any other.
#[test]
fn a_slash_over_the_earlier_prompts_begins_a_command() {
    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.types("/rewind");
    let screen = person.press(Code::Enter);
    assert!(screen.contains("Go back to before a prompt"), "{screen}");
    let screen = person.types("/mod");
    assert!(screen.marks("/mod") && screen.contains("Switch models"), "{screen}");
    assert!(!screen.contains("Go back to before a prompt"), "{screen}");

    let mut person = Person::with_agents(0);
    person.turn_ends();
    person.types("/rewind");
    person.press(Code::Enter);
    let screen = person.types("split/");
    assert!(screen.contains("Go back to before a prompt"), "{screen}");
}
