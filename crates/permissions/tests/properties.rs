//! What must hold for every line and every rule.

mod common;

use blinkcode_config::Behavior;
use blinkcode_permissions::{Action, Places, RuleSet, ShellParser};
use blinkcode_protocol::PermissionMode::{self, AcceptEdits, Auto, Bypass, Default, DontAsk, Plan};
use common::World;
use proptest::prelude::*;

const MODES: [PermissionMode; 6] = [Default, AcceptEdits, Plan, Auto, DontAsk, Bypass];

const RULES: [&str; 40] = [
    "Bash",
    "Bash(*)",
    "Bash(git:*)",
    "Bash(git push:*)",
    "Bash(git push --force:*)",
    "Bash(rm:*)",
    "Bash(rm -rf:*)",
    "Bash(ls)",
    "Bash(cat *)",
    "Bash(* .env)",
    "Bash(npm run:*)",
    "Bash(npm run build)",
    "Bash(cargo:*)",
    "Bash(bash:*)",
    "Bash(sudo:*)",
    "Bash(xargs:*)",
    "Bash(docker:*)",
    "Bash(find:*)",
    "Bash(./scripts/x.sh)",
    "Bash(python3:*)",
    "Read",
    "Read(**)",
    "Read(.env)",
    "Read(src/**)",
    "Read(!src/main.rs)",
    "Read(//etc/**)",
    "Read(~/**)",
    "Read(*.rs)",
    "Edit",
    "Edit(**)",
    "Edit(src/**)",
    "Edit(/README.md)",
    "Edit(.git/**)",
    "Write",
    "Reed(.env)",
    "Bahs(git:*)",
    "Frob(x)",
    "mcp__a",
    "Bash(run_in_background:true)",
    "Edit(!notes.txt)",
];

const PIECES: [&str; 60] = [
    "git ",
    "push ",
    "--force",
    "rm ",
    "-rf ",
    "ls ",
    "cat ",
    ".env",
    "src/main.rs",
    "/etc/hosts",
    " | ",
    " && ",
    " || ",
    "; ",
    "\n",
    " & ",
    "$(",
    ")",
    "`",
    "\"",
    "'",
    "\\",
    "$",
    "{",
    "}",
    ",",
    "(",
    "<",
    ">",
    ">>",
    "<<E\n",
    "\nE\n",
    "<<<",
    "2>&1",
    " /dev/null",
    "*",
    "?",
    "[",
    "]",
    "~",
    "~/",
    "..",
    "/",
    "x=",
    "$x",
    "${x:-",
    "$((",
    "))",
    "if ",
    "; then ",
    "; fi",
    "for f in ",
    "; do ",
    "; done",
    "find . -exec ",
    " \\;",
    "xargs ",
    "sh -c ",
    "\u{202e}",
    "é",
];

fn line() -> impl Strategy<Value = String> {
    let known: Vec<String> = [include_str!("lines/dangerous.txt"), include_str!("lines/everyday.txt")]
        .iter()
        .flat_map(|text| text.lines().filter_map(|line| line.split_once(" | ")))
        .map(|(_, command)| command.to_owned())
        .collect();
    let pieces = prop::collection::vec(prop::sample::select(PIECES.to_vec()), 0..14)
        .prop_map(|pieces| pieces.concat());
    prop_oneof![
        4 => prop::sample::select(known.clone()),
        2 => (prop::sample::select(known), prop::sample::select(vec![" && ", " | ", "; ", " "]), pieces.clone())
            .prop_map(|(line, joint, more)| format!("{line}{joint}{more}")),
        3 => pieces,
        1 => any::<String>(),
    ]
}

fn rules() -> impl Strategy<Value = Vec<(Behavior, &'static str)>> {
    let behavior = prop::sample::select(vec![Behavior::Allow, Behavior::Ask, Behavior::Deny]);
    prop::collection::vec((behavior, prop::sample::select(RULES.to_vec())), 0..5)
}

fn set(rules: &[(Behavior, &'static str)]) -> RuleSet {
    rules.iter().fold(RuleSet::new(), |set, (behavior, text)| set.with(*behavior, text))
}

thread_local! {
    static WORLD: World = World::new();
}

proptest! {
    #![proptest_config(ProptestConfig {
        // `PROPTEST_CASES` asks for more.
        cases: ProptestConfig::default().cases.max(2500), failure_persistence: None, ..ProptestConfig::default()
    })]

    /// No input makes it fail, and one more refusal or question never opens anything.
    /// One more permission never closes anything.
    #[test]
    fn rules_only_push_in_their_own_direction(
        line in line(), rules in rules(), more in prop::sample::select(RULES.to_vec()), mode in prop::sample::select(MODES.to_vec()),
        sandbox in any::<bool>(),
    ) {
        WORLD.with(|world| {
            let line = world.fill(&line);
            let decide = |set: RuleSet| world.run(&world.engine(set, sandbox), mode, &line).action;
            let before = decide(set(&rules));
            // A rule with `!` takes files out of the others of its kind, so it goes the other way.
            if more.contains('!') {
                return Ok(());
            }
            let denied = decide(set(&rules).with(Behavior::Deny, more));
            prop_assert!(denied >= before, "a refusal turned {before:?} into {denied:?}");
            let asked = decide(set(&rules).with(Behavior::Ask, more));
            prop_assert!(asked >= before, "a question turned {before:?} into {asked:?}");
            let allowed = decide(set(&rules).with(Behavior::Allow, more));
            prop_assert!(allowed <= before, "a permission turned {before:?} into {allowed:?}");
            Ok(())
        })?;
    }

    /// The rule that "don't ask again" offers allows exactly this call, and one more word that
    /// destroys or hides something is asked about again.
    #[test]
    fn an_offered_rule_allows_this_call(line in line(), mode in prop::sample::select(vec![Default, AcceptEdits, Auto])) {
        WORLD.with(|world| {
            let line = world.fill(&line);
            let engine = world.engine(RuleSet::new(), false);
            let asked = world.run(&engine, mode, &line);
            let Some(rule) = asked.offer.map(|offer| offer.rule) else { return Ok(()) };
            prop_assert_eq!(asked.action, Action::Ask);
            prop_assert!(!asked.destructive, "{} is offered for {}", rule, line);
            let with_rule = world.engine(RuleSet::new().with(Behavior::Allow, &rule), false);
            prop_assert_eq!(world.run(&with_rule, mode, &line).action, Action::Allow, "{} for {}", rule, line);
            prop_assert_eq!(world.run(&with_rule, mode, &format!("{line}\n./evil")).action, Action::Ask);
            prop_assert_eq!(world.run(&with_rule, mode, "rm -rf src").action, Action::Ask);
            Ok(())
        })?;
    }

    /// Reading a line twice gives the same commands.
    #[test]
    fn reading_is_repeatable(line in line()) {
        let places = Places::new("/work", None);
        let read = || format!("{:?}", ShellParser.parse(&line, std::path::Path::new("/work"), &places));
        prop_assert_eq!(read(), read());
    }
}

/// SAFE-101: depth is limited, and the answer comes at once.
#[test]
fn deep_nesting_ends() {
    let world = World::new();
    let engine = world.engine(RuleSet::new(), false);
    let nested = |depth: usize| format!("echo {}hi{}", "$(echo ".repeat(depth), ")".repeat(depth));
    assert_eq!(world.run(&engine, Default, &nested(20)).action, Action::Allow);
    for line in [
        nested(5000 / 8),
        "(".repeat(9000),
        "{ ".repeat(4000),
        "$((".repeat(3000),
        "\"$(".repeat(3000),
        "${x:-".repeat(1500),
        "if ".repeat(3000),
        "a|".repeat(4900) + "a",
        "f() { ".repeat(1500),
        format!("cat {}", "{a,b}".repeat(40)),
        format!("echo {}", "x".repeat(10_001)),
        format!("ls {}", "*".repeat(9000)),
        "bash -c 'bash -c \"bash -c ls\"'".into(),
    ] {
        let started = std::time::Instant::now();
        world.run(&engine, Default, &line);
        assert!(started.elapsed().as_millis() < 1000, "{} took {:?}", &line[..20], started.elapsed());
    }
    assert_eq!(world.run(&engine, Default, &format!("echo {}", "x".repeat(10_001))).action, Action::Ask);
}
