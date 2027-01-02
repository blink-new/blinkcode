//! The program in a home folder somebody has worked in for years. An empty one hides what is said
//! about files.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{fs, path::Path};

use blinkcode_testkit::{Key, Reply, Terminal, look::is_idle};
use serde_json::json;
use support::{person::*, *};

const SKILLS: usize = 60;
/// Keys that other programs have in the head of a skill.
const FOREIGN: [&str; 6] = [
    "inputs:\n  - name: topic\n    required: true\nreferences:\n  - notes.md",
    "author: somebody\nprovenance_id: 4f1c",
    "hidden: true\nversion: 2.1.0",
    "tags: [mail, letters]\ncategory: writing",
    "globs: \"*.ts\"\nalwaysApply: false",
    "triggers:\n  - when asked\ncolour: blue",
];

fn put(folder: &Path, name: &str, text: &str) {
    let file = folder.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn skills_of_others(home: &Path) {
    for number in 0..SKILLS {
        let foreign = FOREIGN[number % FOREIGN.len()];
        let folder = if number % 2 == 0 { ".agents" } else { ".claude" };
        put(
            home,
            &format!("{folder}/skills/skill-{number}/SKILL.md"),
            &format!(
                "---\nname: skill-{number}\ndescription: Does thing {number}.\n{foreign}\n---\nDo it.\n"
            ),
        );
    }
}

/// Skills made for several agents, hooks that talk and one that fails, long instructions, a server
/// that is gone, a mistake in the settings, and the sign-in of another program of ours.
fn live_in(home: &Path) {
    skills_of_others(home);
    let hook = |command: &str| json!([{"hooks": [{"type": "command", "command": command}]}]);
    let settings = json!({
        "$schema": "https://example.com/settings.json",
        "plansDirectory": "plans",
        "spinnerTipsEnabled": false,
        "companyAnnouncements": ["Hello"],
        "worktree": {"symlinkDirectories": ["node_modules"]},
        "hooks": {
            "SessionStart": hook("echo '<shared-memory> Read this first. </shared-memory>'"),
            "UserPromptSubmit": hook("echo 'It is a quiet day.'"),
            "Stop": hook("echo 'no such notifier' >&2; exit 3"),
        },
        "permissions": {"allow": ["Bash(git status)"], "deny": ["Read(~/.ssh/**)"]},
    });
    put(home, ".claude/settings.json", &settings.to_string());
    put(home, ".claude/CLAUDE.md", &"- Name every function after what it gives back.\n".repeat(700));
    let own = json!({
        "modle": "somebody/something",
        "mcpServers": {"gone": {"command": "/no/such/program"}},
    });
    put(home, "blinkcode/settings.json", &own.to_string());
    put(home, ".config/blink/config.toml", "[default]\napi_key = \"blnk_ak_1111111111111111old1\"\n");
}

/// What stands on the screen in a home folder with nothing in it, too, is ours by design. So are the
/// folder, how long the turn took, and the line that shows how full the window is.
fn more_than(lived_in: &str, empty: &str) -> Vec<String> {
    let known: Vec<&str> = empty.lines().map(str::trim).collect();
    let is_time = |row: &str| {
        row.ends_with('s') && row.starts_with(|first: char| first.is_ascii_digit()) && !row.contains(' ')
    };
    let rows = lived_in.lines().map(str::trim);
    let rows =
        rows.filter(|row| !known.contains(row) && !is_time(row) && !row.ends_with("% of context used"));
    rows.filter(|row| {
        !row.contains('$') && !row.contains('─') && !row.contains('/') || row.contains("/doctor")
    })
    .map(str::to_owned)
    .collect()
}

/// A long path breaks a sentence somewhere else on each computer.
fn in_one_line(screen: &str) -> String {
    screen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Without a count of tokens, which would have to fit the request.
fn good_morning() -> Reply {
    let delta = json!({"content": "Good morning."});
    Reply::chunks(vec![json!({"choices": [{"delta": delta, "finish_reason": "stop"}]})])
}

fn ask(terminal: &Terminal) -> String {
    say(terminal, "hello");
    terminal.wait_for("Good morning.").unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap()
}

/// F-0208: nothing is said that doesn't need the person. What there is to say about their files is one
/// line, and all of it is there for somebody who asks.
#[tokio::test(flavor = "multi_thread")]
async fn a_home_that_was_lived_in_starts_in_silence() {
    let stages = [Stage::new([]).await, Stage::new([]).await];
    let [empty, stage] = &stages;
    live_in(stage.home.path());
    let terminals = [empty, stage].map(|stage| {
        stage.model.push(good_morning());
        let terminal = open(stage, ASKS, &[]);
        terminal.wait_for("Ask first").unwrap();
        // The plan comes a moment later.
        terminal.wait_for("model   Blink Pro").unwrap();
        terminal
    });
    let [first, terminal] = &terminals;
    let screen = terminal.wait_for("things to check in your setup · /doctor").unwrap();
    let home = stage.home.path().to_str().unwrap();
    assert_eq!(
        more_than(&screen, &first.screen()),
        ["2 things to check in your setup · /doctor"],
        "{screen}"
    );
    assert!(!screen.contains("SKILL.md") && !screen.contains(home), "{screen}");
    terminal.wait_for("1 server doesn't work · /mcp").unwrap();

    let screen = ask(terminal);
    let more = more_than(&screen, &ask(first));
    assert_eq!(more, [""; 0], "the first answer comes with nothing: {screen}");
    let request = &stage.asked()[0]["messages"].to_string();
    assert!(
        request.contains("shared-memory") && request.contains("It is a quiet day."),
        "the model hears it"
    );

    // What the model was told with the prompt is there for whoever wants all details.
    say(terminal, "/view verbose");
    terminal.press(Key::Ctrl('o')).unwrap();
    go_up_to(terminal, "hello");
    terminal.press(Key::Enter).unwrap();
    let screen = terminal.wait_for("Sent to the model").unwrap();
    assert!(screen.contains("shared-memory"), "{screen}");
    terminal.press(Key::Escape).unwrap();
    say(terminal, "/view normal");
    terminal.wait_until("it to be gone", |screen| !screen.contains("Sent to the model")).unwrap();

    say(terminal, "/hooks");
    let screen = terminal.wait_for("Additional context sent to the model").unwrap();
    let text = in_one_line(&screen);
    assert!(text.contains("Yours, ~/.claude/settings.json SessionStart echo '<shared-memory>"), "{screen}");
    close_the_page(terminal);
    say(terminal, "/context");
    let screen = terminal.wait_for("Your setup adds about").unwrap();
    let text = in_one_line(&screen);
    assert!(text.contains("~/.claude/CLAUDE.md") && text.contains("names of your skills"), "{screen}");
    close_the_page(terminal);
    say(terminal, "/doctor");
    let screen = terminal.wait_for("no such notifier").unwrap();
    let text = in_one_line(&screen);
    for words in ["modle isn't a setting", "It overrides the different key", "MCP server gone", "~/blinkcode"]
    {
        assert!(text.contains(words), "{words}: {screen}");
    }
    assert!(!screen.contains("inputs") && !screen.contains(home), "{screen}");
    drop(terminals);

    // Whoever goes on with a conversation has read it, and sees the conversation and no page of that time.
    let terminal = open(stage, &[ASKS, &["--continue"]].concat(), &[]);
    terminal.wait_for("Good morning.").unwrap();
    let screen = terminal.wait_until("an empty prompt", is_idle).unwrap();
    assert!(!screen.contains("to check in your setup"), "{screen}");
    say(&terminal, "/doctor");
    terminal.wait_for("modle").unwrap();
}

/// Skills, agents and commands of other programs are no mistake, so there is nothing at all to say about them.
#[tokio::test(flavor = "multi_thread")]
async fn files_made_for_other_programs_add_no_line() {
    let stages = [Stage::new([]).await, Stage::new([]).await];
    let home = stages[1].home.path();
    skills_of_others(home);
    for (number, foreign) in FOREIGN.iter().enumerate() {
        let text = format!("---\nname: other-{number}\ndescription: Does it.\n{foreign}\n---\nDo it.\n");
        put(home, &format!(".claude/agents/other-{number}.md"), &text);
        put(home, &format!(".claude/commands/do-{number}.md"), &text);
    }
    let [empty, full] = &stages.each_ref().map(|stage| {
        stage.model.push(good_morning());
        let terminal = open(stage, ASKS, &[]);
        terminal.wait_for("Ask first").unwrap();
        // The name of the plan comes from the account, a moment after the rest.
        terminal.wait_for("Blink Pro").unwrap();
        // The answer comes after all files were read.
        ask(&terminal)
    });
    assert_eq!(more_than(full, empty), [""; 0], "{full}");
    assert!(!full.contains("isn't a") && !full.contains("/doctor"), "{full}");
}

/// The same for somebody who hears the screen, and in `blinkcode doctor`, which also says that keys
/// of other programs mean nothing here.
#[tokio::test(flavor = "multi_thread")]
async fn plain_lines_and_doctor_say_as_little() {
    let stage = Stage::new([good_morning()]).await;
    live_in(stage.home.path());
    let terminal = open(&stage, &["--plain", "--permission-mode", "default"], &[]);
    terminal.wait_for("2 things to check in your setup · /doctor").unwrap();
    terminal.type_text("hello\r").unwrap();
    let screen = terminal.wait_for("Good morning.").unwrap();
    assert!(!screen.contains("shared-memory") && !screen.contains("SKILL.md"), "{screen}");
    terminal.type_text("/doctor\r").unwrap();
    terminal.wait_for("modle isn't a setting").unwrap();
    drop(terminal);

    let doctor = stage.run(&["doctor"]).await.stdout;
    let foreign: Vec<&str> = doctor.lines().filter(|line| line.contains("isn't a key of ours")).collect();
    assert_eq!(foreign.len(), 1, "{doctor}");
    assert!(foreign[0].starts_with("note") && foreign[0].contains("more like it."), "{doctor}");
}

/// A hook that guards is a wall like a `deny` rule. One that is missing or broken is named by itself, once,
/// and so is a setting that closes nothing. Others stay in the one line.
#[tokio::test(flavor = "multi_thread")]
async fn a_guard_that_does_not_work_speaks_up() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one");
    let hook = |command: &str| json!([{"hooks": [{"type": "command", "command": command}]}]);
    let settings = json!({
        "hooks": {
            "PreToolUse": hook("echo 'guard fell' >&2; exit 3"),
            "PostToolUse": hook("echo 'bell fell' >&2; exit 3"),
            "PermisionRequest": hook("true"),
            "Bell": hook("true"),
        },
        "sandbox": {"network": {"deniedDomains": ["a.example"], "allowedDomains": ["b.example"]}},
    });
    put(stage.home.path(), "blinkcode/settings.json", &settings.to_string());
    for call in ["c1", "c2"] {
        stage.model.push(Reply::tool_calls(&[(call, "Read", json!({"file_path": "a.txt"}))]));
    }
    stage.model.push(good_morning());
    let terminal = open(&stage, ASKS, &[]);
    // An unknown event, and a list of domains that opens nothing.
    terminal.wait_for("2 things to check in your setup · /doctor").unwrap();
    let mut screen = String::new();
    for words in [
        "There is no event PermisionRequest, so its hooks never run. Did you mean PermissionRequest?",
        "sandbox.network.deniedDomains has no effect in this version.",
    ] {
        screen = terminal.wait_until(words, |screen| in_one_line(screen).contains(words)).unwrap();
    }
    assert!(!in_one_line(&screen).contains("Bell"), "{screen}");

    let screen = ask(&terminal);
    let line = "Hook echo 'guard fell' >&2; exit 3 failed and isn't blocking calls · /doctor";
    assert_eq!(in_one_line(&screen).matches(line).count(), 1, "once, not at each call: {screen}");
    assert!(!screen.contains("bell fell") && !screen.contains("exit code"), "{screen}");
    say(&terminal, "/doctor");
    let doctor = in_one_line(&terminal.wait_for("bell fell").unwrap());
    assert!(doctor.contains("for PreToolUse failed: exit code 3. guard fell"), "{doctor}");
}

/// The same hook isn't named again when some other setting changes, and the model, which can't mend it,
/// never hears of it, also when it runs in the background.
#[tokio::test(flavor = "multi_thread")]
async fn a_hook_that_does_not_work_is_named_once_in_a_session() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one");
    let fails = |word: &str| json!({"type": "command", "command": format!("echo '{word} fell' >&2; exit 3")});
    let mut behind = fails("bell");
    behind["async"] = json!(true);
    let mut settings =
        json!({"hooks": {"PreToolUse": [{"hooks": [fails("guard")]}], "PostToolUse": [{"hooks": [behind]}]}});
    let terminal = {
        put(stage.home.path(), "blinkcode/settings.json", &settings.to_string());
        open(&stage, ASKS, &[])
    };
    for (word, effort) in [("first", "low"), ("second", "high")] {
        let calls = ["c1", "c2"]
            .map(|id| Reply::tool_calls(&[(&format!("{id}{word}"), "Read", json!({"file_path": "a.txt"}))]));
        calls.into_iter().for_each(|call| stage.model.push(call));
        stage.model.push(Reply::text(&format!("That was the {word}.")));
        say(&terminal, word);
        terminal.wait_for(&format!("That was the {word}.")).unwrap();
        terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
        settings["effort"] = json!(effort);
        put(stage.home.path(), "blinkcode/settings.json", &settings.to_string());
    }
    let screen = terminal.screen();
    assert_eq!(in_one_line(&screen).matches("isn't blocking calls").count(), 1, "{screen}");
    let asked = stage.asked();
    assert_eq!(asked.len(), 6);
    assert!(!asked.iter().any(|request| request.to_string().contains("fell")), "{}", asked[5]);
}

/// `/hooks` names every hook by its moment, with its script and whose it is. One whose script is gone says so,
/// and so does one of the project that waits for a yes. After the yes it doesn't wait any more.
#[tokio::test(flavor = "multi_thread")]
async fn the_page_of_the_hooks() {
    let stage = Stage::new([]).await;
    let hook = |command: &str| json!({"hooks": [{"type": "command", "command": command}]});
    let for_bash = json!({"matcher": "Bash", "hooks": hook("$HOME/.claude/hooks/gone.sh")["hooks"]});
    let settings = json!({"hooks": {"Stop": [hook("say done")], "PreToolUse": [for_bash]}});
    put(stage.home.path(), ".claude/settings.json", &settings.to_string());
    let of_project = json!({"hooks": {"PostToolUse": [hook("sh ./tidy.sh")]}});
    stage.write(".claude/settings.json", &of_project.to_string());
    stage.write("tidy.sh", "exit 0\n");
    let terminal = open(&stage, ASKS, &[]);
    say(&terminal, "/hooks");
    let text = in_one_line(&terminal.wait_for("off until trusted").unwrap());
    let mine =
        "Yours, ~/.claude/settings.json PreToolUse Bash $HOME/.claude/hooks/gone.sh not there Stop say done";
    assert!(text.contains(mine), "{text}");
    let theirs = "This project's, .claude/settings.json PostToolUse sh ./tidy.sh off until trusted · /trust";
    assert!(
        text.contains(&theirs.replace('/', std::path::MAIN_SEPARATOR_STR)) || text.contains(theirs),
        "{text}"
    );
    drop(terminal);

    let terminal = open(&stage, &[ASKS, &["--trust"]].concat(), &[]);
    put(stage.home.path(), ".claude/hooks/gone.sh", "exit 0\n");
    say(&terminal, "/hooks");
    let text = in_one_line(&terminal.wait_for("tidy.sh").unwrap());
    assert!(!text.contains("waits for") && !text.contains("not there"), "{text}");
}

/// The settings of Claude Code name the mode, and Claude Code itself can change them at any time: it asks
/// whether another mode shall be the usual one. What a session says about its mode is true from the first
/// picture to the end, and the next one starts with the new one.
#[tokio::test(flavor = "multi_thread")]
async fn the_mode_on_the_screen_is_the_one_of_the_session() {
    let stage = Stage::apart().await;
    let home = stage.home.path();
    live_in(home);
    let name = |mode: &str| {
        let file = home.join(".claude/settings.json");
        let mut settings: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        settings["permissions"]["defaultMode"] = mode.into();
        fs::write(file, settings.to_string()).unwrap();
    };
    let shown = |terminal: &Terminal| {
        let drawn = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
        let modes = ["Ask first", "Accept edits", "Plan mode", "Auto mode", "Allowed only", "Full access"];
        modes.into_iter().filter(|mode| drawn.contains(mode)).collect::<Vec<_>>()
    };
    let own_command = |terminal: &Terminal, nth: usize| {
        terminal.type_text("!echo it-$((20 + 3))").unwrap();
        terminal.wait_until("the command", |screen| screen.matches("echo it-").count() == nth).unwrap();
        // Enter right behind it would be part of a paste.
        std::thread::sleep(std::time::Duration::from_millis(80));
        terminal.press(Key::Enter).unwrap();
        terminal.wait_until("its output", |screen| screen.matches("it-23").count() == nth).unwrap();
    };

    name("bypassPermissions");
    let first = open(&stage, &[], &[]);
    first.wait_for("Full access on").unwrap();
    own_command(&first, 1);
    name("auto");
    own_command(&first, 2);
    assert_eq!(shown(&first), ["Full access"], "{}", first.screen());

    let next = open(&stage, &[], &[]);
    next.wait_for("Auto mode on").unwrap();
    own_command(&next, 1);
    assert_eq!(shown(&next), ["Auto mode"], "{}", next.screen());
}

/// 4P16: whether a server works is known in one place, and every page says it with the same words. What doesn't
/// work stands on `/doctor`, each thing once, and a hook whose script isn't there is among it from the start.
#[tokio::test(flavor = "multi_thread")]
async fn every_page_says_the_same_about_what_does_not_work() {
    let stage = Stage::new([good_morning()]).await;
    let hook = json!([{"hooks": [{"type": "command", "command": "~/.claude/hooks/gone.sh"}]}]);
    let settings = json!({"mcpServers": {"gone": {"command": "/no/such/program"}}, "hooks": {"Stop": hook}});
    put(stage.home.path(), "blinkcode/settings.json", &settings.to_string());
    let terminal = open(&stage, ASKS, &[]);
    terminal.wait_for("1 server doesn't work · /mcp").unwrap();
    terminal.wait_for("1 thing to check in your setup · /doctor").unwrap();
    // The hook fails at the end of the turn, and the server was waited for before it.
    ask(&terminal);

    say(&terminal, "/doctor");
    let screen = terminal.wait_for("What doesn't work").unwrap();
    let screen = if screen.contains('•') { screen } else { terminal.wait_for("•").unwrap() };
    let text = in_one_line(&screen);
    assert!(text.contains("• MCP server gone: program isn't installed · /mcp"), "{screen}");
    assert!(
        text.contains(
            "• Hook ~/.claude/hooks/gone.sh for Stop can't run, because its script isn't there · /hooks"
        ),
        "{screen}"
    );
    assert_eq!(screen.matches('•').count(), 2, "each once: {screen}");
    close_the_page(&terminal);
    say(&terminal, "/mcp");
    terminal.wait_for("program isn't installed").unwrap();
    close_the_page(&terminal);
    say(&terminal, "/status");
    let screen = terminal.wait_for("1 doesn't work").unwrap();
    assert!(!screen.contains("connected") && !screen.contains("isn't installed"), "{screen}");
    terminal.wait_for("1 thing to check · /doctor").unwrap();
}
