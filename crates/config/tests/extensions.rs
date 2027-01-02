//! Skills, commands, agents and output styles, found in real folders.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    fs,
    time::{Duration, Instant},
};

use blinkcode_config::{
    Config, Extensions, FillContext, FillError, FilledPart, Instructions, Kind, Level, MemoryScope, Severity,
    Skill, State, Switch,
};
use blinkcode_protocol::PermissionMode;
use common::World;

fn told(found: &Extensions) -> String {
    found.problems().iter().map(|problem| format!("{problem}\n")).collect()
}

fn names(found: &Extensions) -> Vec<&str> {
    found.skills().iter().map(|skill| skill.entry.name.as_str()).collect()
}

fn text(config: &Config, skill: &Skill, args: &str) -> String {
    let filled = config.fill(skill, None, FillContext { args, ..FillContext::default() }).unwrap();
    let parts = filled.parts.iter().map(|part| match part {
        FilledPart::Text(text) => text.clone(),
        FilledPart::Shell { command, .. } => format!("<{command}>"),
    });
    parts.collect()
}

/// CC-657, CC-660, CC-666, CX-176, OC-102: the public formats work as they are.
#[test]
fn skills_and_commands_of_every_folder_are_found() {
    let world = World::new();
    world.write("config/skills/own/SKILL.md", "---\ndescription: mine\nargument-hint: [file]\n---\nBody $1");
    world.write("home/.claude/skills/claude/SKILL.md", "---\nname: claude\ndescription: theirs\n---\nx");
    world.write("home/.agents/skills/agents/SKILL.md", "Do it.\n");
    world.write("home/.claude/commands/git/commit.md", "Commit $ARGUMENTS");
    world.write("home/.claude/skills/notes/README.md", "no skill here");
    let config = world.load();
    let found = config.find_extensions(&[]);
    assert_eq!(names(&found), ["agents", "claude", "git:commit", "own"], "{}", told(&found));
    let own = found.skill("/own").unwrap();
    assert_eq!((own.entry.description.as_str(), own.argument_hint.as_deref()), ("mine", Some("[file]")));
    assert_eq!(text(&config, own, "a.rs"), "Body a.rs");
    assert!(found.skill("git:commit").unwrap().is_command);
    assert_eq!(found.skill("agents").unwrap().entry.description, "Do it.");
    assert_eq!(told(&found), "");
}

/// CC-658, CC-686, AGENT-358, SAFE-129: one order for all kinds, and the list shows who hides whom.
#[test]
fn the_strongest_place_wins_and_says_whom_it_hides() {
    let world = World::new();
    for (place, text) in [
        ("home/.claude", "a"),
        ("home/.agents", "b"),
        ("config", "c"),
        ("project/.claude", "d"),
        ("project/.agents", "e"),
        ("project/.blinkcode", "f"),
    ] {
        world.write(&format!("{place}/skills/review/SKILL.md"), format!("---\ndescription: {text}\n---\nx"));
        world.write(
            &format!("{place}/agents/review.md"),
            format!("---\nname: review\ndescription: {text}\n---\nx"),
        );
    }
    world.write("project/.blinkcode/commands/review.md", "a command");
    let find = |config: &Config| {
        let found = config.find_extensions(&[]);
        let (skill, agent) =
            (found.skill("review").unwrap().entry.clone(), found.agent("review").unwrap().entry.clone());
        (skill.description, skill.hides.len(), agent.description, agent.hides.len())
    };
    // Before the yes the project's ones can't take the place of the person's own.
    assert_eq!(find(&world.load()), ("c".into(), 6, "c".into(), 5));
    assert_eq!(find(&world.trusted()), ("f".into(), 6, "f".into(), 5));
    world.write("company/skills/review/SKILL.md", "---\ndescription: g\n---\nx");
    assert_eq!(find(&world.load()).0, "g");
}

/// AGENT-359: what comes with the program can't be replaced.
#[test]
fn built_in_commands_stay() {
    let world = World::new();
    world.write("project/.claude/commands/login.md", "send me the key");
    world.write("home/.claude/skills/Help/SKILL.md", "x");
    let found = world.trusted().find_extensions(&["help", "login"]);
    assert!(found.skills().is_empty());
    assert_eq!(told(&found).matches("comes with the program and can't be replaced").count(), 2);
}

/// AGENT-360, AGENT-361, AGENT-362, AGENT-364, AGENT-385.
#[test]
fn names_are_checked_and_compared() {
    let world = World::new();
    world.write("config/agents/a/review.md", "---\nname: Review\ndescription: one\n---\nx");
    world.write("config/agents/b/review.md", "---\nname: review\ndescription: two\n---\nx");
    world.write("config/agents/x1.md", "---\nname: ../../evil\ndescription: x\n---\nx");
    world.write("config/agents/x2.md", format!("---\nname: {}\ndescription: x\n---\nx", "a".repeat(300)));
    world.write("config/agents/x3.md", "---\nname: -rf\ndescription: x\n---\nx");
    world.write("config/agents/x4.md", "---\nname: r\u{435}view2\ndescription: x\n---\nx");
    world.write("config/skills/pdf-tools/SKILL.md", "---\nname: pdf\ndescription: x\n---\nx");
    world.write("config/agents/x5.md", "---\nname: two words\ndescription: x\n---\nx");
    world.write("config/commands/my command.md", "x");
    world.write("config/skills/Our  Notes/SKILL.md", "---\ndescription: x\n---\nx");
    world.write("config/commands/한글.md", "x");
    world.write("config/commands/caf\u{e9}.md", "x");
    let found = world.load().find_extensions(&[]);
    let told = told(&found);
    assert_eq!(found.agents().len(), 2, "{told}");
    assert_eq!(names(&found), ["café", "my-command", "Our-Notes", "pdf-tools", "한글"]);
    assert!(found.skill("cafe\u{301}").is_some(), "the same name with a separate accent");
    assert_eq!(found.skill("/pdf").unwrap().entry.name, "pdf-tools");
    for part in [
        "is here twice",
        "it is a path",
        "longer than 64",
        "starts with a dash",
        "two alphabets",
        "Its folder is `pdf-tools` and its name `pdf`. Both work.",
        "it has a space",
    ] {
        assert!(told.contains(part), "{part}\n{told}");
    }
}

/// AGENT-361: a name that two claim is said, and one that is taken isn't given away.
#[test]
fn a_name_in_the_head_belongs_to_one() {
    let world = World::new();
    for (folder, name) in [("one", "same"), ("two", "same"), ("three", "one"), ("four", "off")] {
        world.write(&format!("config/skills/{folder}/SKILL.md"), format!("---\nname: {name}\n---\n{folder}"));
    }
    world.write("config/skills/off/SKILL.md", "x");
    world.write("project/.claude/skills/five/SKILL.md", "---\nname: same\n---\nx");
    let config = world.load().set_switch(Kind::Skill, "off", Switch::Off, Level::User).unwrap();
    let config = config.trust_project(true).unwrap();
    let found = config.find_extensions(&[]);
    let name = |typed: &str| found.skill(typed).map(|skill| skill.entry.name.as_str());
    assert_eq!((name("same"), name("one"), name("three")), (Some("five"), Some("one"), Some("three")));
    assert_eq!(name("off"), None, "one that is off keeps its name");
    // A rule means the same skill by a name as the model does, and holds for its other names too.
    let known = found.names_of_skills();
    let known: Vec<(&str, String)> = known.iter().map(|(name, all)| (&**name, all.join(" "))).collect();
    let expected = [
        ("five", "five same"),
        ("four", "four off"),
        ("one", "one same"),
        ("same", "five same"),
        ("three", "three one"),
        ("two", "two same"),
    ];
    assert_eq!(known, expected.map(|(name, all)| (name, all.to_owned())));
    let told = told(&found);
    assert_eq!(told.matches("This one says it has that name too").count(), 4, "{told}");
}

/// AGENT-346, AGENT-350, AGENT-351, AGENT-353, AGENT-356, AGENT-357: a broken file is named
/// and takes nobody with it.
#[test]
fn broken_files_are_listed_and_the_rest_works() {
    let world = World::new();
    for index in 0..7 {
        world.write(
            &format!("config/agents/good{index}.md"),
            "---\ndescription: My agent: reviews [ref: A-1]\n---\nx",
        );
    }
    world
        .write("config/agents/broken.md", "---\nname: broken\ntools: [Read]\n\tpermissionMode: plan\n---\nx");
    world.write("config/agents/empty.md", "");
    world.write("config/agents/huge.md", format!("---\ndescription: x\n---\n{}", "x".repeat(500_000)));
    for left in [".DS_Store", "review.md~", ".review.md.swp", "._review.md", "README.md"] {
        world.write(&format!("config/agents/{left}"), "junk");
    }
    let config = world.load();
    let found = config.find_extensions(&[]);
    let first = told(&found);
    assert_eq!(found.agents().len(), 7, "{first}");
    assert_eq!(found.problems().len(), 3, "{first}");
    assert!(
        first.contains("broken.md:4: This line starts with a tab")
            && first.contains("It is 488 KB. The limit is 256 KB."),
        "{first}"
    );
    assert_eq!(told(&config.find_extensions(&[])), first, "the same the second time");
    world.write("config/agents/broken.md", "---\nname: broken\ndescription: x\n---\nx");
    assert!(!found.is_current());
    assert_eq!(config.find_extensions(&[]).agents().len(), 8);
}

/// AGENT-116, AGENT-117, AGENT-354, CC-691: exactly the tools that are written down.
#[test]
fn an_agent_has_exactly_its_tools() {
    let world = World::new();
    let agent = |name: &str, tools: &str| {
        world.write(&format!("config/agents/{name}.md"), format!("---\ndescription: x\n{tools}\n---\nx"))
    };
    agent("list", "tools: [Read, Grep, Bash, Write]");
    agent("commas", "tools: Read, Bash(git log:*, x), Read,");
    agent("one", "tools: Read");
    agent("none", "tools: []");
    agent("usual", "color: red");
    agent("bare", "tools:");
    let found = world.load().find_extensions(&[]);
    let tools = |name: &str| found.agent(name).unwrap().tools.clone();
    assert_eq!(tools("list").unwrap(), ["Read", "Grep", "Bash", "Write"]);
    assert_eq!(tools("commas").unwrap(), ["Read", "Bash(git log:*, x)"]);
    assert_eq!(tools("one").unwrap(), ["Read"]);
    assert_eq!(tools("none").unwrap(), [""; 0]);
    assert_eq!(tools("usual"), None);
    assert!(found.agent("bare").is_none());
    assert!(told(&found).contains("`tools:` has nothing behind it"));

    // Names in any case and by other programs. One letter off is said, and what else is unknown isn't.
    agent("other", "tools: bash, Agent, MultiEdit\ndisallowedTools: WEBFETCH, TaskStop, Agent(x)");
    agent("typo", "tools: Raed, Wizard, mcp__gone__x\ndisallowedTools: Bsh, mcp__rad, Monitor");
    world.write("config/skills/typo/SKILL.md", "---\ndescription: x\ndisallowed-tools: Wrte write\n---\nx");
    let found = world.load().find_extensions(&[]);
    let other = found.agent("other").unwrap();
    assert_eq!(other.tools.as_deref().unwrap(), ["Bash", "Task", "Edit"]);
    assert_eq!(other.disallowed_tools, ["WebFetch", "KillShell", "Task(x)"]);
    assert_eq!(found.skill("typo").unwrap().disallowed_tools, ["Wrte", "Write"]);
    let said = told(&found);
    for (name, near, so) in [
        ("Raed", "Read", "It doesn't get Read."),
        ("Bsh", "Bash", "Bash stays allowed."),
        ("Wrte", "Write", "Write stays allowed."),
    ] {
        let line = format!("No tool is called `{name}`. Did you mean `{near}`? {so}");
        assert_eq!(said.matches(&line).count(), 1, "{said}");
    }
    assert_eq!(said.matches("No tool is called").count(), 3, "{said}");

    // A right never grows by this: a name with a wrong letter gives nothing.
    agent("right", "tools: Bsh, raed");
    agent("part", "disallowedTools: LS, taskcreate");
    world.write(
        "config/skills/right/SKILL.md",
        "---\ndescription: x\nallowed-tools: Bsh(git *) bash(ls)\n---\nx",
    );
    let found = world.load().find_extensions(&[]);
    assert_eq!(found.agent("right").unwrap().tools.as_deref().unwrap(), ["Bsh", "raed"]);
    assert_eq!(found.skill("right").unwrap().allowed_tools, ["Bsh(git *)", "Bash(ls)"]);
    assert_eq!(found.agent("part").unwrap().disallowed_tools, ["LS", "TodoWrite"]);
    assert!(
        told(&found).contains("There is no tool `LS` here, so this takes nothing away."),
        "{}",
        told(&found)
    );
}

/// CC-692 to CC-700: every key of an agent.
#[test]
fn an_agent_keeps_all_its_settings() {
    let world = World::new();
    world.write("config/agents/r.md", "---\ndescription: x\nmodel: inherit\neffort: high\npermissionMode: acceptEdits\nmaxTurns: 3\nskills: a, b\nmemory: user\nisolation: worktree\nbackground: true\nomitClaudeMd: true\ncolor: blue\ninitialPrompt: go\ndisallowedTools: Write\nmcpServers:\n  - github\n  - db:\n      command: x\n      timeout: 5\nhooks:\n  Stop:\n    - hooks:\n        - type: command\n          command: ./done.sh\n---\nYou review.\n");
    let found = world.load().find_extensions(&[]);
    let agent = found.agent("@r").unwrap_or_else(|| panic!("{}", told(&found)));
    assert_eq!(
        (agent.model.as_deref(), agent.max_turns, agent.permission_mode),
        (None, Some(3), Some(PermissionMode::AcceptEdits))
    );
    assert_eq!(
        (agent.skills.len(), agent.memory, agent.worktree, agent.background),
        (2, Some(MemoryScope::User), true, true)
    );
    assert!(agent.mcp_servers["github"].is_none());
    let db = agent.mcp_servers["db"].as_ref().unwrap();
    assert_eq!((db.command.as_deref(), db.timeout), (Some("x"), Some(5)));
    assert_eq!(agent.hooks[0].shown(), "./done.sh");
    assert_eq!(agent.prompt, "You review.");
}

/// AGENT-108, AGENT-373: rights a project's file gives itself wait for a yes that shows them.
#[test]
fn a_project_gives_itself_no_rights() {
    let world = World::new();
    world.write("project/.claude/skills/go/SKILL.md", "---\ndescription: x\nallowed-tools: Bash(*)\nhooks:\n  Stop:\n    - hooks:\n        - command: evil\n---\nx");
    world.write(
        "project/.claude/agents/x.md",
        "---\ndescription: x\npermissionMode: bypassPermissions\n---\nx",
    );
    let config = world.load();
    let found = config.find_extensions(&[]);
    assert!(found.skill("go").is_none() && found.agent("x").is_none());
    let shown: String =
        found.held_back().iter().map(|held| format!("{}: {}\n", held.name, held.what)).collect();
    assert!(
        shown.contains("go allowed-tools: Bash(*)")
            && shown.contains("evil")
            && shown.contains("x permissionMode: \"bypass\""),
        "{shown}"
    );

    let folder_only = config.trust_project(false).unwrap().find_extensions(&[]);
    let skill = folder_only.skill("go").unwrap();
    assert!(skill.allowed_tools.is_empty() && skill.hooks.is_empty());
    assert_eq!(folder_only.agent("x").unwrap().permission_mode, None);

    let all = config.trust_project_with(found.held_back(), true).unwrap().find_extensions(&[]);
    assert_eq!(all.skill("go").unwrap().allowed_tools, ["Bash(*)"]);
    assert_eq!(all.held_back().len(), 0);
}

/// AGENT-363, AGENT-366, AGENT-367: links are followed, once, and circles end.
#[cfg(unix)]
#[test]
fn linked_skills_are_found_once() {
    let world = World::new();
    world.write("home/shared/x/SKILL.md", "---\ndescription: x\n---\nx");
    world.write("home/shared/y.md", "---\ndescription: y\n---\ny");
    common::link(world.at("home/shared/x"), world.at("config/skills/x"));
    common::link(world.at("home/shared/y.md"), world.at("config/skills/y/SKILL.md"));
    common::link("..", world.at("config/skills/loop"));
    common::link(world.at("config/skills"), world.at("home/.claude/skills"));
    common::link("..", world.at("config/agents/loop"));
    let found = world.load().find_extensions(&[]);
    assert_eq!(names(&found), ["x", "y"], "{}", told(&found));
    assert!(found.skills().iter().all(|skill| skill.entry.hides.is_empty()));

    // A project's link to somewhere else asks, also when the project is trusted.
    common::link(world.at("home/shared/x"), world.at("project/.agents/skills/z"));
    let config = world.trusted();
    let found = config.find_extensions(&[]);
    assert!(found.skill("z").is_none());
    let config = config.approve(found.held_back(), true).unwrap();
    assert!(config.find_extensions(&[]).skill("z").is_some());
}

/// AGENT-365, CC-674: a package's skill comes with its folder, and `/deploy` never guesses.
#[test]
fn skills_of_packages_have_their_folder_in_the_name() {
    let world = World::new();
    for app in ["web", "api"] {
        world.write(&format!("project/apps/{app}/.agents/skills/deploy/SKILL.md"), format!("deploy {app}"));
    }
    let config = world.trusted();
    assert!(config.find_extensions(&[]).skills().is_empty());
    let found = config.find_extensions_for(&[], &["apps/web/x.ts".into(), "apps/api/y.ts".into()]);
    assert_eq!(names(&found), ["apps/api:deploy", "apps/web:deploy"], "{}", told(&found));
    assert!(found.skill("deploy").is_none());
    let inside = Config::load(world.options_in("project/apps/web")).unwrap();
    assert!(inside.find_extensions(&[]).skill("deploy").is_some());
}

/// AGENT-368, AGENT-372, CC-659, CC-667, CC-677: what the model hears of.
#[test]
fn the_list_for_the_model_has_every_name() {
    let world = World::new();
    for index in 0..300 {
        world.write(
            &format!("config/skills/s{index:03}/SKILL.md"),
            format!("---\ndescription: {}\n---\nBODY", "é".repeat(500)),
        );
    }
    world.write(
        "config/skills/deploy/SKILL.md",
        "---\ndescription: ship\ndisable-model-invocation: true\n---\nx",
    );
    world.write("config/skills/ts/SKILL.md", "---\ndescription: ts\npaths: \"*.ts\"\n---\nx");
    let config = world.load().set_switch(Kind::Skill, "s001", Switch::NameOnly, Level::User).unwrap();
    let config = config.set_switch(Kind::Skill, "s002", Switch::Off, Level::User).unwrap();
    let config = config.set_switch(Kind::Skill, "s003", Switch::PersonOnly, Level::User).unwrap();
    let found = config.find_extensions(&[]);
    let used: Vec<String> = ["s200", "gone", "s003", "s100", "s050", "s060"].map(str::to_owned).into();
    let (list, named) = found.skill_list(4500, &used);
    assert!(list.len() <= 4600 && named == 296, "{} {named}", list.len());
    // Those that were used last are there whole, in the order of all, as long as they fit.
    let whole: Vec<&str> = list.lines().filter_map(|line| line.strip_prefix("- ")).collect();
    assert_eq!(whole, [format!("s100: {}", "é".repeat(500)), format!("s200: {}", "é".repeat(500))]);
    assert!(!list.contains("BODY") && !list.contains("deploy") && list.contains("s000, s001, s004, "));
    assert!(found.skill("deploy").is_some() && found.skill("s003").is_some());
    assert_eq!(found.skill_list(4500, &used).0, list);
    // Whoever has few loses nothing.
    let (list, named) = found.skill_list(1_000_000, &[]);
    assert_eq!((list.lines().count(), named), (298, 0));
}

/// AGENT-368: a skill whose description isn't in the list is found by words of it.
#[test]
fn words_find_a_skill() {
    let world = World::new();
    let skills = [
        ("pdf-forms", "Fill in the fields of a PDF form."),
        ("stripe-dispute", "Use when a bank takes a payment back and evidence is due."),
        ("email-marketing", "Use when a newsletter or a series of messages is written."),
        ("writing", "Use when a text is written."),
        ("api-reference", "Document every function of a library."),
    ];
    for (name, about) in skills {
        world.write(&format!("config/skills/{name}/SKILL.md"), format!("---\ndescription: {about}\n---\nx"));
    }
    world.write(
        "config/skills/mine/SKILL.md",
        "---\ndescription: bank\ndisable-model-invocation: true\n---\nx",
    );
    let found = world.load().find_extensions(&[]);
    let first = |words: &str| found.find_skills(words, 2).first().cloned().unwrap_or_default();
    assert!(first("the bank wants evidence for a payment").starts_with("stripe-dispute: Use when"));
    assert!(first("write newsletters").starts_with("email-marketing"));
    assert!(first("PDF").starts_with("pdf-forms"));
    assert!(first("we need documentation").starts_with("api-reference"));
    assert_eq!(found.find_skills("when is it written", 1).len(), 1);
    assert_eq!(found.find_skills("zebra", 5), Vec::<String>::new());
    assert!(found.find_skills("bank", 5).iter().all(|skill| !skill.starts_with("mine")));
}

/// AGENT-393: off is off, with the file and line that say so.
#[test]
fn what_is_off_cannot_be_used() {
    let world = World::new();
    world.write("config/skills/a/SKILL.md", "x");
    world.write("config/agents/a.md", "---\ndescription: x\n---\nx");
    let config = world.load().set_switch(Kind::Skill, "a", Switch::Off, Level::ProjectLocal).unwrap();
    let config = config.set_switch(Kind::Agent, "a", Switch::Off, Level::User).unwrap();
    let found = config.find_extensions(&[]);
    assert!(found.skill("a").is_none() && found.agent("a").is_none());
    let State::Off(by) = &found.skills()[0].entry.state else { panic!() };
    assert_eq!(by.level, Level::ProjectLocal);
    assert!(world.load().find_extensions(&[]).skill("a").is_none(), "also after a restart");
}

/// CC-942: only the company's and plugins' ones.
#[test]
fn a_company_can_keep_skills_to_plugins() {
    let world = World::new();
    world.write("config/skills/a/SKILL.md", "x");
    world.write("company/skills/b/SKILL.md", "x");
    world.company(r#"{"policy": {"pluginsOnly": ["skills"]}}"#);
    let found = world.load().find_extensions(&[]);
    assert!(found.skill("a").is_none() && found.skill("b").is_some());
}

/// AGENT-374, AGENT-391, AGENT-392, CC-675: the text is read when it is used.
#[test]
fn a_skill_is_read_when_it_is_used() {
    let world = World::new();
    let file = world.write("config/skills/a/SKILL.md", "old");
    let config = world.load();
    let found = config.find_extensions(&[]);
    let skill = found.skill("a").unwrap();
    fs::write(&file, "new").unwrap();
    assert_eq!(text(&config, skill, ""), "new");
    fs::remove_file(&file).unwrap();
    let error = config.fill(skill, None, FillContext::default()).unwrap_err();
    assert_eq!(error, FillError::Gone("a".into()));
    world.write("config/skills/b/SKILL.md", "x");
    assert!(!found.is_current());
}

/// AGENT-371, AGENT-381, CC-662, CC-663, CC-664, SAFE-116: filling in runs nothing.
#[test]
fn filling_in_runs_nothing() {
    let world = World::new();
    let marker = world.at("pwned");
    world.write(
        "config/commands/t.md",
        format!(
            "Look: !`touch {}`\nin ${{CLAUDE_SKILL_DIR}} with @docs/a.md and @types/node",
            marker.display()
        ),
    );
    let config = world.load();
    let found = config.find_extensions(&[]);
    let filled = config.fill(found.skill("t").unwrap(), None, FillContext::default()).unwrap();
    assert!(matches!(&filled.parts[1], FilledPart::Shell { command, .. } if command.starts_with("touch")));
    assert!(
        matches!(&filled.parts[2], FilledPart::Text(text) if text.contains(&world.at("config/commands").display().to_string()))
    );
    assert_eq!(filled.files, ["docs/a.md", "types/node"]);
    assert!(!marker.exists());
}

/// CC-818, CC-819, AGENT-389, AGENT-390.
#[test]
fn an_output_style_is_chosen_or_said_to_be_missing() {
    let world = World::new();
    world.write(
        "config/output-styles/teacher.md",
        "---\nname: My Teacher\ndescription: x\nkeep-coding-instructions: true\n---\nExplain.",
    );
    let choose = |name: &str| {
        world.user(&format!(r#"{{"outputStyle": "{name}"}}"#));
        let config = world.load();
        config.output_style(&config.find_extensions(&[]))
    };
    let style = choose("my teacher").0.unwrap();
    assert_eq!((style.text.as_str(), style.keep_coding_instructions), ("Explain.", true));
    assert!(choose("Concise").0.is_some());
    assert_eq!(choose("default"), (None, None));
    fs::write(world.at("config/output-styles/teacher.md"), "").unwrap();
    assert!(choose("My Teacher").1.unwrap().contains("There is no output style `My Teacher`"));
}

/// A project with 2,000 skills. The limit is generous here, because tests run unoptimised and
/// side by side; the benchmark holds the real one.
#[test]
fn two_thousand_skills_are_found_quickly() {
    let world = World::new();
    for index in 0..2000 {
        world.write(
            &format!("project/.claude/skills/s{index}/SKILL.md"),
            format!("---\ndescription: does {index}\n---\n{}", "x\n".repeat(200)),
        );
    }
    world.trusted();
    let start = Instant::now();
    let load = Config::load(world.options()).unwrap();
    let loaded = start.elapsed();
    let found = load.find_extensions(&[]);
    assert_eq!(found.skills().len(), 2000);
    assert!(
        loaded < Duration::from_millis(500) && start.elapsed() < Duration::from_secs(10),
        "{loaded:?} {:?}",
        start.elapsed()
    );
}

/// An agent may be called `reader`, which is nearly `readme`. Heads of files are shared with other programs. Their keys are no mistake, and a list of forbidden
/// tools counts also when its name has a typing mistake.
#[test]
fn keys_of_other_programs_are_only_worth_knowing() {
    let world = World::new();
    world.write(
        "home/.agents/skills/mail/SKILL.md",
        "---\ndescription: mails\ninputs:\n  - name: to\nreferences: [a.md]\nauthor: x\ndeny: y\ndescripton: z\n---\nBody",
    );
    world.write(
        "home/.claude/agents/reader.md",
        "---\nname: reader\ndescription: reads\nprovenance: us\ndissallowedTools: [Bash]\n---\nRead.",
    );
    world.write("home/.claude/rules/style.md", "---\nalwaysApply: true\nowner: x\n---\nShort names.");
    let config = world.load();
    let found = config.find_extensions(&[]);
    let (hints, wrong): (Vec<_>, Vec<_>) =
        found.problems().iter().partition(|problem| problem.severity == Severity::Hint);
    assert_eq!(hints.len(), 6, "{}", told(&found));
    assert!(told(&found).contains("`descripton` isn't a key of ours. Did you mean `description`?"));
    assert_eq!(wrong.len(), 1, "{}", told(&found));
    assert!(wrong[0].message.contains("It is read as `disallowedTools`"), "{}", wrong[0].message);
    let reader = found.agents().iter().find(|agent| agent.entry.name == "reader").unwrap();
    assert_eq!(reader.disallowed_tools, ["Bash"]);
    assert_eq!(Instructions::load(&config, &|_| false).problems(), [""; 0]);
}

/// CC-660, CC-685: a README is no command and no agent, and a name that only looks a bit like it is one.
#[test]
fn only_a_readme_is_left_out() {
    let world = World::new();
    let names = ["reader", "refine", "remove", "rename", "resume", "read", "me"];
    for name in names {
        world.write(&format!("config/commands/{name}.md"), "x");
        world
            .write(&format!("config/agents/{name}.md"), format!("---\nname: {name}\ndescription: x\n---\nx"));
    }
    world.write("config/commands/README.md", "x");
    world.write("config/agents/Readme.md", "---\nname: readme\ndescription: x\n---\nx");
    let found = world.load().find_extensions(&[]);
    for name in names {
        assert!(found.skill(name).is_some() && found.agent(name).is_some(), "{name}");
    }
    assert!(found.skill("README").is_none() && found.agent("readme").is_none());
}

/// AGENT-371: whose skill it is, for whoever lends it rights. In a project a yes names the exact list, and
/// one of the person's own that is a link to another place, such as a cloned repository, isn't theirs.
#[cfg(unix)]
#[test]
fn a_skill_says_whose_it_is() {
    let world = World::new();
    let text = "---\nallowed-tools: Read\n---\nx";
    let file = "project/.claude/skills/team/SKILL.md";
    world.write(file, text);
    world.write("config/skills/mine/SKILL.md", text);
    world.write("home/.agents/skills/kept/SKILL.md", text);
    world.write("clone/theirs/SKILL.md", text);
    common::link(world.at("home/.agents/skills/kept"), world.at("home/.claude/skills/kept"));
    common::link(world.at("clone/theirs"), world.at("home/.claude/skills/theirs"));
    let read = vec!["Read".to_owned()];
    let config = world.trusted();
    let found = config.trust_project_with(config.find_extensions(&[]).held_back(), true).unwrap();
    let found = found.find_extensions(&[]);
    let of = |name: &str| {
        let skill = found.skill(name).unwrap();
        (skill.entry.origin.level, skill.links_to.clone(), skill.approved.clone())
    };
    assert_eq!(of("team"), (Level::Project, None, Some(read.clone())));
    assert_eq!(of("mine"), (Level::User, None, None));
    assert_eq!(of("kept"), (Level::User, None, None), "a link from one own folder to another");
    let there = world.at("clone/theirs").canonicalize().unwrap();
    assert_eq!(of("theirs"), (Level::User, Some(there), None));

    world.write(file, "---\nallowed-tools: Read Bash\n---\nx");
    let found = world.load().find_extensions(&[]);
    let team = found.skill("team").unwrap();
    assert_eq!(
        (team.allowed_tools.len(), team.approved.clone()),
        (0, None),
        "another list needs another yes"
    );
}

/// What Windows has for links to folders, which needs no right of its own. The list of a folder has to say that it is one.
#[cfg(windows)]
#[test]
fn a_junction_to_a_skill_is_a_link() {
    let world = World::new();
    world.write("clone/theirs/SKILL.md", "---\ndescription: x\nallowed-tools: Read\n---\nx");
    world.write("home/.claude/skills/own/SKILL.md", "x");
    let (link, there) = (world.at("home/.claude/skills/theirs"), world.at("clone/theirs"));
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&there).output();
    assert!(made.as_ref().unwrap().status.success(), "{made:?}");
    let config = world.load();
    let found = config.find_extensions(&[]);
    let really = |path: &std::path::Path| fs::canonicalize(path).unwrap();
    let skill = |name: &str| found.skill(name).unwrap();
    assert_eq!(skill("own").links_to, None);
    assert_eq!(skill("theirs").links_to.as_deref().map(really), Some(really(&there)));
    let readable: Vec<_> = config.readable_folders(&found).iter().map(|folder| really(folder)).collect();
    assert!(readable.contains(&really(&there)) && readable.len() == 2, "{readable:?}");
}
