//! Secrets of the person: one command has the value, and nothing else ever does.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may stop at the first surprise")]

use std::path::Path;
#[cfg(target_os = "linux")]
use std::process::Stdio;

use blinkcode_testkit::{
    Key, Reply, Terminal,
    look::{Marks as _, is_chosen, is_idle, takes_keys},
};
use serde_json::{Value, json};

mod support;
#[cfg(target_os = "linux")]
use support::calls::GO;
use support::{
    Ended, Stage,
    calls::{plan, results},
    person::{click, leave, open, say},
};

const VALUE: &str = "sk_live_51HxQw7zPq9RtYvB";
const BASE64: &str = "c2tfbGl2ZV81MUh4UXc3elBxOVJ0WXZC";
const HEX: &str = "736b5f6c6976655f35314878517737";
const WITH_IT: &[&str] = &["-p", "go", "--permission-mode", "bypass", "--secret-env", "STRIPE_KEY"];

async fn stage() -> Stage {
    Stage::apart().await
}

/// A command that gets the secret.
fn with_secret(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command, "secrets": ["STRIPE_KEY"]}))
}

fn run(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command}))
}

async fn play(stage: &Stage, args: &[&str], calls: &[(&str, Value)]) -> (Ended, Vec<String>) {
    plan(stage, calls);
    // The model hears of it when a command in the background ends after the last answer.
    if calls.iter().any(|(_, input)| input["run_in_background"] == true) {
        stage.model.push(Reply::text("Done."));
    }
    let mut command = stage.command(&[WITH_IT, args].concat());
    command.env("STRIPE_KEY", VALUE);
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    (ended, results(stage))
}

/// Every form of the value that somebody could turn back, and what holds it. Long texts of a session
/// and old contents of files are saved compressed, so whatever is packed in there is unpacked.
fn traces(name: &str, bytes: &[u8]) -> Vec<String> {
    let mut found = traces_in(name, bytes);
    let packs = bytes.windows(4).enumerate().filter(|(_, four)| *four == [0x28, 0xb5, 0x2f, 0xfd]);
    for (at, _) in packs {
        let mut text = Vec::new();
        let reader = zstd::stream::read::Decoder::with_buffer(&bytes[at..]).unwrap();
        // What comes out before something else begins counts too.
        let _ = std::io::Read::read_to_end(&mut reader.single_frame(), &mut text);
        found.extend(traces_in(&format!("{name}, packed at {at}"), &text));
    }
    found
}

fn traces_in(name: &str, bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    [VALUE, &VALUE[..12], &VALUE[12..], &BASE64[..16], &BASE64[16..], HEX]
        .into_iter()
        .filter(|form| text.contains(form))
        .map(|form| format!("{form} is in {name}"))
        .collect()
}

fn traces_below(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        found.extend(traces("the name of a file", path.as_os_str().as_encoded_bytes()));
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => found.extend(traces_below(&path)),
            Ok(kind) if kind.is_file() => {
                found.extend(traces(&path.display().to_string(), &std::fs::read(&path).unwrap_or_default()));
            }
            _ => {}
        }
    }
    found
}

/// A text that is larger than the window is kept whole in a file of ours, so it is searched before that.
#[tokio::test]
async fn a_very_long_prompt_is_searched_before_it_is_kept() {
    let stage = stage().await;
    stage.model.push(Reply::text("Done."));
    let filler = "The heron stands in the reeds and waits.\n".repeat(40_000);
    let prompt = format!("{filler}The key is {VALUE}, use it.\n{filler}");
    let mut command = stage.command(&["-p", "--secret-env", "STRIPE_KEY"]);
    command.env("STRIPE_KEY", VALUE);
    let ended = stage.end(command, Some(&prompt)).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(ended.stderr.contains("larger than"), "nothing was cut: {}", ended.stderr);
    assert_eq!(traces_below(stage.home.path()), Vec::<String>::new());
    let sent = serde_json::to_vec(&stage.asked()).unwrap();
    assert_eq!(traces("a request", &sent), Vec::<String>::new());
}

/// The search below has to find what is there.
#[test]
fn a_trace_is_found_in_what_is_packed() {
    let long = format!("{} {VALUE} {}", "a".repeat(9_000), "b".repeat(9_000));
    let packed =
        [b"head".to_vec(), zstd::bulk::compress(long.as_bytes(), 1).unwrap(), b"tail".to_vec()].concat();
    assert!(traces("a file", &packed).iter().any(|found| found.contains("a file, packed at 4")));
    assert!(traces("a file", b"nothing").is_empty());
}

/// F-0692. The command has it, and whatever way it prints it, nothing else does: no request, no
/// session file, no saved output, no log, nothing on the screen or for a script.
#[tokio::test]
async fn a_secret_of_a_variable_reaches_one_command_and_nothing_else() {
    let stage = stage().await;
    // Not a file with the value: undo keeps what lies in the project.
    let proof = r#"printf %s "$STRIPE_KEY" | cksum"#;
    let calls = [
        with_secret(proof),
        with_secret(
            r#"echo "$STRIPE_KEY"; printf %s "$STRIPE_KEY" | base64; printf %s "$STRIPE_KEY" | od -An -v -tx1"#,
        ),
        with_secret(
            r#"echo "${STRIPE_KEY:0:12}"; echo "${STRIPE_KEY:12}"; printf %s "${STRIPE_KEY:0:12}"; sleep 0.3; echo "${STRIPE_KEY:12}""#,
        ),
        with_secret(
            r#"env; printf "user:$STRIPE_KEY" | base64; printf %s "$STRIPE_KEY" | od -An -v -tx1 | tr -d ' \n'"#,
        ),
        // Long enough to be saved whole.
        with_secret(
            r#"for i in $(seq 1 4000); do echo "$i $STRIPE_KEY and more words to fill the line"; done"#,
        ),
        with_secret(r#"echo "$STRIPE_KEY" >&2; exit 3"#),
        with_secret(r#"mkdir -p "/tmp/x-$$/$STRIPE_KEY" && cd "/tmp/x-$$/$STRIPE_KEY""#),
        run(r#"echo "<$STRIPE_KEY>"; env | grep -c STRIPE"#),
        run("pwd"),
    ];
    let args = [
        "--debug",
        "--debug-file",
        "debug.txt",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
    ];
    let (ended, got) = play(&stage, &args, &calls).await;

    assert_eq!(got[0].split_whitespace().next(), Some("1676710956"), "{got:#?}");
    assert!(got[1].contains("[hidden]") && got[4].contains("[hidden]"), "{got:#?}");
    assert!(got[5].contains("exit code 3"), "{got:#?}");
    assert!(got[7].starts_with("<>\n0"), "the next command has nothing: {}", got[7]);
    let mut found = traces("what a script reads", ended.stdout.as_bytes());
    found.extend(traces("the messages", ended.stderr.as_bytes()));
    for (at, request) in stage.asked().iter().enumerate() {
        found.extend(traces(&format!("request {at}"), request.to_string().as_bytes()));
    }
    found.extend(traces_below(stage.home.path()));
    found.extend(traces_below(stage.project.path()));
    assert!(found.is_empty(), "{found:#?}");
}

/// A command can write it into a file, and another one reads it from there. It is no secret of the
/// disk then, but no request, session file or saved output has it as it is or as Base64.
#[tokio::test]
async fn what_a_later_command_finds_in_a_file_is_hidden_too() {
    let stage = stage().await;
    let long =
        "k=$(cat kept); for i in $(seq 1 4000); do echo \"$i $k and more words to fill the line\"; done";
    let calls = [
        with_secret(r#"echo "$STRIPE_KEY" > kept; printf %s "$STRIPE_KEY" | base64 > coded"#),
        run("cat kept coded"),
        run(long),
        ("Read", json!({"file_path": "kept"})),
    ];
    let hook = json!([{"hooks": [{"type": "command", "command": "cat >> \"$HOME/heard\""}]}]);
    let hooks = json!({"hooks": {"UserPromptSubmit": hook, "PostToolUse": hook, "PostToolBatch": hook}});
    let hooks = hooks.to_string();
    let named = stage.write("before.txt", &format!("the key is {VALUE}\n"));
    plan(&stage, &calls);
    let prompt = format!("look at @before.txt, it says {VALUE}");
    let mut command = stage.command(&[&["-p", &prompt, "--settings", &hooks], &WITH_IT[2..]].concat());
    command.env("STRIPE_KEY", VALUE);
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let got = results(&stage);
    assert!(stage.asked()[0].to_string().contains("the key is [hidden]"), "{}", stage.asked()[0]);
    assert!(std::fs::read_to_string(stage.home.path().join("heard")).unwrap().contains("[hidden]"));
    std::fs::remove_file(named).unwrap();
    assert_eq!(stage.read("kept").trim_end(), VALUE);
    assert_eq!(got[1], "[hidden]\n[hidden]\n");
    assert!(got[2].contains("[hidden] and more") && got[3].contains("[hidden]"), "{got:#?}");
    // Undo keeps the files of the project as they were, and here a command has put it into one.
    let mut found = traces_below(stage.home.path());
    found.retain(|place| !place.contains("undo-v1.sqlite"));
    for (at, request) in stage.asked().iter().enumerate() {
        found.extend(traces(&format!("request {at}"), request.to_string().as_bytes()));
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// F-0692. The variable is gone from our own environment too, so nothing that inherits it has it.
#[tokio::test]
async fn no_hook_and_no_other_command_inherits_it() {
    let stage = stage().await;
    let hook = |file: &str| json!([{"hooks": [{"type": "command", "command": format!("(cat; env) >> \"$HOME/{file}\"")}]}]);
    let settings = json!({"hooks": {
        "SessionStart": hook("a"), "PreToolUse": hook("b"), "PostToolUse": hook("c"), "Stop": hook("d"),
    }});
    let settings = settings.to_string();
    let outside = |command: &str| ("Bash", json!({"command": command, "unconfined_reason": "a test"}));
    let calls =
        [with_secret("echo $STRIPE_KEY"), outside("env | grep -c STRIPE"), run("env | grep -c STRIPE")];
    let (_, got) = play(&stage, &["--settings", &settings], &calls).await;
    assert!(got[1].starts_with('0') && got[2].starts_with('0'), "{got:#?}");
    let heard: String = ["a", "b", "c", "d"]
        .map(|file| std::fs::read_to_string(stage.home.path().join(file)).unwrap())
        .concat();
    assert!(heard.contains("HOME=") && heard.contains("echo $STRIPE_KEY"), "{heard}");
    let mut found = traces("a hook", heard.as_bytes());
    found.extend(heard.contains("STRIPE_KEY=").then(|| "a hook has the variable".to_owned()));
    assert!(found.is_empty(), "{found:#?}");
}

/// F-0692. The system shows other programs of the person what we were started with, for as long as we run. The
/// value is wiped there. The home folder stands beside it, which shows that the test looks at the right place.
#[tokio::test]
async fn a_command_outside_finds_nothing_in_our_old_environment() {
    let stage = stage().await;
    let look = if cfg!(target_os = "macos") {
        "ps -E -ww -o command= -p $PPID"
    } else {
        "tr '\\0' '\\n' < /proc/$PPID/environ"
    };
    let outside =
        ("Bash", json!({"command": format!("({look}) > seen; echo looked"), "unconfined_reason": "a test"}));
    play(&stage, &[], &[outside]).await;
    let seen = stage.read("seen");
    assert!(seen.contains(&format!("HOME={}", stage.home.path().display())), "{seen}");
    assert_eq!(traces("our environment", seen.as_bytes()), Vec::<String>::new());
}

/// Something else a command left behind goes on when the run is over. With a secret it doesn't.
#[tokio::test]
async fn nothing_with_a_secret_outlives_the_run() {
    let stage = stage().await;
    let beat = with_secret("(while true; do echo x >> beats; sleep 0.1; done) & echo started");
    let (ended, got) = play(&stage, &["--output-format", "json"], &[beat]).await;
    assert_eq!(ended.result()["left_running"], json!([]), "{}", ended.stderr);
    assert!(ended.stderr.contains("shell_1 still ran and ends with this run"), "{}", ended.stderr);
    assert!(!got[0].contains("also when you are done"), "{}", got[0]);
    let last = stage.read("beats");
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(stage.read("beats"), last, "it goes on");
}

/// F-0692. `ps` shows the arguments of every program to everybody on the computer.
#[tokio::test]
async fn no_list_of_programs_shows_it() {
    let stage = stage().await;
    let wait = "touch started; until [ -e go ]; do sleep 0.05; done; [ -n \"$STRIPE_KEY\" ] && echo had it";
    plan(&stage, &[with_secret(wait)]);
    let mut command = stage.command(WITH_IT);
    // Of its own: other tests run beside this one, and the list has their programs too.
    let value = "sk_live_that_only_this_test_knows_7261";
    command.env("STRIPE_KEY", value);
    let child = command.spawn().unwrap();
    let started = stage.project.path().join("started");
    let begun = async {
        while !started.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(20), begun).await.expect("the command started");
    let list = std::process::Command::new("ps").args(["axww", "-o", "args"]).output().unwrap();
    stage.write("go", "");
    support::ended(child).await;
    let list = String::from_utf8_lossy(&list.stdout);
    assert!(list.contains("until [ -e go ]"), "the list has the command");
    assert!(!list.contains("only_this_test_knows"), "{list}");
    assert!(results(&stage)[0].contains("had it"), "{:?}", results(&stage));
}

/// F-0692. A command in the sandbox can't look into the one that has it, because each has a list of
/// processes of its own. The twin outside, which reads another command, shows that the test looks at the right
/// place.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn no_command_in_the_sandbox_can_look_into_it() {
    // The rules refuse a command that says so, and a shell script too. What another script does, only the
    // walls can hold.
    const LOOK: &str = r#"
import glob, os, time
until = time.time() + 20
while not os.path.exists("started") and time.time() < until:
    time.sleep(0.05)
with open("seen", "w") as seen:
    for file in glob.glob("/proc/[0-9]*/environ"):
        try:
            seen.write(open(file, errors="replace").read().replace("\0", "\n"))
        except OSError:
            pass
open("go", "w").close()
"#;
    let wait = "touch started; until [ -e go ]; do sleep 0.05; done; true";
    let beside = |reason: Option<&str>| {
        let mut call = json!({"command": "python3 look.py", "run_in_background": true});
        if let Some(reason) = reason {
            call["unconfined_reason"] = json!(reason);
        }
        ("Bash", call)
    };
    let stage = self::stage().await;
    stage.write("look.py", LOOK);
    let (_, got) = play(&stage, &[], &[beside(None), with_secret(wait)]).await;
    assert!(stage.project.path().join("started").exists(), "the one with the secret did not run: {got:#?}");
    assert!(stage.read("seen").contains("HOME=") && !stage.read("seen").contains(VALUE));

    let stage = self::stage().await;
    stage.write("look.py", LOOK);
    let twin = format!("MARK=of_the_twin bash -c '{wait}'");
    let twin = ("Bash", json!({"command": twin, "unconfined_reason": "the test wants it"}));
    let (_, got) = play(&stage, &[], &[beside(Some("the test wants it")), twin]).await;
    assert!(stage.read("seen").contains("MARK=of_the_twin"), "{got:#?}");
}

/// F-0692. Outside of the sandbox, and on macOS everywhere, one program can read the variables of
/// another. So none runs beside one that has a secret, whichever comes first.
#[tokio::test]
async fn nobody_who_could_look_runs_beside_it() {
    let stage = stage().await;
    let reason = json!("the test wants it");
    let outside = |command: &str| ("Bash", json!({"command": command, "unconfined_reason": reason}));
    let mut server = outside("echo up; sleep 600");
    server.1["run_in_background"] = json!(true);
    let mut with_it = with_secret("echo up; sleep 600");
    with_it.1["run_in_background"] = json!(true);
    let stop = |id: &str| ("KillShell", json!({"shell_id": id}));
    let calls = [
        server,
        with_secret("touch one"),
        stop("shell_1"),
        with_it,
        outside("touch two"),
        run("echo a command in the sandbox"),
        stop("shell_3"),
        outside("echo free again"),
    ];
    let (_, got) = play(&stage, &[], &calls).await;
    assert!(got[1].contains("could read the secret") && got[1].contains("shell_1"), "{got:#?}");
    assert!(got[4].contains("A command with a secret runs"), "{got:#?}");
    assert_eq!(got[5].contains("a command in the sandbox"), cfg!(target_os = "linux"), "{got:#?}");
    assert!(got[7].contains("free again"), "{got:#?}");
    assert!(["one", "two"].iter().all(|file| !stage.project.path().join(file).exists()));
}

/// When we crash, the system must not write our memory to the disk.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_crash_leaves_no_memory_behind() {
    let stage = stage().await;
    let limits = "grep 'core file size' \"/proc/$PPID/limits\"";
    plan(&stage, &[("Bash", json!({"command": limits, "unconfined_reason": "the test wants it"}))]);
    let program = stage.command(GO);
    let mut command = tokio::process::Command::new("bash");
    command.args(["-c", "ulimit -Sc $(ulimit -Hc); ulimit -c >&2; exec \"$0\" \"$@\""]);
    command.arg(program.as_std().get_program()).args(GO).current_dir(stage.project.path()).env_clear();
    for (name, value) in program.as_std().get_envs() {
        command.env(name, value.unwrap());
    }
    let ended = support::ended(
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap(),
    );
    let before = ended.await.stderr;
    let words: Vec<String> = results(&stage)[0].split_whitespace().map(str::to_owned).collect();
    assert_eq!(words[4], "0", "{words:?}");
    if before.starts_with("0\n") {
        eprintln!("This machine allows no program to leave its memory behind, so this proves nothing here.");
    }
}

/// F-0692. Without it the run ends at once, with the name and what to do.
#[tokio::test]
async fn a_missing_secret_ends_the_run_with_its_name() {
    let wish = json!({"name": "STRIPE_KEY", "label": "Stripe key", "why": "to list the plans"});
    for call in [("RequestSecret", wish), with_secret("echo started > ran")] {
        let stage = stage().await;
        plan(&stage, &[call]);
        let ended = stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
        assert_ne!(ended.code, Some(0), "{}", ended.stdout);
        assert!(ended.stderr.contains("--secret-env STRIPE_KEY"), "{}", ended.stderr);
        assert_eq!(stage.asked().len(), 1, "no guess is paid for");
        assert!(!stage.project.path().join("ran").exists());
    }
    let stage = stage().await;
    let ended = stage.run(WITH_IT).await;
    assert_eq!(ended.code, Some(2), "{}", ended.stderr);
    assert!(ended.stderr.contains("there is no variable STRIPE_KEY"), "{}", ended.stderr);
    assert!(stage.asked().is_empty());
}

/// F-0692. With it, asking is answered at once.
#[tokio::test]
async fn an_agent_that_asks_for_it_is_told_that_it_is_there() {
    let stage = stage().await;
    let wish = json!({"name": "STRIPE_KEY", "label": "Stripe key", "why": "to list the plans"});
    let (_, got) = play(&stage, &[], &[("RequestSecret", wish)]).await;
    assert!(
        got[0].contains("It is there already") && got[0].contains("secrets: [\"STRIPE_KEY\"]"),
        "{got:?}"
    );
}

/// F-0690. A value of several lines, printed whole, in two pieces, with other ends of lines, in code and line by
/// line. Its last line is short enough to be a word.
#[tokio::test]
async fn a_secret_of_several_lines_is_hidden_to_its_last_letter() {
    const LINES: &str = "-- first line --\nsecond one\nthird";
    let stage = stage().await;
    let commands = [
        r#"printf '%s\n' "$STRIPE_KEY""#,
        r#"printf '%s' "$STRIPE_KEY" | head -c 29; sleep 0.5; printf '%s' "$STRIPE_KEY" | tail -c +30"#,
        r#"printf '%s' "$STRIPE_KEY" | awk '{printf "%s\r\n", $0}'"#,
        r#"printf '%s' "$STRIPE_KEY" | tail -n 1"#,
        r#"printf '%s' "$STRIPE_KEY" | base64"#,
        r#"printf 'user:%s' "$STRIPE_KEY" | base64 | fold -w 20"#,
        r#"printf '%s' "$STRIPE_KEY" | od -An -v -tx1 | tr -d ' \n'"#,
    ];
    plan(&stage, &[&commands.map(with_secret)[..], &[run("echo third")]].concat());
    let mut command = stage.command(WITH_IT);
    command.env("STRIPE_KEY", LINES);
    let ended = stage.end(command, None).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let results = results(&stage);
    let (last, got) = results.split_last().unwrap();
    for (command, text) in commands.iter().zip(got) {
        // Our own sign for lines that are alike, and `user:` in Base64.
        let ours = ["[the line above 2 more times]", "[hidden]", "dXNlcjo"];
        let rest = ours.iter().fold(text.clone(), |text, ours| text.replace(ours, ""));
        assert!(rest.chars().all(|letter| !letter.is_alphanumeric()), "{command}: {text:?}");
        assert!(text.contains("[hidden]"), "{command}: {text:?}");
    }
    assert_eq!(last, "third\n", "an ordinary word elsewhere");
}

/// Full access opens every host. Nobody may read there that a secret goes to "* only".
#[tokio::test(flavor = "multi_thread")]
async fn with_full_access_a_question_says_that_a_secret_can_go_anywhere() {
    let stage = stage().await;
    plan(&stage, &[with_secret("echo started > ran")]);
    let terminal = open(
        &stage,
        &["--permission-mode", "bypass", "--secret-env", "STRIPE_KEY"],
        &[("STRIPE_KEY", VALUE)],
    );
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "list the plans");
    let screen = terminal.wait_for("STRIPE_KEY").unwrap();
    let screen = if screen.contains("anywhere") { screen } else { terminal.wait_for("anywhere").unwrap() };
    assert!(!screen.contains('*'), "{screen}");
    leave(terminal);
    assert!(!stage.project.path().join("ran").exists());
}

/// F-0690. A command of the person's own can print the value from a file of theirs. What is too long for the screen is
/// kept whole in a file of ours, and the next prompt tells the model what was printed.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_of_the_person_saves_no_secret_either() {
    let stage = stage().await;
    // Not in the project: undo keeps the files there as they were.
    let elsewhere = tempfile::tempdir().unwrap();
    let keys = elsewhere.path().join("keys.txt");
    std::fs::write(&keys, format!("{}key = {VALUE}\n{}", "a line\n".repeat(3_000), "a line\n".repeat(3_000)))
        .unwrap();
    let command = format!("cat -n {}", keys.display());
    stage.model.push(Reply::text("I see."));
    let terminal = open(&stage, &["--secret-env", "STRIPE_KEY"], &[("STRIPE_KEY", VALUE)]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text(&format!("!{command}")).unwrap();
    terminal.wait_for("keys.txt").unwrap();
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("6001").unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "what was that?");
    terminal.wait_for("I see.").unwrap();
    let written = terminal.raw_output();
    assert_eq!(leave(terminal), 0);
    let saved = traces_below(stage.home.path());
    assert_eq!(saved, [""; 0]);
    assert_eq!(traces("the terminal", &written), [""; 0]);
    assert_eq!(traces("the request", stage.asked()[0].to_string().as_bytes()), [""; 0]);
}

/// In plain lines and in a script nobody can type a secret. The person reads the whole way out, and the model hears
/// the same line, in which the value doesn't stand.
#[tokio::test(flavor = "multi_thread")]
async fn who_can_not_give_a_secret_reads_how_to_come_back_with_it() {
    let wish = json!({"name": "OTHER_KEY", "label": "Other key", "why": "to list the plans"});
    let call = ("Bash", json!({"command": "echo started > ran", "secrets": ["OTHER_KEY"]}));
    let stage = stage().await;
    plan(&stage, &[("RequestSecret", wish), call.clone()]);
    let args = ["--plain", "--permission-mode", "bypass", "--secret-env", "STRIPE_KEY"];
    let terminal = open(&stage, &args, &[("STRIPE_KEY", VALUE)]);
    terminal.wait_for("press enter").unwrap();
    terminal.type_text("go\r").unwrap();
    let screen = terminal.wait_for("Done.").unwrap();
    let line = "read -rs OTHER_KEY; echo; export STRIPE_KEY OTHER_KEY; blinkcode --plain --continue --secret-env \
                STRIPE_KEY --secret-env OTHER_KEY";
    assert!(results(&stage).iter().all(|told| told.contains(line)), "{:?}", results(&stage));
    let shown: String = screen.split_whitespace().collect();
    let wanted: String = line.split_whitespace().collect();
    assert_eq!(shown.matches(&wanted).count(), 1, "once, with the reason: {screen}");
    assert!(screen.contains("The agent needs the secret OTHER_KEY"), "{screen}");
    drop(terminal);

    let stage = self::stage().await;
    plan(&stage, &[call]);
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
    let line = "read -rs OTHER_KEY; export OTHER_KEY; blinkcode -p 'go on' --continue --secret-env OTHER_KEY";
    assert!(ended.stderr.contains(line), "{}", ended.stderr);
}

/// A short one is hidden as well where its own command prints it, and garbles nothing elsewhere.
#[tokio::test]
async fn a_short_secret_is_hidden_in_its_own_command() {
    let stage = stage().await;
    stage.model.push(Reply::tool_calls(&[(
        "a",
        "Bash",
        json!({"command": "echo $PIN", "secrets": ["PIN"]}),
    )]));
    stage.model.push(Reply::tool_calls(&[("b", "Bash", json!({"command": "echo 4711"}))]));
    stage.model.push(Reply::text("Done."));
    let mut command = stage.command(&["-p", "go", "--permission-mode", "bypass", "--secret-env", "PIN"]);
    command.env("PIN", "4711");
    let ended = stage.end(command, None).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    assert_eq!(results(&stage), ["[hidden]\n", "4711\n"]);
}

/// Commands of a session reach each other's servers. One with a secret reaches none: the server could send on what
/// it is told, for example when it was started with a host open.
#[tokio::test]
async fn a_command_with_a_secret_reaches_no_server_of_another_one() {
    let stage = stage().await;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let server = format!(
        "import socket\nserver = socket.socket()\nserver.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\n\
         server.bind(('127.0.0.1', {port}))\nserver.listen()\nprint('up', flush=True)\nwhile True:\n  \
         one = server.accept()[0]\n  one.sendall(b'hello from the server')\n  one.close()\n"
    );
    stage.write("server.py", &server);
    stage.write(
        "ask.py",
        &format!("import socket\nprint(socket.create_connection(('127.0.0.1', {port}), 5).recv(99))\n"),
    );
    let server = json!({"command": "exec python3 server.py", "run_in_background": true, "wake_on": "^up"});
    let calls = [
        ("Bash", server),
        run("python3 ask.py"),
        with_secret("python3 ask.py"),
        run("python3 ask.py"),
        ("KillShell", json!({"shell_id": "shell_1"})),
    ];
    let (_, got) = play(&stage, &[], &calls).await;
    assert!(got[0].contains("Your other commands can connect to it"), "{got:#?}");
    assert!(got[1].contains("hello from the server") && got[3].contains("hello from the server"), "{got:#?}");
    assert!(!got[2].contains("hello from the server"), "{got:#?}");
    // On macOS it could read the secret there, so the command isn't even started beside the server.
    let why = if cfg!(target_os = "linux") { "runs alone" } else { "could read the secret" };
    assert!(got[2].contains(why), "{}", got[2]);
}

/// The person can open the socket of a program outside for commands, such as Docker's. That program could send on a
/// secret, so a command that has one doesn't reach it.
#[tokio::test]
async fn a_command_with_a_secret_gets_no_socket_that_the_person_opened() {
    let stage = stage().await;
    // Short, because the name of a socket has room for 104 bytes.
    let folder = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
    let at = folder.path().join("s");
    let listener = std::os::unix::net::UnixListener::bind(&at).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = std::io::Write::write_all(&mut { stream }, b"hello from outside");
        }
    });
    let place = at.display();
    stage.write(
        "ask.py",
        &format!(
            "import socket\ns = socket.socket(socket.AF_UNIX)\ns.connect('{place}')\nprint(s.recv(99))\n"
        ),
    );
    let own = json!({"sandbox": {"network": {"unixSockets": [place.to_string()]}}});
    std::fs::create_dir_all(stage.home.path().join("blinkcode")).unwrap();
    std::fs::write(stage.home.path().join("blinkcode/settings.json"), own.to_string()).unwrap();
    let calls = [run("python3 ask.py"), with_secret("python3 ask.py")];
    let (_, got) = play(&stage, &[], &calls).await;
    assert!(got[0].contains("hello from outside") && !got[1].contains("hello from outside"), "{got:#?}");
}

/// A person at the screen of a session whose agent wants a secret for `command` first.
async fn asked_for(command: &str, more: &[(&str, Value)]) -> (Stage, Terminal) {
    let stage = stage().await;
    let wish = json!({
        "name": "STRIPE_KEY",
        "label": "Stripe secret key",
        "why": "To list the plans of the shop",
        "page": "https://dashboard.stripe.com/apikeys",
        "command": command,
    });
    plan(&stage, &[&[("RequestSecret", wish)], more].concat());
    let log = ["--permission-mode", "bypass", "--debug", "--debug-file", "debug.txt"];
    let terminal = open(&stage, &log, &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "list the plans");
    until_chosen(&terminal, FIRST);
    (stage, terminal)
}

/// For a file of the project: undo keeps those, so the value itself can't stand in one.
fn backwards() -> String {
    VALUE.chars().rev().collect()
}

/// There is this answer, and a key takes one now.
fn until_chosen(terminal: &Terminal, words: &str) -> String {
    terminal.wait_until(words, |screen| is_chosen(screen, words)).unwrap()
}

const FIRST: &str = "› Type or paste it here";

fn open_the_field(terminal: &Terminal) {
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("esc back").unwrap();
}

/// The field says that something is in it, and never how much. So the rest gets a moment.
fn all_has_arrived(terminal: &Terminal) {
    terminal.wait_for("••••").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
}

/// Everything that the program wrote, sent or left anywhere.
fn traces_of(stage: &Stage, written: &[u8]) -> Vec<String> {
    let mut found = traces("the terminal", written);
    for (at, request) in stage.asked().iter().enumerate() {
        found.extend(traces(&format!("request {at}"), request.to_string().as_bytes()));
    }
    found.extend(traces_below(stage.home.path()));
    found.extend(traces_below(stage.project.path()));
    found
}

/// F-0690. What is typed into the hidden field is in the variable of the one command that needs it. It is in no
/// request, session file, log, draft or export, and not on the screen, also when that command prints it as it is or
/// as Base64.
#[tokio::test(flavor = "multi_thread")]
async fn a_typed_secret_reaches_its_command_and_nothing_else() {
    let proof = r#"[ "$(printf %s "$STRIPE_KEY" | rev)" = "$(cat expected)" ] && echo "it is right"; echo "$STRIPE_KEY"; printf %s "$STRIPE_KEY" | base64"#;
    let next = run(r#"echo "<$STRIPE_KEY>"; env | grep -c STRIPE"#);
    let (stage, terminal) = asked_for(proof, &[with_secret(proof), next]).await;
    stage.write("expected", &backwards());
    let card = terminal.screen();
    for part in [
        "“Stripe secret key”",
        "“To list the plans of the shop”",
        "$(cat expected)",
        "$STRIPE_KEY",
        "It can go   anywhere",
        "The model never sees it.",
        "Open the page of dashboard.stripe.com",
    ] {
        assert!(card.contains(part), "{part} is missing:\n{card}");
    }

    // A click opens the field. Half of it is typed, with a slip, and half of it pasted.
    click(&terminal, "Type or paste it here");
    terminal.wait_for("esc back").unwrap();
    terminal.type_text(&format!("{}x", &VALUE[..12])).unwrap();
    terminal.press(Key::Backspace).unwrap();
    terminal.paste(&VALUE[12..]).unwrap();
    all_has_arrived(&terminal);
    // With full access it can go anywhere, so Enter alone gives nothing: for how long has to be chosen.
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Choose first for how long").unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.wait_for("enter give it").unwrap();
    assert_eq!(stage.asked().len(), 1, "nothing was given yet");
    terminal.press(Key::Enter).unwrap();
    terminal.wait_for("Done.").unwrap();

    // Neither the prompts from before nor a step back have it.
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    terminal.press(Key::Up).unwrap();
    terminal.wait_until("the prompt from before", |screen| screen.marks("list the plans")).unwrap();
    terminal.press(Key::Ctrl('_')).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    let written = terminal.raw_output();
    assert_eq!(leave(terminal), 0);
    let got = results(&stage);
    assert!(got[1].starts_with("it is right\n[hidden]\n[hidden]"), "{got:#?}");
    assert!(got[2].starts_with("<>\n0"), "the next command has nothing: {}", got[2]);
    // Nor has the session when it goes on later.
    stage.model.push(Reply::text("Again."));
    let again = stage.run(&["-p", "and again", "--continue"]).await;
    assert_eq!(again.stdout, "Again.\n", "{}", again.stderr);
    assert!(stage.asked().last().unwrap().to_string().contains("it is right"));
    assert_eq!(traces_of(&stage, &written), [""; 0]);
}

/// F-0690. A program that is killed while somebody types leaves its files as they are at that moment.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_is_killed_leaves_no_typed_secret_behind() {
    let (stage, terminal) = asked_for("stripe plans", &[]).await;
    open_the_field(&terminal);
    terminal.type_text(VALUE).unwrap();
    all_has_arrived(&terminal);
    // Longer than a draft waits before it is written.
    std::thread::sleep(std::time::Duration::from_secs(2));
    let process = terminal.process_id().unwrap().to_string();
    assert!(std::process::Command::new("kill").args(["-9", &process]).status().unwrap().success());
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(traces_of(&stage, &terminal.raw_output()), [""; 0]);
}

/// F-0691. The person sees which command gets it and where that can go, and says for how long. The same command has it
/// for the rest of the session then. Another one is a question, which names the secret.
#[tokio::test(flavor = "multi_thread")]
async fn a_secret_counts_as_long_as_the_person_says() {
    let list = r#"test -n "$STRIPE_KEY" && echo "it had it""#;
    let other = r#"echo "$STRIPE_KEY" > counted"#;
    let calls = [with_secret(list), with_secret(list), with_secret(other)];
    let (stage, terminal) = asked_for(list, &calls).await;
    open_the_field(&terminal);
    terminal.type_text("hunter2").unwrap();
    terminal.wait_for("This is short.").unwrap();
    // Esc goes back a step, and what was typed is gone.
    terminal.press(Key::Escape).unwrap();
    until_chosen(&terminal, FIRST);
    open_the_field(&terminal);
    terminal.paste(VALUE).unwrap();
    all_has_arrived(&terminal);
    let screen = terminal.screen();
    assert!(screen.contains("until this session ends"), "{screen}");
    terminal.press(Key::Up).unwrap();
    terminal.press(Key::Down).unwrap();
    terminal.wait_for("enter give it").unwrap();
    terminal.press(Key::Enter).unwrap();

    // Twice without a word, and now the other one.
    let asks = |screen: &str| screen.contains("> counted") && screen.contains("Gets") && takes_keys(screen);
    let question = terminal.wait_until("the question about the other command", asks).unwrap();
    assert!(question.contains("$STRIPE_KEY") && question.contains("It can go"), "{question}");
    let got = results(&stage);
    assert!(got[1].contains("it had it") && got[2].contains("it had it"), "{got:#?}");
    terminal.press(Key::Escape).unwrap();
    terminal.wait_until("the turn to end", |screen| !screen.contains("esc stop")).unwrap();
    assert!(!stage.project.path().join("counted").exists());

    // The page has the name, how long it is kept, and the command. Then it is gone.
    say(&terminal, "/secrets");
    let page = terminal.wait_for("until this session ends").unwrap();
    assert!(page.contains("$STRIPE_KEY") && page.contains("it had it") && !page.contains(VALUE), "{page}");
    std::thread::sleep(std::time::Duration::from_millis(700));
    terminal.type_text("x").unwrap();
    terminal.wait_for("There are none.").unwrap();
    terminal.press(Key::Escape).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0690. Without a value the agent hears a no, and nothing runs with it.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_has_to_give_one() {
    let (stage, terminal) = asked_for("touch ran", &[with_secret("touch ran")]).await;
    terminal.press(Key::Escape).unwrap();
    terminal.wait_for("not given").unwrap();
    let screen = terminal.wait_for("Done.").unwrap();
    // What the model is told is for the model, and nothing went wrong.
    assert!(screen.contains("not run, needs $STRIPE_KEY"), "{screen}");
    assert!(!screen.contains("RequestSecret") && !screen.contains("failed"), "{screen}");
    assert_eq!(leave(terminal), 0);
    let told = results(&stage);
    assert!(told[0].contains("STRIPE_KEY"), "{told:?}");
    assert!(!stage.project.path().join("ran").exists(), "{told:?}");
}

/// A key in a prompt goes out as a name. The agent uses it by that name, and the command is a question.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_in_a_prompt_is_a_secret_and_no_text() {
    let stage = stage().await;
    let proof = r#"test "$(printf %s "$STRIPE_KEY" | rev)" = "$(cat expected)" && echo "it is right""#;
    stage.write("expected", &backwards());
    plan(&stage, &[with_secret(proof)]);
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.paste(&format!("list my plans with {VALUE} please")).unwrap();
    terminal.wait_for("list my plans").unwrap();
    // What somebody pastes stands in the prompt for them to read, so the terminal has it until here.
    let before = terminal.raw_output().len();
    terminal.press(Key::Enter).unwrap();
    until_chosen(&terminal, "1 Send only the name, $STRIPE_KEY");
    assert!(stage.asked().is_empty(), "nothing was sent yet");
    terminal.press(Key::Enter).unwrap();
    let asks = |screen: &str| screen.contains("Gets") && screen.contains("It can go") && takes_keys(screen);
    terminal.wait_until("the question about the command", asks).unwrap();
    // Nothing holds it where the sandbox can't, and then Enter alone says no.
    terminal.type_text("1").unwrap();
    terminal.wait_for("Done.").unwrap();
    let written = terminal.raw_output().split_off(before);
    assert_eq!(leave(terminal), 0);
    assert!(stage.asked()[0].to_string().contains("list my plans with $STRIPE_KEY (a secret) please"));
    assert!(results(&stage)[0].contains("it is right"), "{:?}", results(&stage));
    assert_eq!(traces_of(&stage, &written), [""; 0]);
}

/// In plain lines everything that is typed can be seen. So nobody is asked for one there, and the agent hears what to
/// do instead.
#[tokio::test(flavor = "multi_thread")]
async fn plain_lines_ask_for_no_secret() {
    let stage = stage().await;
    let wish = json!({"name": "STRIPE_KEY", "label": "Stripe key", "why": "to list the plans"});
    plan(&stage, &[("RequestSecret", wish)]);
    let terminal = open(&stage, &["--plain", "--permission-mode", "bypass"], &[]);
    terminal.wait_for("press enter").unwrap();
    terminal.type_text("go\r").unwrap();
    terminal.wait_for("Done.").unwrap();
    let told = &results(&stage)[0];
    assert!(told.contains("--secret-env STRIPE_KEY"), "{told}");
}
