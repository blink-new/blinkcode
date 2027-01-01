//! `/skills`: hundreds of them, and one is found.

mod support;

use blinkcode_testkit::look::Marks as _;
use blinkcode_tui::{Code, Input};
use support::*;

fn run(person: &mut Person, command: &str) -> String {
    person.types(command);
    person.press(Code::Enter)
}

/// 2F12, 2C4: of hundreds of skills one is found by its name or by what it is for, and Enter puts it into the prompt.
/// Each has one row, as wide as there is room, and "more" counts skills.
#[test]
fn a_skill_is_found_and_put_into_the_prompt() {
    let skill = |n: usize| {
        let description = match n {
            7 => "Reads PDF files".to_owned(),
            n => {
                format!("Use when somebody asks for the weekly numbers of team {n}, or shares a link to them")
            }
        };
        blinkcode_tui::CustomCommand {
            also: Vec::new(),
            name: format!("team-{n:03}"),
            argument: String::new(),
            description,
            finds: false,
        }
    };
    let mut person = Person::new();
    person.app.set_commands((1..=300).map(skill).collect());
    for size in [(120, 24), (60, 24)] {
        person.size = size;
        let page = run(&mut person, "/skills");
        assert!(page.contains("Type to search") && page.contains("300"), "{page}");
        let rows = page.lines().filter(|row| row.contains("/team-")).count();
        assert!(rows > 9 && page.contains(&format!("{} more", 300 - rows)), "{rows}: {page}");
        assert!(
            size.0 < 120 || page.contains("weekly numbers of team 1, or shares a link to them"),
            "{page}"
        );
        person.press(Code::Escape);
    }
    run(&mut person, "/skills");
    let found = person.types("pdf");
    assert!(found.contains("1 of 300") && found.contains("/team-007"), "{found}");
    assert!(person.types("zz").contains("No skill fits"), "{}", person.screen());
    assert!(person.press(Code::Enter).contains("No skill fits"), "nothing is taken");
    person.ctrl('u');
    person.app.input(Input::Paste("team-29\n".into()));
    let found = person.screen();
    assert!(found.contains("10 of 300") && found.contains("/team-290"), "{found}");
    person.press(Code::Down);
    let prompt = person.press(Code::Enter);
    assert!(prompt.marks("/team-291") && !prompt.contains("of 300"), "{prompt}");
    person.types("for May");
    person.press(Code::Enter);
    assert!(format!("{:?}", person.sent()).contains("/team-291 for May"));
}

/// 4P23: what somebody types stands at the top where it is the name, or where a skill is for that first of all.
#[test]
fn the_skill_for_it_stands_on_top() {
    let skill = |(name, description): (&str, &str)| blinkcode_tui::CustomCommand {
        name: name.into(),
        also: Vec::new(),
        argument: String::new(),
        description: description.into(),
        finds: false,
    };
    let mut person = Person::new();
    let all = [
        ("acme-delegate", "Hands work to another agent and opens the pull request at the end"),
        ("both", "Pull the newest state and answer each request"),
        ("pull-request", "Does it"),
        ("ship", "Open a pull request for this branch"),
        ("weather", "Tells the weather"),
    ];
    person.app.set_commands(all.map(skill).to_vec());
    run(&mut person, "/skills");
    let page = person.types("pull request");
    let at = |name: &str| page.lines().position(|row| row.contains(name));
    let order = ["/pull-request", "/ship", "/acme-delegate", "/both"].map(at);
    assert!(order.is_sorted() && order.iter().all(Option::is_some) && page.contains("4 of 5"), "{page}");
}

/// Somebody can be quicker than the skills are read. The page has them as soon as they are there.
#[test]
fn a_page_that_was_opened_early_gets_its_skills() {
    let mut person = Person::new();
    let early = run(&mut person, "/skills");
    assert!(early.contains("None yet.") && !early.contains("Type to search"), "{early}");
    let skill = |name: &str| blinkcode_tui::CustomCommand {
        name: name.into(),
        also: Vec::new(),
        argument: String::new(),
        description: "Does it".into(),
        finds: false,
    };
    person.app.set_commands(vec![skill("one"), skill("two")]);
    let page = person.screen();
    assert!(page.contains("/one") && page.contains("/two") && !page.contains("None yet"), "{page}");
    assert!(person.types("tw").contains("1 of 2"), "{}", person.screen());
}
