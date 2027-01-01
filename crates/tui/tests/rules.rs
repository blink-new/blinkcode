//! `/permissions`: a rule is added, taken away and put back with the keys, and nothing goes by mistake.

#![allow(clippy::unwrap_used, reason = "a test that can't find its rows should fail")]

mod support;

use blinkcode_tui::{Code, Effect, Input, RuleDoes, RuleOrder, RulePlace, RuleRow, RuleTrouble};
use serde_json::json;
use support::*;

const MINE: &str = "Yours, ~/.config/blinkcode/settings.json";

fn row(does: RuleDoes, rule: &str) -> RuleRow {
    let file = Some("/home/ada/.config/blinkcode/settings.json".into());
    RuleRow { from: MINE.into(), file, line: 4, does, rule: rule.into(), can_go: true, ..RuleRow::default() }
}

fn rows() -> Vec<RuleRow> {
    let company = RuleRow {
        from: "Your company's, /etc/managed.json".into(),
        file: Some("/etc/managed.json".into()),
        can_go: false,
        ..row(RuleDoes::Refuses, "Bash(dd:*)")
    };
    vec![company, row(RuleDoes::Refuses, "Bash(rm:*)"), row(RuleDoes::Allows, "Bash(make:*)")]
}

/// The page is open, and somebody has read it.
fn open(rows: Vec<RuleRow>) -> Person {
    let mut person = Person::new();
    person.size = (100, 40);
    person.app.show_rules(rows);
    reads(&mut person);
    person
}

fn reads(person: &mut Person) -> String {
    person.screen();
    person.waits(1_000);
    person.screen()
}

fn orders(person: &mut Person) -> Vec<RuleOrder> {
    let effects = person.app.take_effects().into_iter();
    effects
        .filter_map(|effect| if let Effect::ChangeRules(order) = effect { Some(order) } else { None })
        .collect()
}

/// A permission goes at once. What refuses or asks protects something and takes a second press, and any other key in
/// between ends that.
#[test]
fn a_rule_that_protects_takes_a_second_press() {
    let mut person = open(rows());
    // The company's is marked first, and no key does anything to it.
    assert!(!person.screen().contains("x remove"), "{}", person.screen());
    person.press(Code::Char('x'));
    assert_eq!(orders(&mut person), []);

    person.press(Code::Down);
    let screen = reads(&mut person);
    assert!(screen.contains("x remove"), "{screen}");
    let screen = person.press(Code::Char('x'));
    assert!(screen.contains("x again removes: refuses Bash(rm:*)"), "{screen}");
    assert_eq!(orders(&mut person), []);
    person.press(Code::Down);
    person.press(Code::Up);
    let screen = person.press(Code::Char('x'));
    assert!(
        orders(&mut person).is_empty() && screen.contains("x again removes"),
        "another key came: {screen}"
    );
    person.press(Code::Char('x'));
    assert_eq!(orders(&mut person), [RuleOrder::TakeAway(rows()[1].clone())]);

    let mut person = open(rows());
    person.press(Code::End);
    reads(&mut person);
    person.press(Code::Char('x'));
    assert_eq!(orders(&mut person), [RuleOrder::TakeAway(rows()[2].clone())]);
}

/// What was removed stands there until the page closes, and `u` puts the last one back.
#[test]
fn what_was_removed_can_be_put_back() {
    let mut person = open(rows());
    let [company, rm, make] = <[RuleRow; 3]>::try_from(rows()).unwrap();
    assert!(!person.screen().contains("put back"));
    person.app.rules_changed(RuleOrder::TakeAway(rm.clone()), vec![company.clone(), make.clone()], Ok(()));
    let screen = reads(&mut person);
    let told = format!("Removed: refuses Bash(rm:*), from {MINE}");
    assert!(screen.contains(&told) && screen.contains("u put back"), "{screen}");
    person.app.rules_changed(RuleOrder::TakeAway(make.clone()), vec![company.clone()], Ok(()));
    let screen = reads(&mut person);
    assert_eq!(screen.matches("Removed: ").count(), 2, "{screen}");
    person.press(Code::Char('u'));
    assert_eq!(orders(&mut person), [RuleOrder::PutBack(make.clone())]);
    person.app.rules_changed(RuleOrder::PutBack(make.clone()), vec![company, make], Ok(()));
    assert_eq!(reads(&mut person).matches("Removed: ").count(), 1);
    person.press(Code::Char('u'));
    let trouble = Err(RuleTrouble::Said("the file can't be written".into()));
    assert_eq!(orders(&mut person), [RuleOrder::PutBack(rm.clone())]);
    person.app.rules_changed(RuleOrder::PutBack(rm), rows(), trouble);
    let screen = reads(&mut person);
    assert!(
        screen.contains("the file can't be written") && screen.contains("Removed: "),
        "it is still there: {screen}"
    );

    person.press(Code::Escape);
    person.app.show_rules(rows());
    assert!(!reads(&mut person).contains("Removed: "), "{}", person.screen());
}

/// The words, then what it does, then where. Letters are letters while it is written, and one that isn't taken stays
/// in the line, with the reason.
#[test]
fn a_rule_is_written_in_three_steps() {
    let mut person = open(rows());
    let screen = person.press(Code::Char('a'));
    assert!(
        screen.contains("New rule") && screen.contains("Type a rule, such as Bash(npm test:*)"),
        "{screen}"
    );
    person.press(Code::Enter);
    assert!(person.screen().contains("Type a rule"), "nothing is no rule");
    let screen = person.types("Bash(axum *)");
    assert!(screen.contains("Bash(axum *)") && orders(&mut person).is_empty(), "{screen}");
    person.press(Code::Enter);
    let screen = reads(&mut person);
    assert!(screen.contains("Allow it without asking") && screen.contains("Bash(axum *)"), "{screen}");
    // One step back, and forward again.
    assert!(person.press(Code::Escape).contains("enter next"), "{}", person.screen());
    person.press(Code::Enter);
    reads(&mut person);
    person.press(Code::Down);
    reads(&mut person);
    person.press(Code::Enter);
    let screen = reads(&mut person);
    assert!(screen.contains("For you in this project") && screen.contains("asks"), "{screen}");
    assert_eq!(orders(&mut person), [], "nothing is written before the place is chosen");
    person.press(Code::Enter);
    let order = RuleOrder::Add { does: RuleDoes::Asks, rule: "Bash(axum *)".into(), place: RulePlace::Mine };
    assert_eq!(orders(&mut person), std::slice::from_ref(&order));

    person.app.rules_changed(order.clone(), rows(), Err(RuleTrouble::Said("This rule can't be read".into())));
    let screen = reads(&mut person);
    assert!(screen.contains("This rule can't be read") && screen.contains("Bash(axum *)"), "{screen}");
    assert!(screen.contains("enter next"), "{screen}");
    let mut now = rows();
    now.push(row(RuleDoes::Asks, "Bash(axum *)"));
    person.app.rules_changed(order, now, Ok(()));
    let screen = reads(&mut person);
    assert!(screen.contains("Permissions") && screen.contains("asks     Bash(axum *)"), "{screen}");
    person.press(Code::Char('x'));
    assert!(person.screen().contains("x again removes: asks Bash(axum *)"), "the new one is marked");
}

/// The way out of the questions is told only to who can go it.
#[test]
fn a_rule_that_is_too_wide_says_what_to_do() {
    for began_with_all in [false, true] {
        let mut person = open(rows());
        if began_with_all {
            person.sees(
                None,
                json!({"type": "session_started", "session_id": "s", "cwd": "/w", "model": "a/big",
                "permission_mode": "bypass", "version": "0"}),
            );
            person.app.show_rules(rows());
        }
        person.press(Code::Char('a'));
        person.app.input(Input::Paste("Bash(python3 *)\n".into()));
        assert!(person.screen().contains("Bash(python3 *)"), "{}", person.screen());
        let order =
            RuleOrder::Add { does: RuleDoes::Allows, rule: "Bash(python3 *)".into(), place: RulePlace::Mine };
        person.app.rules_changed(order, rows(), Err(RuleTrouble::TooWide));
        let screen = person.screen().split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(screen.contains("Name the command more closely, as in Bash(python3 build.py)"), "{screen}");
        assert_eq!(screen.contains("use Full access for a while with shift+tab"), began_with_all, "{screen}");
        let order =
            RuleOrder::Add { does: RuleDoes::Allows, rule: "Edit(//**)".into(), place: RulePlace::Mine };
        person.app.rules_changed(order, rows(), Err(RuleTrouble::TooWide));
        let screen = person.screen().split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            screen.contains("lets any file be changed") && screen.contains("as in Edit(~/notes/**)"),
            "{screen}"
        );
    }
}

/// Every row stands inside the window, however narrow or low it is, and the marked rule is in sight.
#[test]
fn the_page_fits_every_window() {
    for size in [(100, 40), (60, 16), (34, 12), (24, 7)] {
        let mut person = open(rows());
        person.size = size;
        reads(&mut person);
        person.press(Code::End);
        let screen = reads(&mut person);
        assert!(screen.lines().count() <= size.1 && screen.contains("Bash(make"), "{size:?}: {screen}");
    }
}
