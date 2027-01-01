//! The limits of docs/performance.md, with generated load. Run in an optimised build:
//! `cargo nextest run -p blinkcode-store --cargo-profile limits --run-ignored only`

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{
    fs,
    time::{Duration, Instant},
};

use blinkcode_api::{FileChange, FileJournal};
use blinkcode_protocol::EventBody;
use blinkcode_store::{ChangeLimits, IndexState, ListQuery, OnConflict, RewindScope, SearchQuery, Store};
use common::*;

/// The quickest of a few, which is the one other programs disturbed least.
fn best<T>(times: usize, mut run: impl FnMut() -> T) -> Duration {
    (0..times)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(run());
            start.elapsed()
        })
        .min()
        .unwrap()
}

#[track_caller]
fn within(what: &str, took: Duration, limit: Duration) {
    println!("{what}: {took:?} (limit {limit:?})");
    assert!(took <= limit, "{what} took {took:?}, the limit is {limit:?}");
}

/// `--continue` in a folder with 10,000 sessions looks at every file, and reads only what the index lacks. Where it lacks
/// very many, the newest file has to do.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn the_last_of_10_000_sessions_is_found_at_once() {
    let place = Place::new();
    let folder = place.start().path().parent().unwrap().to_owned();
    let write = |number: u64| {
        let (id, at) = (format!("s{number:05}"), 1_798_000_000_000 + number);
        let said =
            blinkcode_protocol::Event { seq: 1, at, agent_id: None, body: user(&format!("task {number}")) };
        let header = format!("{{\"blinkcode_session\":1,\"id\":\"{id}\",\"created_at\":{at}}}");
        let text = format!("{header}\n{}\n", serde_json::to_string(&said).unwrap());
        fs::write(folder.join(format!("{id}.jsonl")), text).unwrap();
    };
    (0..9_000).for_each(write);
    place.store.refresh_index().unwrap();
    let project = place.store.project(&place.project).unwrap().id;
    let last = || {
        // As the next start of the program.
        let (store, start) = (Store::open(place.store.data()).unwrap(), Instant::now());
        (store.latest(&project).unwrap().unwrap().title, start.elapsed())
    };
    for (what, from, to) in [
        ("all in the index", 9_000, 9_000),
        ("one is missing", 9_000, 9_001),
        ("100 are missing", 9_001, 9_101),
        ("1,000 are missing", 9_101, 10_101),
    ] {
        (from..to).for_each(write);
        let (title, took) = last();
        assert_eq!(title, format!("task {}", to - 1), "{what}");
        within(&format!("the last of 10,000 sessions, {what}"), took, Duration::from_millis(300));
    }
    let start = Instant::now();
    place.store.refresh_index().unwrap();
    println!("the other sessions are read beside that in {:?}", start.elapsed());
}

/// STATE-023, STATE-078, STATE-178: 100,000 events and 1 GB of tool output.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn a_huge_session_opens_and_scrolls_at_once() {
    let place = Place::new();
    let session = place.start();
    let base = noise(1 << 20, 7);
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    let mut bytes = 0;
    for i in 0..25_000usize {
        let id = format!("call_{i}");
        let from = (i * 31) % (base.len() - 45_000);
        let output = format!("{i} {}", &base[from..from + 43_000]);
        bytes += output.len();
        let begin = Instant::now();
        add(
            &session,
            if i % 50 == 0 { user(&format!("prompt {i}")) } else { assistant(&format!("answer {i}")) },
        );
        add(&session, tool_started(&call(&id, "cargo test")));
        add(&session, tool_finished(&id, &output));
        add(&session, spent("m", 3, Some(0.001)));
        slowest = slowest.max(begin.elapsed());
    }
    assert!(bytes > 1 << 30, "{bytes}");
    println!("written in {:?}, slowest four events {slowest:?}", start.elapsed());
    let id = session.id().clone();
    let path = file_of(&place, &session);
    drop(session);
    let size = |ending: &str| fs::metadata(path.with_extension(ending)).unwrap().len() >> 20;
    println!("on disk: {} MB of lines, {} MB of long texts", size("jsonl"), size("big"));

    within("open", best(5, || place.store.read(&id).unwrap().len()), Duration::from_millis(200));
    let reader = place.store.read(&id).unwrap();
    assert_eq!(reader.len(), 100_001);
    let mut at = 0;
    let screen = best(200, || {
        at = (at + 48_611) % 99_900;
        reader.records(at..at + 60).unwrap()
    });
    within("a screen anywhere", screen, Duration::from_millis(8));
    let record = &reader.records(99_999..100_000).unwrap()[0];
    let Some(EventBody::ToolFinished { .. }) = record.known() else { panic!("{record:?}") };
    let slice = best(20, || reader.long_text(&record.long[0], 20_000..24_000).unwrap());
    within("a piece of a long output", slice, Duration::from_millis(8));
    within("everything to go on", best(3, || reader.replay(None).unwrap()), Duration::from_secs(1));
    within("resume", best(3, || place.store.resume(&id).unwrap()), Duration::from_millis(400));

    fs::remove_file(path.with_extension("idx")).unwrap();
    within(
        "open without its offsets",
        best(3, || place.store.read(&id).unwrap()),
        Duration::from_millis(400),
    );
}

/// STATE-023: one result of 1 GB.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn one_result_of_a_gigabyte_is_read_in_pieces() {
    let place = Place::new();
    let session = place.start();
    let piece = noise(1 << 20, 8);
    let huge: String = std::iter::repeat_n(piece.as_str(), 1024).collect();
    let start = Instant::now();
    add(&session, tool_finished("a", &huge));
    println!("written in {:?}", start.elapsed());
    let id = session.id().clone();
    drop(session);
    drop(huge);
    within("open", best(5, || place.store.read(&id).unwrap()), Duration::from_millis(20));
    let reader = place.store.read(&id).unwrap();
    let text = reader.records(1..2).unwrap()[0].long[0].clone();
    let middle = 700u64 << 20;
    assert_eq!(reader.long_text(&text, middle..middle + 100).unwrap(), piece[..100]);
    within(
        "a piece",
        best(20, || reader.long_text(&text, middle..middle + 9000).unwrap()),
        Duration::from_millis(8),
    );
}

/// The part of "our own code adds 5 ms to a model call" that is ours.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn an_event_is_saved_in_no_time() {
    let place = Place::new();
    let session = place.start();
    let mut times: Vec<_> = (0..5000)
        .map(|i| {
            let start = Instant::now();
            add(&session, assistant(&format!("answer {i} {}", "word ".repeat(100))));
            start.elapsed()
        })
        .collect();
    times.sort();
    within("the middle one", times[2500], Duration::from_micros(200));
    within("99 of 100", times[4950], Duration::from_millis(2));
}

/// 50,000 files in 1,000 folders, most of them small, as in a large repository.
fn many_files(root: &std::path::Path) -> usize {
    let text = noise(1 << 20, 9);
    let mut bytes = 0;
    for folder in 0..1000 {
        let dir = root.join(format!("part{}/pkg{folder}/src", folder % 20));
        fs::create_dir_all(&dir).unwrap();
        for i in 0..50 {
            let size = if i == 0 { 90_000 } else { 300 + (folder * 37 + i * 91) % 5000 };
            let from = (folder * 50 + i) * 17 % (text.len() - size);
            fs::write(dir.join(format!("f{i}.rs")), format!("{folder} {i} {}", &text[from..from + size]))
                .unwrap();
            bytes += size;
        }
    }
    bytes
}

/// STATE-078, STATE-179: undo of `rm -rf` of 50,000 files, and what it costs until then.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn a_project_of_50_000_files_is_covered_and_restored_quickly() {
    let place = Place::new();
    println!("{} MB in 50,000 files", many_files(&place.project) >> 20);
    let root = place.project.canonicalize().unwrap();
    // Its repository, with 10,000 loose objects.
    let git = root.join(".git");
    for i in 0..10_000 {
        let folder = git.join(format!("objects/{:02x}", i % 256));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{i:038x}")), i.to_string()).unwrap();
    }
    fs::write(git.join("HEAD"), format!("00{:038x}\n", 0)).unwrap();
    fs::create_dir(git.join("refs")).unwrap();
    let session = place.start();
    let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
    // What was written a moment ago is read again. An old project is not that new.
    std::thread::sleep(Duration::from_millis(100));
    within(
        "save the project for the first time",
        best(1, || journal.prepare().unwrap()),
        Duration::from_secs(20),
    );
    println!("on disk for undo: {} MB", journal.disk_used().unwrap() >> 20);
    let look = || journal.watch_command("c", "make", Duration::from_secs(9)).unwrap().finish().unwrap();
    within("before and after a command that changes nothing", best(5, look), Duration::from_millis(600));

    let prompt = add(&session, user("x"));
    let watch = journal.watch_command("c", "make", Duration::from_secs(9)).unwrap();
    for part in fs::read_dir(&root).unwrap().map(Result::unwrap).filter(|part| part.file_name() != ".git") {
        fs::remove_dir_all(part.path()).unwrap();
    }
    let start = Instant::now();
    let changes = watch.finish().unwrap();
    println!("find out that all is gone: {:?}", start.elapsed());
    assert!(changes.files.len() > 50_000);
    let start = Instant::now();
    let plan = journal.plan_rewind(prompt, RewindScope::Both).unwrap();
    println!("plan: {:?}", start.elapsed());
    let mut took = Duration::MAX;
    let mut back = plan;
    for _ in 0..3 {
        // The round before is still being forced to the disk in the background.
        #[cfg(unix)]
        rustix::fs::sync();
        let start = Instant::now();
        let done = journal.rewind(&back, OnConflict::Stop).unwrap();
        took = took.min(start.elapsed());
        assert_eq!(done.restored.len(), changes.files.len());
        // Delete them all again, which is redo, and once more back.
        let again = journal.plan_rewind(done.event.unwrap(), RewindScope::Files).unwrap();
        let redone = journal.rewind(&again, OnConflict::Stop).unwrap();
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "only the repository");
        back = journal.plan_rewind(redone.event.unwrap(), RewindScope::Files).unwrap();
    }
    journal.rewind(&back, OnConflict::Stop).unwrap();
    let clones = std::env::var_os("BLINKCODE_TEST_CLONES").is_some();
    within("restore 50,000 files", took, Duration::from_secs(if clones { 2 } else { 6 }));
    let last = root.join("part19/pkg999/src/f49.rs");
    assert!(fs::read_to_string(last).unwrap().starts_with("999 49 "));
}

/// Beside each prompt of a long session stands what going back there takes, in a repository with 100,000 files.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn the_newest_of_1_000_prompts_are_counted_at_once() {
    let place = Place::new();
    let root = place.project.canonicalize().unwrap();
    let names: Vec<String> = (0..500).map(|n| format!("src/part{}/file{n:03}.rs", n % 20)).collect();
    let text = noise(200_000, 3);
    let content = |n: usize, round: usize| {
        let lines = (0..200).map(|line| {
            let from = (n * 7 + if line % 40 == round % 40 { round * 131 } else { line * 61 }) % 190_000;
            format!("{line} {}\n", text[from..from + 50].replace('\n', " "))
        });
        lines.collect::<String>()
    };
    for (n, name) in names.iter().enumerate() {
        fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
        fs::write(root.join(name), content(n, 0)).unwrap();
    }
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".git/index"), index_of(100_000)).unwrap();
    let session = place.start();
    let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
    let mut prompts = Vec::new();
    for round in 1..=1000 {
        prompts.push(add(&session, user("go on")));
        let some = (0..5).map(|i| (round * 5 + i) % names.len());
        let changes = some.map(|n| {
            let path = root.join(&names[n]);
            has_read(&journal, &path);
            FileChange { path, content: Some(content(n, round).into_bytes()) }
        });
        journal.apply("call", changes.collect()).unwrap();
    }
    let count = |prompts: &[u64]| {
        let skips = |_: &std::path::Path, is_ignored: bool| is_ignored;
        let mut all = journal.backwards(prompts[0], Duration::ZERO, &skips).unwrap();
        prompts.iter().rev().map(|prompt| all.since(*prompt).unwrap()).last().unwrap()
    };
    assert_eq!((count(&prompts[950..]).changed, count(&prompts).changed), (250, 500));
    within("the newest 50 prompts", best(3, || count(&prompts[950..])), Duration::from_millis(500));
    within("all 1,000 prompts", best(3, || count(&prompts)), Duration::from_secs(5));
}

/// Git's index of so many files: only their names count here.
fn index_of(count: u32) -> Vec<u8> {
    let mut index = [&b"DIRC"[..], &2u32.to_be_bytes(), &count.to_be_bytes()].concat();
    for n in 0..count {
        let name = format!("lib/pkg{:03}/module{n:06}.rs", n % 700);
        let start = index.len();
        index.extend([0; 60]);
        index.extend((name.len() as u16).to_be_bytes());
        index.extend(name.as_bytes());
        let length = index.len() - start;
        index.resize(start + (length + 8) / 8 * 8, 0);
    }
    index
}

/// STATE-027, STATE-177: 50,000 saved sessions.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn fifty_thousand_sessions_are_listed_and_searched_at_once() {
    let place = Place::new();
    let words = noise(1 << 20, 11);
    let start = Instant::now();
    // As the program writes them, but without waiting for the disk 50,000 times.
    let model = place.start();
    let line = |body: EventBody, seq: u64| {
        let event = blinkcode_protocol::Event { seq, at: 1_798_000_000_000 + seq, agent_id: None, body };
        serde_json::to_string(&event).unwrap()
    };
    let sessions = place.store.data().join("sessions");
    for project in 0..100u64 {
        let folder = sessions.join(format!("project-{project:08}"));
        fs::create_dir_all(&folder).unwrap();
        for i in 0..500u64 {
            let id = format!("s{project:03}x{i:04}");
            let mut text = format!(
                "{{\"blinkcode_session\":1,\"id\":\"{id}\",\"created_at\":{}}}\n",
                1_798_000_000_000 + i
            );
            for turn in 0..5 {
                let from =
                    ((project * 7919 + i * 104_729 + turn * 1009) % (words.len() as u64 - 700)) as usize;
                text += &line(
                    user(&format!("please fix part {i} of {}", &words[from..from + 100])),
                    turn * 2 + 1,
                );
                text.push('\n');
                text += &line(
                    assistant(&format!("The answer is common. {}", &words[from + 100..from + 700])),
                    turn * 2 + 2,
                );
                text.push('\n');
            }
            fs::write(folder.join(format!("{id}.jsonl")), text).unwrap();
        }
    }
    drop(model);
    println!("made in {:?}", start.elapsed());
    let project = blinkcode_store::ProjectId::from_folder_name("project-00000042");
    let here = ListQuery { project: Some(project.clone()), ..ListQuery::default() };
    let all = ListQuery::default();
    let fresh = || Store::open(place.store.data()).unwrap();

    // The very first list, when nothing was made yet. It must not wait for the index.
    let store = fresh();
    let begin = Instant::now();
    assert_eq!(store.list(&here).unwrap().sessions.len(), 50);
    within("first page of a project without an index", begin.elapsed(), Duration::from_millis(200));
    let begin = Instant::now();
    while store.index_state() != IndexState::Ready {
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("index made in the background in {:?}", begin.elapsed());
    let size = fs::metadata(sessions.join("index-v3.sqlite")).unwrap().len();
    println!("index: {} MB", size >> 20);

    let page = best(5, || assert_eq!(fresh().list(&here).unwrap().sessions.len(), 50));
    within("first page of a project, from a new start", page, Duration::from_millis(20));
    let page = best(5, || assert_eq!(fresh().list(&all).unwrap().sessions.len(), 50));
    within("first page of everything", page, Duration::from_millis(20));
    let rare = words[5000..5040].split(' ').nth(1).unwrap().to_owned();
    for (what, text) in [
        ("a rare word", rare.as_str()),
        ("a word in every answer", "common"),
        ("two words in every prompt", "please part"),
        ("one letter", "a"),
        ("nothing that exists", "zzzzzz"),
    ] {
        let query = SearchQuery { text: text.into(), ..SearchQuery::default() };
        println!("{} hits", store.search(&query).unwrap().len());
        within(what, best(5, || store.search(&query).unwrap()), Duration::from_millis(100));
        let query = SearchQuery { project: Some(project.clone()), ..query };
        within("  in one project", best(5, || store.search(&query).unwrap()), Duration::from_millis(100));
    }
    within(
        "nothing new since the last start",
        best(3, || fresh().refresh_index().unwrap()),
        Duration::from_secs(2),
    );

    // F-0635: the live list, while ten of them are open and write.
    let open: Vec<_> = (0..10)
        .map(|i| {
            let session = place.start();
            add(&session, user(&format!("open {i}")));
            session
        })
        .collect();
    let mut list = store.live(None);
    let first = best(1, || assert_eq!(list.look(50).unwrap().len(), 50));
    within("the first look at what is live", first, Duration::from_millis(250));
    let look = || {
        for session in &open {
            add(session, assistant("one more line"));
        }
        list.look(50).unwrap()
    };
    within("a look after ten sessions wrote", best(5, look), Duration::from_millis(50));
}

/// Other agents keep years of sessions as well.
#[test]
#[ignore = "a limit: needs an optimised build"]
fn sessions_of_other_agents_are_listed_quickly() {
    let place = Place::new();
    let codex = place.dir.path().join("codex");
    let instructions = noise(20_000, 3);
    for i in 0..5000 {
        let folder = codex.join(format!("sessions/2026/{:02}/{:02}", 1 + i % 12, 1 + i % 28));
        fs::create_dir_all(&folder).unwrap();
        let cwd = if i % 100 == 0 { place.project.clone() } else { place.dir.path().join(format!("p{i}")) };
        let meta = serde_json::json!({"id": format!("x{i}"), "cwd": cwd, "base_instructions": {"text": instructions}});
        let said = serde_json::json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": format!("prompt {i}")}]});
        let lines = [("session_meta", meta), ("response_item", said)].map(|(kind, payload)| {
            format!(
                "{}\n",
                serde_json::json!({"timestamp": "2026-12-30T10:00:00Z", "type": kind, "payload": payload})
            )
        });
        fs::write(folder.join(format!("rollout-{i}-x{i}.jsonl")), lines.concat()).unwrap();
    }
    let homes = blinkcode_store::foreign::Homes { codex: Some(codex), ..Default::default() };
    assert_eq!(homes.sessions(Some(&place.project), 50).len(), 50);
    within(
        "50 sessions of this project among 5,000",
        best(3, || homes.sessions(Some(&place.project), 50)),
        Duration::from_millis(500),
    );
    within("the newest 50 of all", best(3, || homes.sessions(None, 50)), Duration::from_millis(200));
}
