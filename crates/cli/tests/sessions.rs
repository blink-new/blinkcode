//! Saved sessions through the real program: going on, finding, naming, copying, exporting, and
//! what other windows see.

#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{fs, path::PathBuf, process::Stdio, time::Duration};

use blinkcode_testkit::{
    Key, Reply,
    look::{Marks as _, has_begun, is_chosen, is_idle, is_over},
};
use serde_json::{Value, json};
use support::{person::*, *};
use tokio::io::AsyncWriteExt;

/// One run that is saved, and its id.
async fn say_once(stage: &Stage, prompt: &str, answer: &str, more: &[&str]) -> String {
    stage.model.push(Reply::text(answer));
    let ended = stage.run(&[&["-p", prompt, "--output-format", "json"], more].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    ended.result()["session_id"].as_str().unwrap().to_owned()
}

async fn list(stage: &Stage, more: &[&str]) -> Vec<Value> {
    let ended = stage.run(&[&["sessions", "list", "--json"], more].concat()).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    serde_json::from_str::<Value>(&ended.stdout).unwrap()["sessions"].as_array().unwrap().clone()
}

fn titles(sessions: &[Value]) -> Vec<&str> {
    sessions.iter().map(|one| one["title"].as_str().unwrap()).collect()
}

/// Everything a request says, as one text.
fn all_of(request: &Value) -> String {
    request["messages"].as_array().unwrap().iter().map(text_of).collect::<Vec<_>>().join("\n")
}

/// F-0494: by its id, the start of its id, its name and its file, also from another folder. A name
/// that two have lists both.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_opened_by_whatever_names_it() {
    let stage = Stage::new([]).await;
    let id = say_once(&stage, "look at the refunds", "Seen.", &["--name", "refund bug"]).await;
    say_once(&stage, "something else", "Other.", &["--name", "twice"]).await;
    say_once(&stage, "once more", "Other.", &["--name", "twice"]).await;
    let file = file_of(&stage, &id);
    let elsewhere = tempfile::tempdir().unwrap();
    for (name, folder) in [
        (id.as_str(), elsewhere.path()),
        (&id[..12], stage.project.path()),
        ("refund bug", stage.project.path()),
        ("refund bug", elsewhere.path()),
        (file.to_str().unwrap(), elsewhere.path()),
    ] {
        stage.model.push(Reply::text("Going on."));
        let mut program = stage.command(&["-p", "go on", "--resume", name]);
        program.current_dir(folder);
        let ended = stage.end(program, None).await;
        assert_eq!(ended.code, Some(0), "--resume {name}: {}", ended.stderr);
        let asked = stage.asked().pop().unwrap();
        assert!(all_of(&asked).contains("look at the refunds"), "--resume {name}: {asked}");
    }
    let unclear = stage.run(&["-p", "go on", "--resume", "twice"]).await;
    assert_eq!(unclear.code, Some(2), "{}", unclear.stderr);
    assert_eq!(unclear.stderr.matches("  twice  ").count(), 2, "{}", unclear.stderr);
    let nothing = stage.run(&["-p", "go on", "--resume", "no such thing"]).await;
    assert_eq!(nothing.code, Some(2));
}

/// F-0493, F-0502: the last one of this folder goes on, and a copy leaves it byte for byte.
#[tokio::test(flavor = "multi_thread")]
async fn the_last_session_goes_on_and_a_copy_leaves_it_alone() {
    let stage = Stage::new([]).await;
    say_once(&stage, "the first one", "One.", &[]).await;
    let second = say_once(&stage, "the second one", "Two.", &[]).await;
    say_once(&stage, "go on", "Three.", &["--continue"]).await;
    let said = all_of(stage.asked().last().unwrap());
    assert!(said.contains("the second one") && !said.contains("the first one"), "{said}");

    let before = fs::read(file_of(&stage, &second)).unwrap();
    let copy = say_once(&stage, "another way", "Four.", &["--resume", &second, "--fork-session"]).await;
    assert_ne!(copy, second);
    assert!(all_of(stage.asked().last().unwrap()).contains("the second one"));
    assert_eq!(fs::read(file_of(&stage, &second)).unwrap(), before);
}

/// F-0076, F-0504: listed, exported, brought in on another machine with the same messages, archived,
/// deleted and brought back, all from the shell.
#[tokio::test(flavor = "multi_thread")]
async fn sessions_are_managed_from_the_shell() {
    let stage = Stage::new([]).await;
    let id = say_once(&stage, "count the refunds", "There are seven.", &[]).await;
    say_once(&stage, "paint it blue", "Painted.", &[]).await;
    assert_eq!(titles(&list(&stage, &[]).await), ["paint it blue", "count the refunds"]);
    assert_eq!(titles(&list(&stage, &["seven"]).await), ["count the refunds"]);
    assert_eq!(stage.run(&["sessions", "rename", &id, "refunds"]).await.code, Some(0));

    let file = stage.project.path().join("out.json");
    let export = ["sessions", "export", "refunds", "--output", file.to_str().unwrap()];
    assert_eq!(stage.run(&export).await.code, Some(0));
    let again = stage.run(&export).await;
    assert_eq!(again.code, Some(1), "never over a file");
    let other = Stage::new([]).await;
    let brought = other.run(&["sessions", "import", file.to_str().unwrap()]).await;
    assert_eq!(brought.code, Some(0), "{}", brought.stderr);
    say_once(&other, "and now?", "Eight.", &["--resume", brought.stdout.trim()]).await;
    let said = all_of(other.asked().last().unwrap());
    assert!(said.contains("count the refunds") && said.contains("There are seven."), "{said}");
    assert_eq!(titles(&list(&other, &[]).await), ["refunds"]);

    assert_eq!(stage.run(&["sessions", "archive", "refunds"]).await.code, Some(0));
    assert_eq!(titles(&list(&stage, &[]).await), ["paint it blue"]);
    assert_eq!(titles(&list(&stage, &["--archived"]).await), ["refunds"]);
    assert_eq!(stage.run(&["sessions", "unarchive", &id]).await.code, Some(0));

    let unasked = stage.run(&["sessions", "delete", &id]).await;
    assert_eq!(unasked.code, Some(2), "nobody was there to ask");
    assert_eq!(stage.run(&["sessions", "delete", &id, "--yes"]).await.code, Some(0));
    assert_eq!(titles(&list(&stage, &[]).await), ["paint it blue"]);
    assert_eq!(stage.run(&["-p", "x", "--resume", &id]).await.code, Some(2));
    assert_eq!(stage.run(&["sessions", "undelete", &id]).await.code, Some(0));
    assert_eq!(list(&stage, &[]).await.len(), 2);
    assert_eq!(stage.run(&["sessions", "delete", &id, "--yes", "--now"]).await.code, Some(0));
    let left =
        fs::read_dir(file_of(&stage, list(&stage, &[]).await[0]["id"].as_str().unwrap()).parent().unwrap());
    assert!(!left.unwrap().flatten().any(|entry| entry.file_name().to_string_lossy().contains(&id)));
}

/// F-0506, F-0507: Markdown has every prompt and answer. Without contents, no word is left, and no
/// key that was typed.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_is_saved_for_people_or_without_its_contents() {
    let stage = Stage::new([]).await;
    let id = say_once(&stage, "my key is hunter2-hunter2", "I keep no keys.", &[]).await;
    say_once(&stage, "good, thanks", "You're welcome.", &["--resume", &id]).await;
    let text = stage.run(&["sessions", "export", &id]).await.stdout;
    for said in ["my key is hunter2-hunter2", "I keep no keys.", "good, thanks", "You're welcome."] {
        assert!(text.contains(said), "{said:?} is not in\n{text}");
    }
    let shape = stage.run(&["sessions", "export", &id, "--without-contents"]).await.stdout;
    let shape = serde_json::from_str::<Value>(&shape).unwrap().to_string();
    assert!(!shape.contains("hunter2") && !shape.contains("keys") && !shape.contains("welcome"), "{shape}");
}

/// F-0501, F-0502, F-0503, F-0506: a name, a copy, a file and a new start, from inside a session.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_named_copied_saved_and_left_from_inside() {
    let stage = Stage::new([Reply::text("Seven."), Reply::text("Eight."), Reply::text("Nine.")]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "count them");
    terminal.wait_until("the turn to end", |screen| is_over(screen, "Seven.")).unwrap();
    say(&terminal, "/rename the count");
    terminal.wait_for("It is called “the count” now").unwrap();
    // The start says which session it is, also in a copy.
    let is_called = |screen: &str, name: &str| {
        row_of_the_folder(screen).is_some_and(|row| row.ends_with(&format!("   {name}")))
    };
    terminal.wait_until("its name", |screen| is_called(screen, "the count")).unwrap();
    say(&terminal, "/export");
    terminal.wait_for("the-count.md").unwrap();
    let text = stage.read("the-count.md");
    assert!(text.contains("count them") && text.contains("Seven."), "{text}");

    let original = agents(&stage).await[0]["id"].clone();
    say(&terminal, "/fork");
    // What is typed in the moment between them is lost on Windows.
    wait_for_agent(&stage, "is the copy", |one| one["id"] != original).await;
    terminal
        .wait_until("the copy", |screen| {
            screen.contains("count them")
                && screen.contains("Seven.")
                && is_called(screen, "the count (fork)")
        })
        .unwrap();
    say(&terminal, "count again");
    terminal.wait_until("the turn to end", |screen| is_over(screen, "Eight.")).unwrap();
    assert!(all_of(&stage.asked()[1]).contains("count them"), "the copy has the history");

    say(&terminal, "/clear");
    terminal.wait_until("a new start", |screen| !screen.contains("Eight.") && is_idle(screen)).unwrap();
    say(&terminal, "something new");
    terminal.wait_until("the turn to end", |screen| is_over(screen, "Nine.")).unwrap();
    assert!(!all_of(&stage.asked()[2]).contains("count"), "{}", stage.asked()[2]);

    // Back to the first one by its name. A name nobody has takes nobody away from here.
    say(&terminal, "/resume nobody has this");
    terminal.wait_for("No session is called “nobody has this”").unwrap();
    say(&terminal, "/resume the count");
    terminal
        .wait_until("the first one", |screen| screen.contains("Seven.") && !screen.contains("Nine."))
        .unwrap();
    assert_eq!(leave(terminal), 0);
    assert_eq!(list(&stage, &[]).await.len(), 3);
}

/// Words are looked for only where the other choices lead, and a list that ends early says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_list_shows_what_was_asked_for_and_says_when_there_is_more() {
    let stage = Stage::new([]).await;
    for name in ["live", "archived", "deleted", "other"] {
        say_once(&stage, &format!("walnut {name}"), "Seen.", &["--name", name]).await;
    }
    assert_eq!(stage.run(&["sessions", "archive", "archived"]).await.code, Some(0));
    assert_eq!(stage.run(&["sessions", "delete", "deleted", "--yes"]).await.code, Some(0));
    for (more, want) in [
        (&["walnut"][..], &["other", "live"][..]),
        (&["walnut", "--archived"], &["archived"]),
        (&["walnut", "--deleted"], &["deleted"]),
        (&["walnut", "live", "--deleted"], &[]),
        (&["--deleted"], &["deleted"]),
    ] {
        assert_eq!(titles(&list(&stage, more).await), want, "{more:?}");
    }

    for (more, says) in
        [(&["walnut"][..], true), (&["live"], false), (&["walnut", "--archived"], false), (&[], false)]
    {
        let args = [&["sessions", "list"], more].concat();
        let ended = stage.run(&args).await;
        let words = "1 archived session fits too. --archived shows it.";
        assert_eq!(ended.stderr.contains(words), says, "{args:?}: {}", ended.stderr);
        let as_json = stage.run(&[&args[..], &["--json"]].concat()).await;
        assert!(!as_json.stderr.contains("archived") && !as_json.stdout.contains("fits too"), "{args:?}");
    }

    for what in [&["sessions", "list"][..], &["sessions", "list", "walnut"], &["agents", "--all"]] {
        for (limit, is_cut) in [("1", true), ("2", false)] {
            let args = [what, &["--limit", limit]].concat();
            let ended = stage.run(&args).await;
            assert_eq!(ended.stderr.contains("There are more"), is_cut, "{args:?}: {}", ended.stderr);
            let as_json = stage.run(&[&args[..], &["--json"]].concat()).await;
            let all: Value = serde_json::from_str(&as_json.stdout).unwrap();
            let shown = all["sessions"].as_array().or(all["agents"].as_array()).unwrap();
            assert_eq!((shown.len().to_string().as_str(), &all["more"]), (limit, &json!(is_cut)), "{args:?}");
        }
        let none = stage.run(&[what, &["--limit", "0"]].concat()).await;
        assert_eq!(none.code, Some(2), "{what:?}: {}", none.stderr);
    }

    let shown = stage.run(&["agents", "show", "live", "--json"]).await.stdout;
    let exported = stage.run(&["sessions", "export", "live", "--format", "json"]).await.stdout;
    assert!(serde_json::from_str::<Value>(&shown).is_ok_and(|one| one.is_object()), "{shown}");
    assert_eq!(shown, exported);
}

async fn agents(stage: &Stage) -> Vec<Value> {
    let ended = stage.run(&["agents", "--json"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    serde_json::from_str::<Value>(&ended.stdout).unwrap()["agents"].as_array().unwrap().clone()
}

async fn wait_for_agent(stage: &Stage, what: &str, is_so: impl Fn(&Value) -> bool) -> Value {
    // A number of tries would be a stopwatch: where the shell is quick and the session slow to start, 200 of them are over
    // in two seconds.
    let begun = std::time::Instant::now();
    while begun.elapsed() < HANGS {
        if let Some(one) = agents(stage).await.into_iter().find(|one| is_so(one)) {
            return one;
        }
    }
    panic!("no session that {what}: {:?}", agents(stage).await);
}

/// F-0635: a session in one window waits for a yes, and the shell sees it and for what. It sees when
/// the session is done, when it was stopped, and when its window is closed. Then it can go on.
#[tokio::test(flavor = "multi_thread")]
async fn the_shell_sees_what_a_session_in_a_window_does() {
    let stage = Stage::new([]).await;
    let write = json!({"file_path": "note.txt", "content": "here\n"});
    stage.model.push(Reply::tool_calls(&[("c1", "Write", write)]));
    stage.model.push(Reply::text("Written."));
    assert_eq!(agents(&stage).await, Vec::<Value>::new());
    let terminal = open(&stage, &["--permission-mode", "default"], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    say(&terminal, "write a note");
    let one = wait_for_agent(&stage, "waits", |one| one["state"] == "needs_you").await;
    let id = one["id"].as_str().unwrap();
    assert_eq!((one["title"].as_str(), one["open"].as_bool()), (Some("write a note"), Some(true)));
    let asks = &one["waits_for"][0];
    assert_eq!((&asks["title"], &asks["call"]["name"]), (&json!("Write note.txt"), &json!("Write")));
    let row = stage.run(&["agents"]).await.stdout;
    assert!(row.contains("needs you") && row.contains("asks: Write note.txt"), "{row}");

    terminal.wait_until("the question to count", |screen| is_chosen(screen, "1 ")).unwrap();
    terminal.press(Key::Escape).unwrap();
    wait_for_agent(&stage, "is over", |one| one["state"] != "needs_you").await;
    let shown = stage.run(&["agents", "show", id]).await.stdout;
    assert!(shown.contains("write a note"), "{shown}");
    assert_eq!(leave(terminal), 0);
    assert_eq!(agents(&stage).await, Vec::<Value>::new());

    stage.model.push(Reply::text("Going on."));
    let ended = stage.run(&["-p", "go on", "--resume", id]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(all_of(stage.asked().last().unwrap()).contains("write a note"));
}

/// F-0510: while one program has a session, a second one is told so and can copy it.
#[tokio::test(flavor = "multi_thread")]
async fn two_programs_never_write_one_session() {
    let stage = Stage::new([Reply::text("First.")]).await;
    let mut program =
        stage.command(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"]);
    let mut holder = program.stdin(Stdio::piped()).spawn().unwrap();
    let mut stdin = holder.stdin.take().unwrap();
    stdin.write_all(format!("{}\n", said("hold it")).as_bytes()).await.unwrap();
    let one =
        wait_for_agent(&stage, "is done", |one| one["state"] == "done" && one["line"] == "First.").await;
    let id = one["id"].as_str().unwrap();
    let before = fs::read(file_of(&stage, id)).unwrap();
    let refused = stage.run(&["-p", "me too", "--resume", id]).await;
    assert_eq!(refused.code, Some(2));
    let says = |words: &str| refused.stderr.contains(words);
    assert!(says("open in another program") && says("With --fork-session"), "{}", refused.stderr);
    let copy = say_once(&stage, "me too", "Second.", &["--resume", id, "--fork-session"]).await;
    assert_ne!(copy, id);
    assert_eq!(fs::read(file_of(&stage, id)).unwrap(), before);
    let deleted = stage.run(&["sessions", "delete", id, "--yes"]).await;
    assert_eq!(deleted.code, Some(1), "{}", deleted.stderr);
    drop(stdin);
    assert_eq!(ended(holder).await.code, Some(0));
}

/// F-0510: a second window on the same session shows the conversation. Whoever only reads leaves
/// nothing behind; what is said there is answered in a copy, and a line says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_window_reads_and_goes_on_in_a_copy() {
    let stage = Stage::new([]).await;
    let id = say_once(&stage, "the only question", "The only answer.", &[]).await;
    let first = open(&stage, &["--resume", &id], &[]);
    first.wait_for("The only answer.").unwrap();
    let before = fs::read(file_of(&stage, &id)).unwrap();
    let sessions = || {
        let folder = file_of(&stage, &id).parent().unwrap().to_owned();
        let files = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
        files.filter(|path| path.extension().is_some_and(|ending| ending == "jsonl")).count()
    };

    let second = open(&stage, &["--resume", &id], &[]);
    second.wait_for("The only answer.").unwrap();
    // Before anything is typed, below all that was said: first that this is a copy, and then why.
    let screen = second.wait_for("The original is open in another window").unwrap();
    let at = |words: &str| screen.find(words).unwrap_or_else(|| panic!("{words:?} is not in\n{screen}"));
    let copy = at("This is a copy, called “the only question (fork)”");
    assert!(at("The only answer.") < copy && copy < at("The original is open"), "{screen}");
    assert_eq!(leave(second), 0);
    assert_eq!(sessions(), 1, "it was only read");

    // From inside a session too, and `-c` means the same one.
    let second = open(&stage, &["-c"], &[]);
    second.wait_for("The original is open in another window").unwrap();
    stage.model.push(Reply::text("Answered in the copy."));
    say(&second, "and now?");
    second.wait_for("Answered in the copy.").unwrap();
    let asked = all_of(stage.asked().last().unwrap());
    assert!(asked.contains("the only question") && asked.contains("and now?"), "{asked}");
    assert_eq!(leave(second), 0);
    assert_eq!((sessions(), fs::read(file_of(&stage, &id)).unwrap()), (2, before));

    // The first window never noticed.
    stage.model.push(Reply::text("Still here."));
    say(&first, "are you there?");
    first.wait_for("Still here.").unwrap();
    assert!(!all_of(stage.asked().last().unwrap()).contains("and now?"));
    assert_eq!(leave(first), 0);
}

/// The first window still works. The list says that it is open, and the copy doesn't say that anybody stopped it.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_of_a_session_at_work_says_nothing_about_an_end() {
    let stage = Stage::new([Reply::text("I look at it.").hangs_after(1)]).await;
    let first = open(&stage, &[], &[]);
    first.wait_until("the session to begin", has_begun).unwrap();
    say(&first, "a long job");
    stage.until_asked(1).await;

    let second = open(&stage, &[], &[]);
    second.wait_until("the session to begin", has_begun).unwrap();
    second.type_text("/resume ").unwrap();
    let is_marked = |screen: &str| {
        screen.lines().any(|row| row.contains("a long job") && row.contains("open in another window"))
    };
    second.wait_until("the mark in the list", is_marked).unwrap();
    second.press(Key::Enter).unwrap();
    let screen = second.wait_for("The original is open in another window").unwrap();
    assert!(screen.contains("a long job") && !screen.contains("Stopped after"), "{screen}");
    assert_eq!(leave(second), 0);
}

/// F-0510, F-0270, F-0271: what comes by itself comes in the session it was planned in. A second
/// window on it asks the model nothing, and after a word of the person only what they said.
#[tokio::test(flavor = "multi_thread")]
async fn what_comes_by_itself_does_not_come_twice() {
    let stage = Stage::new([]).await;
    stage.model.answer_to("<goal>", Reply::text("I look at it.").hangs_after(1));
    for (prompt, answer) in
        [("say hi", "Hi."), ("call them", "Called."), ("and now?", "Answered in the copy.")]
    {
        stage.model.answer_to(prompt, Reply::text(answer).with_usage(20_000, 0, 10));
    }
    let asked = |words: &str| stage.asked().iter().filter(|one| last_text(one).contains(words)).count();
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let mut first = stage.command(&args).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut first);
    let id = talk.until("init").await["session_id"].as_str().unwrap().to_owned();
    // A goal that was interrupted rests, and is still there.
    talk.say(&said("/goal the text is friendly")).await;
    talk.until("turn_started").await;
    while asked("<goal>") == 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    talk.say(r#"{"type":"interrupt"}"#).await;
    talk.until("goal_ended").await;
    talk.say(r#"{"type":"schedule","words":"in 8s call them"}"#).await;
    talk.until("scheduled").await;
    talk.say(&said("/loop 1s say hi")).await;
    talk.until("scheduled").await;

    let second = open(&stage, &["--resume", &id], &[]);
    second.wait_for("The original is open in another window").unwrap();
    while talk.until("result").await["result"] != "Called." {}
    for _ in 0..3 {
        assert_eq!(talk.until("result").await["result"], "Hi.");
    }
    say(&second, "and now?");
    second.wait_for("Answered in the copy.").unwrap();
    for _ in 0..3 {
        assert_eq!(talk.until("result").await["result"], "Hi.");
    }
    talk.say(r#"{"type":"interrupt"}"#).await;
    talk.until("unscheduled").await;
    talk.finish().await;
    assert_eq!(ended(first).await.code, Some(0));
    assert_eq!(leave(second), 0);

    let own = fs::read_to_string(file_of(&stage, &id)).unwrap();
    let own = own.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
    let own = own.filter(|line| line["type"] == "message_added" && line["message"]["role"] == "user");
    let loops = own.filter(|line| line.to_string().contains("say hi")).count();
    assert_eq!(asked("say hi"), loops, "each round is one of the first window");
    assert_eq!((asked("call them"), asked("<goal>"), asked("and now?")), (1, 1, 1));
}

/// F-0511: cut at any byte, a session opens with all its whole lines.
#[tokio::test(flavor = "multi_thread")]
async fn a_cut_file_opens_with_everything_before_the_cut() {
    let stage = Stage::new([]).await;
    let id = say_once(&stage, "the only question", "The only answer.", &[]).await;
    let path = file_of(&stage, &id);
    let whole = fs::read(&path).unwrap();
    for cut in [whole.len() - 1, whole.len() - 40, whole.len() / 2] {
        fs::write(&path, &whole[..cut]).unwrap();
        fs::remove_file(path.with_extension("idx")).ok();
        say_once(&stage, "still there?", "Yes.", &["--resume", &id]).await;
        let said = all_of(stage.asked().last().unwrap());
        assert!(said.contains("still there?"), "{said}");
        let lines = whole[..cut].iter().filter(|byte| **byte == b'\n').count();
        let kept = fs::read_to_string(&path).unwrap();
        let first: Vec<&str> = std::str::from_utf8(&whole).unwrap().lines().take(lines).collect();
        assert!(kept.starts_with(&first.join("\n")), "cut at {cut}");
    }
}

/// F-0495: from inside a session, a word of an old one finds it, and Enter opens it.
#[tokio::test(flavor = "multi_thread")]
async fn a_word_finds_an_old_session_and_shows_where_it_was_said() {
    let stage = Stage::new([]).await;
    say_once(&stage, "first the login", "The cookie was marzipan.", &[]).await;
    say_once(&stage, "then the logout", "Fine.", &[]).await;
    let terminal = open(&stage, &[], &[]);
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    terminal.type_text("/resume marzipan").unwrap();
    terminal.wait_until("the one that fits", |screen| screen.contains("first the login")).unwrap();
    let screen = terminal.screen();
    assert!(screen.contains("The cookie was") && !screen.contains("then the logout"), "{screen}");
    terminal.press(Key::Enter).unwrap();
    let is_open = |screen: &str| screen.contains("The cookie was marzipan.") && !screen.contains("/resume");
    terminal.wait_until("the old session", is_open).unwrap();
    assert_eq!(leave(terminal), 0);
}

/// F-0515, F-0601: the list says what going back to each prompt takes. Only the
/// conversation, only the files, or both go back, and a file the person changed since is named and
/// kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_goes_back_to_any_prompt() {
    let stage = Stage::new([]).await;
    let [first, second, third] =
        ["first.txt", "second.txt", "third.txt"].map(|name| stage.project.path().join(name));
    let write = |id: &str, path: &PathBuf, text: &str| {
        Reply::tool_calls(&[(id, "Write", json!({"file_path": path, "content": text}))])
    };
    let terminal = open(&stage, &["--permission-mode", "bypass"], &[]);
    terminal.wait_until("the session to begin", has_begun).unwrap();
    for (prompt, calls) in [
        ("make one", vec![write("c1", &first, "one\n")]),
        ("make two", vec![write("c2", &first, "one, changed\n"), write("c3", &second, "two\n")]),
        ("make three", vec![write("c4", &third, "three\n")]),
    ] {
        calls.into_iter().for_each(|call| stage.model.push(call));
        stage.model.push(Reply::text(&format!("Answer to {prompt}.")));
        say(&terminal, prompt);
        terminal
            .wait_until("the turn to end", |screen| is_over(screen, &format!("Answer to {prompt}.")))
            .unwrap();
    }
    fs::write(&second, "two, by hand\n").unwrap();
    let go_back = |to: &str| {
        say(&terminal, "/rewind");
        terminal
            .wait_until("what each prompt changed", |screen| {
                let has = |prompt: &str, what: &str| {
                    screen.lines().any(|line| line.contains(prompt) && line.contains(what))
                };
                has("make three", "1 new  +1")
                    && has("make two", "1 changed, 2 new")
                    && has("make one", "3 new  +3")
            })
            .unwrap();
        terminal.type_text(to).unwrap();
        let is_listed = |line: &&str| line.contains("make ") && line.contains(" new  +");
        terminal.wait_until("one prompt", |screen| screen.lines().filter(is_listed).count() == 1).unwrap();
        terminal.press(Key::Enter).unwrap();
        terminal.wait_for(&format!("Back to before “{to}”")).unwrap();
        // Before that, a key is too early to be an answer.
        terminal.wait_until("the choices to count", |screen| is_chosen(screen, "1 ")).unwrap();
        let screen = terminal.screen();
        assert!(screen.contains("you changed it since") && screen.contains("second.txt"), "{screen}");
    };
    let asks = |words: &'static str| {
        stage.model.push(Reply::text(&format!("Heard {words}.")));
        say(&terminal, words);
        terminal.wait_until("the turn to end", |screen| is_over(screen, &format!("Heard {words}."))).unwrap();
        all_of(stage.asked().last().unwrap())
    };
    let files = || [&first, &second, &third].map(|path| fs::read_to_string(path).unwrap_or_default());
    let now = files();

    go_back("make two");
    terminal.wait_for("The conversation loses 2 prompts and their answers").unwrap();
    terminal.type_text("3").unwrap();
    // The plan hides that answer too, so it has to be gone first. What is typed before that comes
    // together with the digit, and text is no answer.
    let is_gone =
        |screen: &str| !screen.contains("Back to before “") && !screen.contains("Answer to make two.");
    terminal.wait_until("the prompt to go", is_gone).unwrap();
    // It comes back to be changed and sent again.
    let is_back = |screen: &str| screen.marks("make two");
    terminal.wait_until("the prompt in the input line", is_back).unwrap();
    terminal.press(Key::Ctrl('u')).unwrap();
    terminal.wait_until("an empty input line", |screen| !is_back(screen)).unwrap();
    assert_eq!(files(), now, "only the conversation");
    say(&terminal, "/redo");
    terminal.wait_for("Answer to make three.").unwrap();

    go_back("make two");
    terminal.type_text("2").unwrap();
    terminal.wait_until("the plan to close", |screen| !screen.contains("Back to before “")).unwrap();
    let said = asks("what now");
    assert!(said.contains("make one") && said.contains("make three"), "only the files: {said}");
    assert_eq!(files(), ["one\n", "two, by hand\n", ""]);
    assert_eq!(leave(terminal), 0);
}

/// While a command of one session runs in the sandbox, places such as `.claude` are held in the
/// project. A second session doesn't take them for its own work, neither when they are there from
/// its start nor when they go.
#[tokio::test(flavor = "multi_thread")]
#[cfg(target_os = "linux")]
async fn what_the_sandbox_of_another_session_holds_is_no_change() {
    let holds = Stage::new([]).await;
    let wait = "touch started; while [ ! -e go ]; do sleep 0.02; done; rm started go";
    holds.model.push(Reply::tool_calls(&[("c1", "Bash", json!({"command": wait}))]));
    holds.model.push(Reply::text("Done."));
    let args = ["-p", "wait", "--permission-mode", "acceptEdits"];
    let first = holds.command(&args).spawn().unwrap();
    let project = holds.project.path();
    let look = async {
        while !project.join("started").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(HANGS, look).await.expect("the first command runs");
    assert!(project.join(".claude").exists(), "nothing is held, so this would prove nothing");

    let watches = Stage::new([]).await;
    let go = "touch go; while [ -e started ]; do sleep 0.02; done; sleep 0.5";
    for (id, command) in [("c1", "echo one"), ("c2", go), ("c3", "echo two")] {
        watches.model.push(Reply::tool_calls(&[(id, "Bash", json!({"command": command}))]));
    }
    watches.model.push(Reply::text("Done."));
    let mut program = watches.command(&[
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--permission-mode",
        "acceptEdits",
    ]);
    let mut second = program.current_dir(project).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut second);
    talk.say(&said("go")).await;
    let receipt = talk.until("turn_receipt").await["receipt"].clone();
    // `started` was there before it, and is gone.
    let files = json!({"changed": 0, "created": 0, "deleted": 1, "lines_added": 0, "lines_removed": 0});
    assert_eq!(receipt["files"], files, "{receipt}");
    talk.until("turn_finished").await;
    talk.say(r#"{"type":"plan_rewind"}"#).await;
    let plan = talk.until("rewind_planned").await["plan"].clone();
    assert_eq!((&plan["file_count"], &plan["files"][0]["path"]), (&json!(1), &json!("started")), "{plan}");
    let back = json!({"type": "rewind", "to_event": plan["to_event"], "files": true, "conversation": true});
    talk.say(&back.to_string()).await;
    talk.until("rewound").await;
    assert!(!project.join(".claude").exists() && project.join("started").exists());
    talk.finish().await;
    assert_eq!(ended(second).await.code, Some(0));
    assert_eq!(ended(first).await.code, Some(0));
}
