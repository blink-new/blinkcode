//! Limits of `docs/performance.md` that belong to the program itself.
#![allow(clippy::unwrap_used)]
#![allow(clippy::print_stdout, reason = "the numbers are the point")]

mod support;

use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use blinkcode_testkit::Reply;
use serde_json::json;
use support::*;

/// The limit is 10 ms. The middle one of many starts counts, because a busy machine delays some.
#[test]
#[ignore = "a limit: run with --release"]
fn version_answers_within_10_ms() {
    let mut times: Vec<Duration> = (0..101)
        .map(|_| {
            let start = Instant::now();
            let mut program = Command::new(env!("CARGO_BIN_EXE_blinkcode"));
            assert!(program.arg("--version").stdout(Stdio::null()).status().unwrap().success());
            start.elapsed()
        })
        .collect();
    times.sort();
    println!("--version: {:?} in the middle, {:?} at most", times[50], times[100]);
    assert!(times[50] < Duration::from_millis(10), "{:?}", times[50]);
}

fn middle(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// A repository with some files, as people have them.
fn repository(stage: &Stage) {
    let make = "git init -q -b main . && for i in $(seq 1 500); do echo $i > file$i; done";
    let made = Command::new("sh").args(["-c", make]).current_dir(stage.project.path()).status().unwrap();
    assert!(made.success());
    stage.write("AGENTS.md", &"Use four spaces.\n".repeat(200));
}

/// The limit is for a machine that starts the smallest program in this time. GitHub's differ by half, and a
/// slower one gets as much more as it is slower: so what fails here is our code and not the machine.
const BARE: Duration = Duration::from_micros(600);

fn bare_start() -> Duration {
    let start = Instant::now();
    assert!(Command::new("true").status().unwrap().success());
    start.elapsed()
}

/// From the start of the program until the model has the first request. The best of many counts, and
/// before each of them the smallest program is started, so that both meet the same machine.
#[tokio::test]
#[ignore = "a limit: run with --release"]
async fn the_first_request_leaves_within_30_ms() {
    let stage = Stage::new([]).await;
    repository(&stage);
    // The mode depends on the sandbox, which is tried out beside the rest and remembered.
    for args in [&["-p", "hi"][..], &["-p", "hi", "--permission-mode", "default"]] {
        let (mut times, mut bare) = (Vec::new(), Vec::new());
        for _ in 0..41 {
            stage.model.push(Reply::text("Hi."));
            bare.push(bare_start());
            let start = Instant::now();
            let ended = stage.run(args).await;
            assert_eq!(ended.code, Some(0), "{}", ended.stderr);
            let asked =
                stage.model.requests().into_iter().rfind(|request| request.path.ends_with("completions"));
            times.push(asked.unwrap().at - start);
        }
        let (best, bare_best) = (*times.iter().min().unwrap(), *bare.iter().min().unwrap());
        let limit =
            Duration::from_millis(30).mul_f64((bare_best.as_secs_f64() / BARE.as_secs_f64()).max(1.0));
        println!("start to first request with {args:?}: {best:?} at best, {:?} in the middle", middle(times));
        println!(
            "the smallest program: {bare_best:?} at best, {:?} in the middle, so the limit is {limit:?}",
            middle(bare)
        );
        assert!(best < limit, "{best:?}");
    }
}

/// The same with 1,000 skills of the person, which are found, checked and put into a list first. The best
/// of many counts here too, because a busy machine delays some.
#[tokio::test]
#[ignore = "a limit: run with --release"]
async fn the_first_request_leaves_within_80_ms_with_1_000_skills() {
    let stage = Stage::new([]).await;
    repository(&stage);
    for number in 0..1_000 {
        let folder = stage.home.path().join(format!(".claude/skills/skill-{number:04}"));
        std::fs::create_dir_all(&folder).unwrap();
        let about = "It does one thing and does it well. ".repeat(10);
        let head = format!("name: skill-{number:04}\ndescription: {about}");
        std::fs::write(folder.join("SKILL.md"), format!("---\n{head}\n---\nDo it.\n")).unwrap();
    }
    let mut times = Vec::new();
    for _ in 0..21 {
        stage.model.push(Reply::text("Hi."));
        let start = Instant::now();
        let ended = stage.run(&["-p", "hi"]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let asked = stage
            .model
            .requests()
            .into_iter()
            .rfind(|request| request.path.ends_with("completions"))
            .unwrap();
        assert!(asked.body.to_string().contains("skill-0999"));
        times.push(asked.at - start);
    }
    let best = *times.iter().min().unwrap();
    println!("start to first request with 1,000 skills: {best:?} at best, {:?} in the middle", middle(times));
    assert!(best < Duration::from_millis(80), "{best:?}");
}

/// From one request to the next, with a file read or changed in between.
#[tokio::test]
#[ignore = "a limit: run with --release"]
async fn a_tool_call_takes_10_ms() {
    let stage = Stage::new([]).await;
    repository(&stage);
    let path = stage.write("big.txt", &"some text of a normal length\n".repeat(2_000));
    for n in 0..60 {
        let call = match n % 3 {
            0 => ("Read", json!({"file_path": path, "limit": 100})),
            1 => {
                let (old, new) = if n % 2 == 0 { ("some", "same") } else { ("same", "some") };
                let old = if n == 1 { "some" } else { old };
                (
                    "Edit",
                    json!({"file_path": path, "old_string": old, "new_string": new, "replace_all": true}),
                )
            }
            _ => (
                "Write",
                json!({"file_path": stage.project.path().join(format!("new{n}")), "content": "x\n"}),
            ),
        };
        stage.model.push(Reply::tool_calls(&[(&format!("c{n}"), call.0, call.1)]));
    }
    stage.model.push(Reply::text("Done."));
    let ended = stage.run(&["-p", "go", "--permission-mode", "bypass"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked: Vec<Instant> = stage
        .model
        .requests()
        .iter()
        .filter(|request| request.path.ends_with("completions"))
        .map(|request| request.at)
        .collect();
    assert_eq!(asked.len(), 61);
    let middle = middle(asked.windows(2).map(|pair| pair[1] - pair[0]).collect());
    println!("one call to the next request: {middle:?} in the middle");
    assert!(middle < Duration::from_millis(10), "{middle:?}");
}

/// The whole program: settings, sign-in and the session file must not hold the first frame up.
#[test]
#[cfg(unix)]
#[ignore = "a limit: run with --release"]
fn the_first_frame_is_there_within_50_ms() {
    use blinkcode_testkit::{Answers, Terminal, TerminalOptions, look::is_idle};
    let home = tempfile::tempdir().unwrap();
    // Somebody who is signed in, and a network that swallows everything, as on a train. One that
    // refuses at once would bring the card about it in place of the prompt.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = &format!("http://{}", silent.local_addr().unwrap());
    let environment: Vec<(String, String)> = [
        ("HOME", home.path().to_str().unwrap()),
        ("BLINK_API_KEY", support::KEY),
        ("BLINK_APIS_URL", nowhere.as_str()),
        ("BLINK_APP_URL", nowhere.as_str()),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .to_vec();
    for (what, answers) in
        [("with answers", Answers::modern("rgb:d9/dc/e3", "rgb:0e/10/15")), ("without", Answers::none())]
    {
        let mut times: Vec<Duration> = (0..21)
            .map(|_| {
                let options = TerminalOptions {
                    program: env!("CARGO_BIN_EXE_blinkcode").into(),
                    args: Vec::new(),
                    cwd: home.path().into(),
                    env: environment.clone(),
                    rows: 40,
                    cols: 120,
                };
                let terminal = Terminal::start_with(options, answers.clone()).unwrap();
                terminal.wait_until("an empty prompt", is_idle).unwrap();
                terminal.elapsed()
            })
            .collect();
        times.sort();
        println!("start to first frame, {what}: {:?} in the middle, {:?} at most", times[10], times[20]);
        assert!(times[10] < Duration::from_millis(50), "{what}: {:?}", times[10]);
    }
}

/// A person who types, at the whole program.
#[cfg(unix)]
mod typing {
    use std::{
        fs,
        io::{BufWriter, Write},
        path::{Path, PathBuf},
        thread,
    };

    use blinkcode_testkit::{Key, Terminal, look::is_idle};

    use super::{support::person::*, *};

    /// How long each key of a word takes to its letter on the screen. The word is taken away
    /// again. The terminal of the test looks every 5 ms, so up to that much is the test.
    fn keys(terminal: &Terminal, what: &str, word: &str) {
        let mut typed = String::new();
        let mut times = Vec::new();
        for letter in word.chars() {
            typed.push(letter);
            let begun = Instant::now();
            terminal.type_text(&letter.to_string()).unwrap();
            terminal.wait_for_marked(&typed).unwrap();
            times.push(begun.elapsed());
            thread::sleep(Duration::from_millis(15));
        }
        terminal.press(Key::Ctrl('u')).unwrap();
        times.sort();
        let (middle, most) = (times[times.len() / 2], times[times.len() - 1]);
        println!("a key {what}: {middle:?} in the middle, {most:?} at most");
        assert!(middle < Duration::from_millis(21), "{what}: {middle:?} in the middle");
        assert!(most < Duration::from_millis(60), "{what}: {most:?} at most");
    }

    const WORD: &str = "thequickbrownfoxjumpsoverthelazydog";

    fn find(folder: &Path, name: &str) -> Option<PathBuf> {
        fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
            let path = entry.path();
            if path.is_dir() { find(&path, name) } else { path.ends_with(name).then_some(path) }
        })
    }

    /// F-0576: a session of 10,000 messages, and an answer that arrives with 1,000 words a second.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "a limit: run with --release"]
    async fn a_key_shows_at_once_in_a_long_session_while_an_answer_streams() {
        let stage = Stage::new([Reply::text("It is in the file.")]).await;
        let id = "0198f0a0-0000-7000-8000-000000000001";
        assert_eq!(stage.run(&["--session-id", id, "-p", "where is it?"]).await.code, Some(0));
        let file = find(stage.home.path(), &format!("{id}.jsonl")).unwrap();
        // The one turn, 5,000 times, without the facts that only stand in front of the first one.
        let lines: Vec<serde_json::Value> = fs::read_to_string(&file)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let begins = lines.iter().position(|line| line["type"] == "turn_started").unwrap();
        let mut out = BufWriter::new(fs::OpenOptions::new().append(true).open(&file).unwrap());
        let mut seq = lines.last().unwrap()["seq"].as_u64().unwrap();
        for _ in 1..5_000 {
            for line in &lines[begins..] {
                seq += 1;
                let mut line = line.clone();
                line["seq"] = json!(seq);
                if let Some(parts) = line["message"]["parts"].as_array_mut() {
                    parts.retain(|part| !part.to_string().contains("<environment>"));
                }
                writeln!(out, "{line}").unwrap();
            }
        }
        out.flush().unwrap();

        let words: String = (0..20_000).map(|n| format!("word{n} ")).collect();
        stage.model.push(Reply::text(&words).split_every(40).with_pause(Duration::from_millis(1)));
        let begun = Instant::now();
        let terminal = open(&stage, &["--resume", id], &[]);
        terminal.wait_for("It is in the file.").unwrap();
        println!("the session is there after {:?}", begun.elapsed());
        keys(&terminal, "in a session of 10,000 messages", WORD);
        say(&terminal, "tell me all of it");
        terminal.wait_for("word500").unwrap();
        keys(&terminal, "there, while an answer streams", WORD);
        assert!(terminal.screen().contains("esc stop"), "it streamed all the time");
    }

    /// F-0586: `@` in a repository of a million files, from the first moment on.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "a limit: run with --release"]
    async fn a_key_shows_at_once_while_a_million_files_are_looked_through() {
        let stage = Stage::new([]).await;
        let root = stage.project.path();
        // Links are much quicker to make than files, and are found the same way.
        thread::scope(|scope| {
            for part in 0..4 {
                scope.spawn(move || {
                    for folder in (part..1_000).step_by(4) {
                        let folder = root.join(format!("d{}/f{folder:04}", folder / 20));
                        fs::create_dir_all(&folder).unwrap();
                        let first = folder.join("m0.rs");
                        fs::write(&first, "").unwrap();
                        for file in 1..1_000 {
                            fs::hard_link(&first, folder.join(format!("m{file}.rs"))).unwrap();
                        }
                    }
                });
            }
        });
        stage.write("d42/f0850/needle_in_the_hay.rs", "");
        let terminal = open(&stage, &[], &[]);
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        keys(&terminal, "while a million files are looked through", "@needleinthehay");
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        terminal.type_text("@needleinthehay").unwrap();
        terminal.wait_for("d42/f0850/needle_in_the_hay.rs").unwrap();
        let took = terminal.elapsed();
        println!("found among a million files after another {took:?}");
        terminal.press(Key::Ctrl('u')).unwrap();
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        keys(&terminal, "with all of them known", "@m999rs");
    }

    /// F-0624: a line of 10 MB that is read and changed, and a file of 1 GB.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "a limit: run with --release"]
    async fn a_key_shows_at_once_with_huge_lines_and_files_open() {
        let stage = Stage::new([]).await;
        let long = stage.write("long.json", &format!("{{\"needle\": \"{}\"}}\n", "x y ".repeat(2_500_000)));
        let huge = stage.project.path().join("huge.log");
        let mut out = BufWriter::new(fs::File::create(&huge).unwrap());
        let block = "2026-12-30 12:00:00 a line of the log, like all the others\n".repeat(18_000);
        for _ in 0..1_000 {
            out.write_all(block.as_bytes()).unwrap();
        }
        out.flush().unwrap();
        let calls = [
            ("Read", json!({"file_path": long})),
            ("Edit", json!({"file_path": long, "old_string": "needle", "new_string": "thread"})),
            ("Read", json!({"file_path": huge, "offset": 17_000_000, "limit": 2_000})),
        ];
        for (n, (name, input)) in calls.into_iter().enumerate() {
            stage.model.push(Reply::tool_calls(&[(&format!("c{n}"), name, input)]));
        }
        let words: String = (0..20_000).map(|n| format!("word{n} ")).collect();
        stage.model.push(Reply::text(&words).split_every(40).with_pause(Duration::from_millis(1)));
        let terminal = open(&stage, &["--permission-mode", "acceptEdits"], &[]);
        terminal.wait_until("an empty prompt", is_idle).unwrap();
        say(&terminal, "change it");
        terminal.wait_for("esc stop").unwrap();
        keys(&terminal, "while they are read and changed", WORD);
        terminal.wait_for("word500").unwrap();
        keys(&terminal, "with a line of 10 MB and a file of 1 GB open", WORD);
        assert!(stage.read("long.json").starts_with("{\"thread\""));
    }
}

/// The variable with which tests stand in for the company's folder must mean nothing in a program
/// people get: with it anybody could take the company's rules away.
#[tokio::test]
#[ignore = "about the optimised build: run with --release"]
async fn a_released_program_takes_the_companys_folder_from_nobody() {
    let stage = Stage::new([Reply::text("Hi.")]).await;
    let company = stage.home.path().join("company");
    std::fs::create_dir(&company).unwrap();
    std::fs::write(company.join("managed.json"), "broken").unwrap();
    let mut command = stage.command(&["-p", "hi"]);
    command.env("BLINKCODE_TEST_SYSTEM_FOLDER", &company);
    let ended = stage.end(command, None).await;
    assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""), "the folder was read");
}

/// F-0480: a gigabyte from a command. The program stays under its limit for an idle session, and
/// the model gets the start, the end and the place of the whole.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a limit: run with --release"]
async fn a_gigabyte_of_output_stays_out_of_memory() {
    let stage = Stage::new([]).await;
    // A disk of its own, in memory, so that the test asks neither how full nor how slow this one is.
    let data = stage.home.path().join("blinkcode");
    std::fs::create_dir(&data).unwrap();
    // Two lines in turn, because one that repeats is folded and needs no file.
    let lines = "yes $'one line of forty bytes, more or less..\\nthe other of forty bytes, more or less.'";
    let print = format!("echo first; {lines} | head -c 1000000000; echo; echo last");
    stage.model.push(Reply::tool_calls(&[("c1", "Bash", json!({"command": print}))]));
    let count = format!("cat '{}'/data/sessions/*/*.out/commands/*.txt | wc -c", data.display());
    let count = json!({"command": count, "unconfined_reason": "the outputs are hidden"});
    stage.model.push(Reply::tool_calls(&[("c2", "Bash", count)]));
    // Long enough to read the peak once more after the command has ended.
    stage.model.push(Reply::text("Done.").with_pause(Duration::from_millis(500)));
    let disk = |bwrap: &mut tokio::process::Command| {
        bwrap.args(["--size", "2000000000", "--tmpfs", data.to_str().unwrap()]);
    };
    let child = calls::behind(&stage, &["-p", "print", "--permission-mode", "bypass"], disk).spawn().unwrap();
    let status = format!("/proc/{}/status", child.id().unwrap());
    let peak = tokio::spawn(async move {
        let mut peak = 0;
        while let Ok(text) = std::fs::read_to_string(&status) {
            let line = text.lines().find_map(|line| line.strip_prefix("VmHWM:"));
            let Some(line) = line else { break };
            peak = line.split_whitespace().next().unwrap().parse::<u64>().unwrap() / 1024;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        peak
    });
    // A slow disk needs its time. This only catches a hang.
    let ended = tokio::time::timeout(Duration::from_secs(120), child.wait_with_output()).await;
    let ended = ended.expect("the program ends").unwrap();
    assert_eq!(
        String::from_utf8_lossy(&ended.stdout),
        "Done.\n",
        "{}",
        String::from_utf8_lossy(&ended.stderr)
    );
    let got = last_text(&stage.asked()[1]);
    let peak = peak.await.unwrap();
    println!("a gigabyte of output: {peak} MB at most");
    assert!(peak < 40, "{peak} MB");
    assert!(
        got.len() < 31_000 && got.starts_with("first\n") && got.trim_end().ends_with("last"),
        "{got:.300}"
    );
    assert!(got.contains("The whole output is in "), "{got:.300}");
    let whole = last_text(&stage.asked()[2]);
    assert_eq!(whole.trim(), (1_000_000_000 + "first\n\nlast\n".len()).to_string());
}

/// MODEL-041: a server says nothing for ten seconds in the middle of its answer. The limit is 1% of
/// a core.
#[tokio::test]
#[cfg(target_os = "linux")]
#[ignore = "a limit: run with --release"]
async fn waiting_for_a_silent_server_takes_no_processor() {
    let stage = Stage::new([Reply::text("one two three").hangs_after(1)]).await;
    let mut child = stage.command(&["-p", "go"]).spawn().unwrap();
    while stage.asked().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // What the start itself took is not what is measured.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let stat = format!("/proc/{}/stat", child.id().unwrap());
    let used = || {
        let stat = std::fs::read_to_string(&stat).unwrap();
        // Behind the name of the program, which can hold anything: user and system time are fields
        // 14 and 15 of all, in hundredths of a second.
        let rest = stat.rsplit_once(") ").unwrap().1;
        rest.split(' ').skip(11).take(2).map(|field| field.parse::<u64>().unwrap()).sum::<u64>()
    };
    let before = used();
    tokio::time::sleep(Duration::from_secs(10)).await;
    let hundredths = used() - before;
    println!("silent server: {hundredths} hundredths of a second in ten seconds");
    assert!(child.try_wait().unwrap().is_none(), "it still waits");
    child.kill().await.unwrap();
    assert!(hundredths <= 10, "{hundredths}");
}

/// What the program in this terminal holds in memory, in MB. Linux only.
#[cfg(target_os = "linux")]
fn memory_of(home: &std::path::Path) -> u64 {
    let mark = format!("HOME={}", home.display());
    let processes = std::fs::read_dir("/proc").unwrap().flatten().map(|entry| entry.path());
    let ours = processes.filter(|path| {
        let has_home = std::fs::read(path.join("environ"))
            .is_ok_and(|text| text.split(|byte| *byte == 0).any(|one| one == mark.as_bytes()));
        has_home && std::fs::read_link(path.join("exe")).is_ok_and(|exe| exe.ends_with("blinkcode"))
    });
    let resident = |path: std::path::PathBuf| {
        let text = std::fs::read_to_string(path.join("status")).ok()?;
        let line = text.lines().find(|line| line.starts_with("VmRSS"))?.to_owned();
        line.split_whitespace().nth(1)?.parse::<u64>().ok()
    };
    ours.filter_map(resident).max().unwrap() / 1024
}

/// F-0509: 100,000 events and 1 GB of output, in the program itself: opening, a page, a search.
#[tokio::test(flavor = "multi_thread")]
#[cfg(target_os = "linux")]
#[ignore = "a limit: run with --release"]
async fn a_huge_session_opens_scrolls_and_searches_in_the_program() {
    use blinkcode_protocol::{Access, EventBody, Message, ToolCall, ToolResult};
    use blinkcode_testkit::Key;
    let stage = Stage::new([]).await;
    let store = blinkcode_store::Store::open(stage.home.path().join("blinkcode/data")).unwrap();
    let cwd = stage.project.path().to_owned();
    let session = store.create(blinkcode_store::NewSession { cwd, id: None, title: None }).unwrap();
    let add = |body: EventBody| assert_eq!(session.append(None, body).unwrap().unsaved, None);
    let line = "test result: ok. 12 passed; 0 failed; finished in 0.31s\n";
    let output = line.repeat(43_000 / line.len());
    for i in 0..25_000 {
        // The engine sums up long before a model can't read any more.
        if i % 100 == 99 {
            add(EventBody::Compacted {
                before_tokens: 900_000,
                after_tokens: 5_000,
                summary: "The tests pass.".into(),
                start: Some("What happened so far: the tests pass.".into()),
                kept_from: None,
                cleared_before: None,
            });
        }
        let said = if i % 50 == 0 {
            Message::user(format!("prompt {i}"))
        } else {
            Message::assistant(format!("answer {i}"))
        };
        add(EventBody::MessageAdded { message: said });
        let id = format!("call_{i}");
        let arguments = r#"{"command":"cargo test"}"#.to_owned();
        let call = ToolCall { id: id.clone(), name: "Bash".into(), arguments };
        let message = Message {
            role: blinkcode_protocol::Role::Assistant,
            parts: vec![blinkcode_protocol::Part::ToolCall(call.clone())],
        };
        add(EventBody::MessageAdded { message });
        add(EventBody::ToolStarted { call, access: Access::None, title: "cargo test".into() });
        let result = ToolResult::ok(&id, format!("{i} {output}"));
        add(EventBody::ToolFinished { call_id: id, result, duration_ms: 1, display: None });
    }
    let id = session.id().to_string();
    drop(session);
    let mut opening = Vec::new();
    for round in 0..5 {
        let start = Instant::now();
        let terminal = person::open(&stage, &["--resume", &id], &[]);
        terminal.wait_for("answer 24999").unwrap();
        opening.push(start.elapsed());
        if round < 4 {
            continue;
        }
        let start = Instant::now();
        terminal.press(Key::PageUp).unwrap();
        terminal.wait_until("an earlier page", |screen| !screen.contains("answer 24999")).unwrap();
        let page = start.elapsed();
        println!("one page: {page:?}, opening: {opening:?}");
        assert!(page < Duration::from_millis(100), "{page:?}");
        let memory = memory_of(stage.home.path());
        println!("memory: {memory} MB");
        assert!(memory < 200, "{memory} MB");
    }
    let middle = middle(opening);
    println!("start until the last answer of a huge session is on screen: {middle:?} in the middle");
    assert!(middle < Duration::from_millis(1500), "{middle:?}");
}

/// F-0509: a session whose words are long: 20 MB pasted, 18 MB answered, 96 MB thought, and 56 MB that other agents
/// wrote. What nobody looks at stays in its file.
#[tokio::test(flavor = "multi_thread")]
#[cfg(target_os = "linux")]
#[ignore = "a limit: run with --release"]
async fn a_session_of_long_texts_opens_at_once_and_stays_small() {
    use blinkcode_protocol::{EventBody, Message, Part, Role};
    use blinkcode_testkit::Key;
    let stage = Stage::new([]).await;
    let store = blinkcode_store::Store::open(stage.home.path().join("blinkcode/data")).unwrap();
    let cwd = stage.project.path().to_owned();
    let session = store.create(blinkcode_store::NewSession { cwd, id: None, title: None }).unwrap();
    let add = |agent: Option<&str>, body: EventBody| {
        assert_eq!(session.append(agent, body).unwrap().unsaved, None);
    };
    // No two lines are the same, or the file would hold them once.
    let long = |what: &str, number: usize, kilobytes: usize| -> String {
        let line =
            |at: usize| format!("{what} {number}, line {at}: the value is read before the lock is held\n");
        (0..kilobytes * 1_000 / line(100).len()).map(line).collect()
    };
    let said = |who: &str, number: usize| {
        let thought = Part::Reasoning { text: long(&format!("{who} thought"), number, 16), opaque: None };
        let answer = Part::Text { text: format!("{}\n\n{who} ends {number}", long(who, number, 12)) };
        Message { role: Role::Assistant, parts: vec![thought, answer] }
    };
    for agent in 0..20 {
        let id = format!("agent_{agent}");
        let (name, model, task) = (format!("worker {agent}"), "test/model".into(), "Look for it".into());
        add(None, EventBody::AgentStarted { id: id.clone(), name, model, task, kind: None, folder: None });
        for number in 0..100 {
            add(Some(&id), EventBody::MessageAdded { message: said("worker", agent * 100 + number) });
        }
        let ended = (true, format!("found {agent}"), false, false);
        let (ok, summary, cut_off, stopped) = ended;
        add(None, EventBody::AgentFinished { id, ok, summary, cut_off, stopped });
    }
    for number in 0..1_500 {
        // The engine sums up long before a model can't read any more, and holds only what came after that.
        if number % 15 == 14 {
            add(
                None,
                EventBody::Compacted {
                    before_tokens: 900_000,
                    after_tokens: 5_000,
                    summary: "It works.".into(),
                    start: Some("What happened so far: it works.".into()),
                    kept_from: None,
                    cleared_before: None,
                },
            );
        }
        if number % 3 == 0 {
            add(None, EventBody::MessageAdded { message: Message::user(long("paste", number, 40)) });
        }
        add(None, EventBody::MessageAdded { message: said("answer", number) });
        for more in 0..3 {
            let text = long("more thought", number * 3 + more, 16);
            let parts =
                vec![Part::Reasoning { text, opaque: None }, Part::Text { text: format!("step {more}") }];
            add(None, EventBody::MessageAdded { message: Message { role: Role::Assistant, parts } });
        }
    }
    add(None, EventBody::MessageAdded { message: Message::assistant("the last answer") });
    let id = session.id().to_string();
    drop(session);
    let mut opening = Vec::new();
    let mut memory = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let terminal = person::open(&stage, &["--resume", &id], &[]);
        terminal.wait_for("the last answer").unwrap();
        opening.push(start.elapsed());
        memory.push(memory_of(stage.home.path()));
        if memory.len() < 5 {
            continue;
        }
        // All thoughts are searched, and the first letter stands in every one of them.
        terminal.type_text("/view verbose\r").unwrap();
        terminal.press(Key::Ctrl('o')).unwrap();
        terminal.wait_for("/ search").unwrap();
        terminal.type_text("/").unwrap();
        terminal.wait_for("close search").unwrap();
        let mut letters = Vec::new();
        for letter in "line 99: the value".chars() {
            let is_done = |screen: &str| screen.contains(" of ") && !screen.contains("so far");
            let start = Instant::now();
            terminal.type_text(&letter.to_string()).unwrap();
            // The old number stands there until the next frame.
            tokio::time::sleep(Duration::from_millis(20)).await;
            terminal.wait_until("all to be searched", is_done).unwrap();
            letters.push(start.elapsed());
        }
        println!("one letter of a search in 96 MB of thoughts: {letters:?}");
        println!("memory after it: {} MB", memory_of(stage.home.path()));
    }
    println!("long texts: {opening:?}, memory: {memory:?} MB");
    assert!(middle(opening) < Duration::from_millis(1000));
    assert!(memory.iter().all(|memory| *memory < 200), "{memory:?} MB");
}

/// F-0496: the list of 50,000 sessions, inside the program. No session file can be read, so
/// it is there without one.
#[tokio::test(flavor = "multi_thread")]
#[cfg(target_os = "linux")]
#[ignore = "a limit: run with --release"]
async fn the_list_of_50_000_sessions_opens_at_once() {
    use std::os::unix::fs::PermissionsExt;
    let stage = Stage::new([Reply::text("Yes.")]).await;
    let ended = stage.run(&["-p", "the only one written by the program"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let sessions = stage.home.path().join("blinkcode/data/sessions");
    let folder = std::fs::read_dir(&sessions).unwrap().flatten().map(|entry| entry.path());
    let folder = folder.into_iter().find(|path| path.is_dir() && !path.ends_with(".open")).unwrap();
    for i in 0..50_000 {
        let text = format!(
            "{{\"blinkcode_session\":1,\"id\":\"s{i:07}\",\"created_at\":{at}}}\n{}\n",
            json!({"seq": 1, "at": 1_798_000_000_000u64 + i, "type": "message_added",
                "message": {"role": "user", "parts": [{"type": "text", "text": format!("saved task {i}")}]}}),
            at = 1_798_000_000_000u64 + i,
        );
        std::fs::write(folder.join(format!("s{i:07}.jsonl")), text).unwrap();
    }
    let store = blinkcode_store::Store::open(stage.home.path().join("blinkcode/data")).unwrap();
    store.refresh_index().unwrap();
    for i in 0..50_000 {
        let file = folder.join(format!("s{i:07}.jsonl"));
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
    }
    // Two processors, as many computers in a cloud have. With more of them nobody sees what else runs at the start.
    let terminal = person::open_shell(&stage, r#"exec taskset -c 0,1 "$BLINKCODE""#, &[]);
    terminal.wait_until("the session to begin", blinkcode_testkit::look::has_begun).unwrap();
    let start = Instant::now();
    terminal.type_text("/resume ").unwrap();
    terminal.wait_for("saved task 499").unwrap();
    println!("the list of 50,000 sessions: {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_millis(300), "{:?}", start.elapsed());
}

/// F-0517: 50,000 files are deleted by a command and come back, in the program itself. How long that
/// took is what it tells the person.
#[tokio::test]
#[cfg(target_os = "linux")]
#[ignore = "a limit: run with --release"]
async fn fifty_thousand_files_come_back_in_seconds() {
    let stage = Stage::new([]).await;
    for folder in 0..500 {
        let path = stage.project.path().join(format!("src/part{folder}"));
        std::fs::create_dir_all(&path).unwrap();
        for file in 0..100 {
            let text = format!("export const value{file} = {folder};\n").repeat(1 + (folder + file) % 60);
            std::fs::write(path.join(format!("file{file}.ts")), text).unwrap();
        }
    }
    let ended = stage.run(&["dare", "rm -rf src"]).await;
    assert_eq!(ended.code, Some(0), "{}{}", ended.stdout, ended.stderr);
    assert!(ended.stdout.contains("50,000 files compared byte by byte, all as before"), "{}", ended.stdout);
    let last = ended.stdout.lines().last().unwrap();
    println!("{last}");
    let time = last.rsplit(" in ").next().unwrap();
    let seconds = time.strip_suffix("ms").map(|ms| ms.parse::<f64>().unwrap() / 1000.0);
    let seconds = seconds.or_else(|| time.strip_suffix('s')?.parse().ok());
    assert!(seconds.is_some_and(|seconds| seconds < 6.0), "{last}");
}

/// Work that begins in a home folder with 300,000 files. Nobody waits for undo there, before a command,
/// after it or at the end of a turn; and in a project of that size, no longer than its patience.
#[tokio::test]
#[cfg(target_os = "linux")]
#[ignore = "a limit: run with --release"]
async fn nobody_waits_for_undo_in_a_huge_folder() {
    let stage = Stage::new([]).await;
    let folder = stage.project.path().to_owned();
    for part in 0..3_000 {
        let path = folder.join(format!("part{}/{part}", part % 60));
        std::fs::create_dir_all(&path).unwrap();
        for file in 0..100 {
            std::fs::write(path.join(format!("{file}.txt")), "x").unwrap();
        }
    }
    std::fs::write(folder.join("list.txt"), "one\n").unwrap();
    let bash = |command: &str| Reply::tool_calls(&[("c", "Bash", json!({"command": command}))]);
    let read = json!({"file_path": folder.join("list.txt")});
    let edit = json!({"file_path": folder.join("list.txt"), "old_string": "one", "new_string": "two"});
    for (place, is_home) in [("home", true), ("project", false)] {
        std::fs::write(folder.join("list.txt"), "one\n").unwrap();
        let replies = [
            bash("pwd"),
            bash("ls | head -3"),
            bash("touch made"),
            Reply::tool_calls(&[("r", "Read", read.clone())]),
            Reply::tool_calls(&[("e", "Edit", edit.clone())]),
            bash("touch made again"),
            Reply::text("Done."),
        ];
        replies.into_iter().for_each(|reply| stage.model.push(reply));
        let mut command =
            stage.command(&["-p", "go", "--permission-mode", "bypass", "--output-format", "stream-json"]);
        if is_home {
            command.env("HOME", &folder);
        }
        let ended = ended(command.spawn().unwrap()).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let lines = ended.lines();
        let at = |line: &serde_json::Value| line["at"].as_u64().unwrap();
        let mut slowest = 0;
        for start in lines.iter().filter(|line| line["type"] == "tool_started") {
            let id = &start["call"]["id"];
            let is_end = |line: &&serde_json::Value| {
                line["type"] == "tool_finished" && line["result"]["call_id"] == *id
            };
            let end = lines.iter().filter(is_end).find(|line| at(line) >= at(start)).unwrap();
            let took = at(end) - at(start);
            println!("{place}: {} took {took} ms", start["title"]);
            slowest = slowest.max(took);
        }
        let of = |kind: &str| at(lines.iter().rfind(|line| line["type"] == kind).unwrap());
        let ending = of("turn_receipt") - of("message_added");
        println!("{place}: the end of the turn took {ending} ms");
        // Twice its patience, and the command itself.
        let most = if is_home { 150 } else { 600 };
        assert!(slowest < most && ending < most, "{place}: {slowest} ms, {ending} ms at the end");
    }
}
