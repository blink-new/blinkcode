//! Lists, search, names, export, and cleaning up.

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{fs, path::Path, time::Duration};

use blinkcode_protocol::{EventBody, Message, Part, Role, ToolResult};
use blinkcode_store::{
    CleanRules, ExportFormat, ExportOptions, ForkPoint, IndexState, ListQuery, NewSession, SearchQuery,
    SessionId, Store, StoreError,
};
use common::*;

/// A finished session with these messages, person and model in turn.
fn talk(place: &Place, project: &Path, messages: &[&str]) -> SessionId {
    let session = place.store.create(new_in(project)).unwrap();
    add(&session, started(project));
    for (i, text) in messages.iter().enumerate() {
        add(&session, if i % 2 == 0 { user(text) } else { assistant(text) });
    }
    session.id().clone()
}

fn titles(store: &Store, query: &ListQuery) -> Vec<String> {
    store.list(query).unwrap().sessions.into_iter().map(|s| s.title).collect()
}

fn found(store: &Store, text: &str) -> Vec<String> {
    let hits = store.search(&SearchQuery { text: text.into(), ..SearchQuery::default() }).unwrap();
    hits.into_iter().map(|hit| hit.session.title).collect()
}

fn index_file(place: &Place) -> std::path::PathBuf {
    place.store.data().join("sessions/index-v3.sqlite")
}

/// A program that is killed right after a prompt has saved it, and never told the index. Another store that writes the
/// same files stands for it here.
#[test]
fn the_session_used_last_is_found_when_its_program_was_killed() {
    let place = Place::new();
    let old = talk(&place, &place.project, &["the old one"]);
    talk(&place, &place.project, &["the one before"]);
    place.store.refresh_index().unwrap();
    let project = place.store.project(&place.project).unwrap().id;
    let latest = || place.store.latest(&project).unwrap().unwrap().id;
    let killed = Store::open(place.dir.path().join("killed")).unwrap();
    let file = |store: &Store, id: &SessionId| {
        let folder = store.data().join("sessions").join(project.as_str());
        fs::create_dir_all(&folder).unwrap();
        folder.join(format!("{id}.jsonl"))
    };

    let session = killed.create(new_in(&place.project)).unwrap();
    add(&session, started(&place.project));
    add(&session, user("only this"));
    let new = session.id().clone();
    drop(session);
    fs::copy(file(&killed, &new), file(&place.store, &new)).unwrap();
    assert_eq!(latest(), new, "a new session");

    fs::copy(file(&place.store, &old), file(&killed, &old)).unwrap();
    let session = killed.resume(&old).unwrap();
    add(&session, user("go on"));
    drop(session);
    for damage in ["none", "missing", "cut off"] {
        // A data folder that no program has open, or Windows wouldn't let go of its index.
        let data = place.dir.path().join(damage);
        let store = Store::open(&data).unwrap();
        for entry in fs::read_dir(file(&place.store, &old).parent().unwrap()).unwrap() {
            let entry = entry.unwrap();
            if entry.path().extension().is_some_and(|ending| ending == "jsonl") {
                fs::copy(entry.path(), file(&store, &old).with_file_name(entry.file_name())).unwrap();
            }
        }
        store.refresh_index().unwrap();
        assert_eq!(store.latest(&project).unwrap().unwrap().id, new, "before it went on");
        drop(store);
        let index = data.join("sessions").join(index_file(&place).file_name().unwrap());
        match damage {
            "missing" => fs::remove_file(&index).unwrap(),
            "cut off" => fs::File::options().write(true).open(&index).unwrap().set_len(5_000).unwrap(),
            _ => {}
        }
        // As the next start of the program finds it.
        let store = Store::open(&data).unwrap();
        fs::copy(file(&killed, &old), file(&store, &old)).unwrap();
        // Without its index the files' times decide. A disk's clock goes in steps, and all copies were made within one.
        let written = fs::File::options().append(true).open(file(&store, &old)).unwrap();
        written.set_modified(std::time::SystemTime::now() + Duration::from_secs(1)).unwrap();
        drop(written);
        assert_eq!(
            store.latest(&project).unwrap().unwrap().id,
            old,
            "an old one that went on, index: {damage}"
        );
        store.refresh_index().unwrap();
        wait_until_ready(&store);
    }
}

/// Windows lets go of the lock of a program that was killed only some time after its end. Until then it looks like one
/// that is open, and its first prompt isn't in the index.
#[test]
fn the_first_prompt_of_a_killed_program_is_listed_while_its_lock_is_held() {
    let place = Place::new();
    talk(&place, &place.project, &["the one before"]);
    let session = place.start();
    let id = session.id().clone();
    place.store.refresh_index().unwrap();
    assert_eq!(titles(&place.store, &ListQuery::default()), ["the one before"]);

    // Another store writes the prompt, so this one's index hears nothing of it.
    let file = sessions_folder(place.store.data()).join(format!("{id}.jsonl"));
    let killed = Store::open(place.dir.path().join("killed")).unwrap();
    let project = killed.project(&place.project).unwrap().id;
    let copy = killed.data().join("sessions").join(project.as_str()).join(file.file_name().unwrap());
    fs::create_dir_all(copy.parent().unwrap()).unwrap();
    fs::copy(&file, &copy).unwrap();
    add(&killed.resume(&id).unwrap(), user("only this"));
    fs::copy(&copy, &file).unwrap();

    assert!(place.store.is_open(&id));
    let query = ListQuery { project: Some(project), ..ListQuery::default() };
    assert_eq!(titles(&place.store, &query), ["only this", "the one before"]);
}

/// Half a line at the end is what a kill leaves, and a file that is shorter than it was is read anew.
#[test]
fn a_file_that_was_cut_is_listed_as_it_is() {
    let place = Place::new();
    let id = talk(&place, &place.project, &["one", "answer", "two", "answer", "three"]);
    place.store.refresh_index().unwrap();
    let project = place.store.project(&place.project).unwrap().id;
    let prompts = || place.store.latest(&project).unwrap().unwrap().prompts;
    assert_eq!(prompts(), 3);
    let file = sessions_folder(place.store.data()).join(format!("{id}.jsonl"));
    let whole = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{whole}{{\"seq\":9,\"at\":1")).unwrap();
    assert_eq!(prompts(), 3);
    let last = whole.trim_end().rfind('\n').unwrap() + 1;
    for left in [&whole[..last], &whole[..last + 20]] {
        fs::write(&file, left).unwrap();
        assert_eq!(prompts(), 2);
    }
}

/// Another window of the same folder finds what was said here a moment ago, and never the session before it.
#[test]
fn the_session_of_another_window_is_the_last_one_at_once() {
    let place = Place::new();
    talk(&place, &place.project, &["the one before"]);
    place.store.refresh_index().unwrap();
    let project = place.store.project(&place.project).unwrap().id;
    let other = Store::open(place.store.data()).unwrap();
    let mut open = Vec::new();
    for _ in 0..2 {
        let session = place.start();
        add(&session, user("and now this"));
        assert_eq!(other.latest(&project).unwrap().unwrap().id, *session.id());
        let here =
            SearchQuery { text: "now this".into(), project: Some(project.clone()), ..SearchQuery::default() };
        assert_eq!(other.search(&here).unwrap()[0].session.id, *session.id());
        open.push(session);
    }
}

/// CC-732, CX-198, AG-032, STATE-002, STATE-031, STATE-043.
#[test]
fn sessions_are_listed_newest_first_and_found_by_text() {
    let place = Place::new();
    let other = place.dir.path().join("other");
    fs::create_dir(&other).unwrap();
    talk(&place, &place.project, &["fix the login bug", "Done: the session cookie was wrong."]);
    let second = talk(&place, &other, &["add a Größe field\nplease", "数据库迁移完成了"]);
    talk(&place, &place.project, &["bug", "which one? snake_case_name"]);
    talk(&place, &place.project, &[]);
    // From the files, and then from the index: the same.
    for refreshed in [false, true] {
        if refreshed {
            place.store.refresh_index().unwrap();
            assert_eq!(place.store.index_state(), IndexState::Ready);
        }
        assert_eq!(
            titles(&place.store, &ListQuery::default()),
            ["bug", "add a Größe field please", "fix the login bug"]
        );
        let project = place.store.project(&place.project).unwrap().id;
        let here = ListQuery { project: Some(project.clone()), ..ListQuery::default() };
        assert_eq!(titles(&place.store, &here), ["bug", "fix the login bug"]);
        assert_eq!(place.store.latest(&project).unwrap().unwrap().title, "bug");
        let part = ListQuery { title: Some("LOGIN".into()), ..ListQuery::default() };
        assert_eq!(titles(&place.store, &part), ["fix the login bug"]);
        // Page by page.
        let mut query = ListQuery { limit: 1, ..ListQuery::default() };
        let mut all = Vec::new();
        loop {
            let page = place.store.list(&query).unwrap();
            all.extend(page.sessions.into_iter().map(|s| s.title));
            query.after = page.next;
            if query.after.is_none() {
                break;
            }
        }
        assert_eq!(all.len(), 3, "{all:?}");
    }
    let store = &place.store;
    assert_eq!(found(store, "bug"), ["bug", "fix the login bug"]);
    assert_eq!(found(store, "cookie sess"), ["fix the login bug"], "words in any order, the last unfinished");
    assert_eq!(found(store, "grosse"), Vec::<String>::new());
    assert_eq!(found(store, "grö"), ["add a Größe field please"]);
    assert_eq!(found(store, "迁移"), ["add a Größe field please"]);
    assert_eq!(found(store, "snake_case"), ["bug"]);
    assert_eq!(found(store, "--"), Vec::<String>::new());
    let hit = &store.search(&SearchQuery { text: "WRONG".into(), ..SearchQuery::default() }).unwrap()[0];
    assert_eq!((hit.seq, hit.snippet.as_str()), (Some(3), "Done: the session cookie was wrong."));
    assert_eq!(&hit.snippet[hit.matches[0].clone()], "wrong");
    let there = store.project(&other).unwrap().id;
    let query = SearchQuery { text: "a".into(), project: Some(there), ..SearchQuery::default() };
    assert_eq!(store.search(&query).unwrap()[0].session.id, second);
}

/// CC-734, CC-752, CX-024, STATE-029, STATE-034, STATE-204.
#[test]
fn names_tags_archive_and_delete_show_at_once() {
    let place = Place::new();
    let id = talk(&place, &place.project, &["my password is hunter2", "noted"]);
    talk(&place, &place.project, &["other"]);
    place.store.refresh_index().unwrap();
    let store = &place.store;
    store.rename(&id, "Secrets\u{1b}[2J\nof mine").unwrap();
    store.set_tags(&id, &["Work".into()]).unwrap();
    assert_eq!(titles(store, &ListQuery::default()), ["other", "Secrets[2J of mine"]);
    assert_eq!(found(store, "secrets"), ["Secrets[2J of mine"]);
    let tagged = ListQuery { tag: Some("Work".into()), ..ListQuery::default() };
    assert_eq!(titles(store, &tagged).len(), 1);
    store.set_archived(&id, true).unwrap();
    assert_eq!(titles(store, &ListQuery::default()), ["other"]);
    assert_eq!(titles(store, &ListQuery { archived: true, ..ListQuery::default() }).len(), 1);
    store.set_archived(&id, false).unwrap();

    store.delete(&id).unwrap();
    assert_eq!(titles(store, &ListQuery::default()), ["other"]);
    assert!(found(store, "hunter2").is_empty() && found(store, "secrets").is_empty());
    assert_eq!(titles(store, &ListQuery { deleted: true, ..ListQuery::default() }).len(), 1);
    store.undelete(&id).unwrap();
    assert_eq!(found(store, "hunter2").len(), 1);
    store.rename(&id, " ").unwrap();
    assert_eq!(titles(store, &ListQuery::default())[1], "my password is hunter2");
    store.erase(&id).unwrap();
    assert!(found(store, "hunter2").is_empty());
    // Not even in the bytes of the index, once SQLite has put its log into the file.
    let db = rusqlite::Connection::open(index_file(&place)).unwrap();
    let _ = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    for ending in ["sqlite", "sqlite-wal"] {
        let raw = fs::read(index_file(&place).with_extension(ending)).unwrap_or_default();
        assert!(memchr::memmem::find(&raw, b"hunter2").is_none(), "{ending}");
    }
}

/// SQLite empties its log when the last window closes. What is gone doesn't wait for that, because another one may stay
/// open for days, or be killed.
#[test]
fn nothing_of_a_session_that_is_gone_stays_beside_the_list() {
    let place = Place::new();
    talk(&place, &place.project, &["first question"]);
    place.store.refresh_index().unwrap();
    let other = Store::open(place.store.data()).unwrap();
    assert_eq!(titles(&other, &ListQuery::default()), ["first question"]);
    let is_kept = |words: &str| {
        let all = ["sqlite", "sqlite-wal"].map(|ending| index_file(&place).with_extension(ending));
        all.iter()
            .any(|path| memchr::memmem::find(&fs::read(path).unwrap_or_default(), words.as_bytes()).is_some())
    };

    let erased = talk(&place, &place.project, &["the walnut secret"]);
    place.store.refresh_index().unwrap();
    assert!(is_kept("walnut"));
    place.store.erase(&erased).unwrap();
    assert!(!is_kept("walnut"), "erased");

    let session = place.store.create(new_in(&place.project)).unwrap();
    add(&session, started(&place.project));
    add(&session, user("the hazelnut secret"));
    place.store.refresh_index().unwrap();
    assert!(is_kept("hazelnut"));
    session.discard().unwrap();
    assert!(!is_kept("hazelnut"), "nobody wanted it");

    let removed = talk(&place, &place.project, &["the chestnut secret"]);
    place.store.refresh_index().unwrap();
    assert!(is_kept("chestnut"));
    let project = place.store.project(&place.project).unwrap().id;
    let folder = place.store.data().join("sessions").join(project.as_str());
    fs::remove_file(folder.join(format!("{removed}.jsonl"))).unwrap();
    place.store.refresh_index().unwrap();
    assert!(!is_kept("chestnut"), "its file was removed by hand");
    assert_eq!(titles(&other, &ListQuery::default()), ["first question"]);
}

/// Who finds another one at it leaves it alone, and the next list tries again. So a list is asked for until then, as a
/// window does.
fn wait_until_ready(store: &Store) {
    let start = std::time::Instant::now();
    while store.index_state() != IndexState::Ready {
        store.list(&ListQuery::default()).unwrap();
        assert!(start.elapsed() < Duration::from_secs(60), "{:?}", store.index_state());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Another program holds the lock of the one who builds the index, and then is gone without having built it. Nobody gets
/// stuck by that: lists have everything all the time, a search waits and then does the work itself, and so does the
/// next list.
#[test]
fn whoever_finds_the_builder_busy_is_not_stuck() {
    for by_search in [true, false] {
        let place = Place::new();
        talk(&place, &place.project, &["first marzipan"]);
        talk(&place, &place.project, &["second marzipan"]);
        let data = place.dir.path().join("another");
        let folder = sessions_folder(place.store.data());
        let copy = data.join("sessions").join(folder.file_name().unwrap());
        fs::create_dir_all(&copy).unwrap();
        for entry in fs::read_dir(&folder).unwrap().map(Result::unwrap) {
            fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
        }
        let builder = fs::File::create(data.join("sessions/index.lock")).unwrap();
        builder.lock().unwrap();

        let store = Store::open(&data).unwrap();
        store.refresh_index().unwrap();
        assert!(matches!(store.index_state(), IndexState::Building { .. }), "{:?}", store.index_state());
        assert_eq!(titles(&store, &ListQuery::default()).len(), 2);
        if by_search {
            std::thread::scope(|scope| {
                let search = scope.spawn(|| found(&store, "marzipan"));
                assert_eq!(titles(&store, &ListQuery::default()).len(), 2);
                assert!(!search.is_finished(), "it answered before everything was read");
                builder.unlock().unwrap();
                assert_eq!(search.join().unwrap().len(), 2);
            });
        } else {
            builder.unlock().unwrap();
            let start = std::time::Instant::now();
            while store.index_state() != IndexState::Ready {
                assert_eq!(titles(&store, &ListQuery::default()).len(), 2);
                assert!(start.elapsed() < Duration::from_secs(60), "no list began it again");
                std::thread::yield_now();
            }
        }
        assert_eq!(store.index_state(), IndexState::Ready);
        assert_eq!(found(&store, "marzipan").len(), 2);
    }
}

/// F-0495: "nothing" is never said before everything was read, whoever reads it.
#[test]
fn the_first_search_of_all_finds_what_is_there() {
    let place = Place::new();
    for _ in 0..300 {
        talk(&place, &place.project, &["the marzipan question"]);
    }
    for ending in ["sqlite", "sqlite-wal", "sqlite-shm"] {
        let _ = fs::remove_file(index_file(&place).with_extension(ending));
    }
    let at_once = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                // As four programs, which know nothing of each other.
                let store = Store::open(place.store.data()).unwrap();
                at_once.wait();
                let query = SearchQuery { text: "marzipan".into(), limit: 1000, ..SearchQuery::default() };
                assert_eq!(store.search(&query).unwrap().len(), 300);
            });
        }
    });
}

/// Work of the person's own is kept from the first command on, by its name, until a prompt says more.
#[test]
fn a_session_of_commands_alone_is_listed() {
    let place = Place::new();
    let session = place.store.create(new_in(&place.project)).unwrap();
    add(&session, started(&place.project));
    let own = |command: &str| EventBody::OwnStarted { id: command.into(), command: command.into() };
    add(&session, own("ls -la\npwd"));
    add(&session, own("make"));
    let listed = |title: &str, prompts: u64| {
        let sessions = place.store.list(&ListQuery::default()).unwrap().sessions;
        assert_eq!(sessions.len(), 1);
        assert_eq!((sessions[0].title.as_str(), sessions[0].prompts), (title, prompts));
    };
    listed("! ls -la pwd", 0);
    place.store.refresh_index().unwrap();
    listed("! ls -la pwd", 0);
    assert_eq!(found(&place.store, "make"), ["! ls -la pwd"]);
    let project = place.store.project(&place.project).unwrap().id;
    assert_eq!(place.store.latest(&project).unwrap().unwrap().id, *session.id());

    add(&session, user("why does it fail?"));
    add(&session, user("and now?"));
    place.store.refresh_index().unwrap();
    listed("why does it fail?", 2);
}

/// What an earlier version made from the session files is made once more: it left out a session of commands
/// alone. Nothing of it stays, because it holds what was said.
#[test]
fn what_an_earlier_version_made_is_made_again() {
    let mut place = Place::new();
    let session = place.store.create(new_in(&place.project)).unwrap();
    add(&session, started(&place.project));
    let id = session.id().clone();
    add(&session, EventBody::OwnStarted { id: "a".into(), command: "make".into() });
    drop(session);
    place.store.refresh_index().unwrap();
    // Closes the list: Windows removes no file that is open.
    place.store = Store::open(place.store.data()).unwrap();
    let folder = sessions_folder(place.store.data());
    // As 0.1.2 left both: the event is of no kind that counts, and the list doesn't have the session.
    let offsets = folder.join(format!("{id}.idx"));
    let mut bytes = fs::read(&offsets).unwrap();
    bytes[7] = 2;
    let last = bytes.len() - 24;
    bytes[last + 20] = 0;
    fs::write(&offsets, &bytes).unwrap();
    let earlier = || {
        let all = fs::read_dir(place.store.data().join("sessions")).unwrap().flatten();
        all.filter(|entry| entry.file_name().to_string_lossy().starts_with("index-v1")).count()
    };
    let leave_earlier = |age: Duration| {
        for ending in ["sqlite", "sqlite-wal", "1.sqlite"] {
            let path = index_file(&place).with_file_name(format!("index-v1.{ending}"));
            fs::write(&path, "what was said").unwrap();
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(std::time::SystemTime::now() - age).unwrap();
        }
    };
    leave_earlier(Duration::ZERO);
    fs::remove_file(index_file(&place)).unwrap();

    let store = Store::open(place.store.data()).unwrap();
    store.refresh_index().unwrap();
    assert_eq!(titles(&store, &ListQuery::default()), ["! make"]);
    assert_eq!(earlier(), 3, "a window of that version may still be open");
    leave_earlier(Duration::from_secs(2 * 24 * 60 * 60));
    store.refresh_index().unwrap();
    assert_eq!(earlier(), 0);
    leave_earlier(Duration::ZERO);
    let gone = talk(&place, &place.project, &["erase me"]);
    store.erase(&gone).unwrap();
    assert_eq!(earlier(), 0, "nor does an erased session live on there");
    drop(store.resume(&id).unwrap());
    assert_eq!(fs::read(&offsets).unwrap()[7], 3, "whoever goes on writes it anew");
}

/// A damaged list that another window had open couldn't go when it was put aside. It goes later, and is never read.
#[test]
fn what_was_put_aside_goes_later() {
    let mut place = Place::new();
    talk(&place, &place.project, &["first question"]);
    let gone = talk(&place, &place.project, &["erase me"]);
    // That window is closed: Windows removes no file that is open.
    place.store = Store::open(place.store.data()).unwrap();
    let numbered = |n: usize| index_file(&place).with_extension(format!("{n}.sqlite"));
    let leave = || {
        for path in [index_file(&place), numbered(1)] {
            fs::write(path, "what was said").unwrap();
        }
    };
    let is_gone = || !index_file(&place).exists() && fs::read(numbered(1)).unwrap().is_empty();
    leave();
    fs::write(numbered(2), "").unwrap();
    let store = Store::open(place.store.data()).unwrap();
    store.refresh_index().unwrap();
    assert!(is_gone());
    leave();
    store.erase(&gone).unwrap();
    assert!(is_gone());
    assert_eq!(found(&store, "question"), ["first question"]);
    assert!(numbered(2).exists() && !numbered(3).exists());
}

/// A version reads only what it wrote itself. One that knows more kinds of events was here, and is perhaps
/// still open: this one lists the session whole, from its file, and leaves the other's list alone.
#[test]
fn what_a_later_version_made_is_not_read() {
    let place = Place::new();
    let id = talk(&place, &place.project, &["first question", "an answer", "second question"]);
    let offsets = sessions_folder(place.store.data()).join(format!("{id}.idx"));
    let mut bytes = fs::read(&offsets).unwrap();
    bytes[7] += 1;
    let entries = bytes.len() / 24 - 1;
    (0..entries).for_each(|entry| bytes[24 + entry * 24 + 20] = 200);
    fs::write(&offsets, &bytes).unwrap();
    let theirs = index_file(&place).with_file_name("index-v4.sqlite");
    fs::write(&theirs, "of a later version").unwrap();
    for refreshed in [false, true] {
        if refreshed {
            place.store.refresh_index().unwrap();
        }
        let sessions = place.store.list(&ListQuery::default()).unwrap().sessions;
        assert_eq!((sessions[0].title.as_str(), sessions[0].prompts), ("first question", 2));
    }
    assert_eq!(place.store.read(&id).unwrap().prompts().unwrap().len(), 2);
    assert_eq!(fs::read(&theirs).unwrap(), b"of a later version");
}

/// What a step back took away isn't counted, and doesn't name the session. A return brings it back.
#[test]
fn prompts_that_were_taken_back_are_not_counted() {
    let place = Place::new();
    let session = place.store.create(new_in(&place.project)).unwrap();
    add(&session, started(&place.project));
    let listed = |refreshed: bool| {
        if refreshed {
            place.store.refresh_index().unwrap();
        }
        let one = place.store.list(&ListQuery::default()).unwrap().sessions.remove(0);
        (one.title, one.prompts)
    };
    let rewound =
        |to_event: u64| EventBody::Rewound { to_event, files: Vec::new(), conversation: true, count: None };
    let first = add(&session, user("a wrong start"));
    add(&session, assistant("well"));
    add(&session, user("and more of it"));
    assert_eq!(listed(true), ("a wrong start".into(), 2));
    let undo = add(&session, rewound(first));
    for refreshed in [false, true] {
        assert_eq!(
            listed(refreshed).1,
            if refreshed { 0 } else { 2 },
            "the list knows it with the next look"
        );
    }
    assert_eq!(listed(true).0, "a wrong start", "it can still be found");
    add(&session, user("the right start"));
    assert_eq!(listed(true), ("the right start".into(), 1));
    add(&session, rewound(undo));
    assert_eq!(listed(true), ("a wrong start".into(), 2));
}

/// A copy says that it is one, and each has a name of its own.
#[test]
fn copies_have_names_of_their_own() {
    let place = Place::new();
    let id = talk(&place, &place.project, &["fix the login"]);
    let copy = |of: &SessionId| {
        let title = place.store.name_of_copy(of).unwrap();
        let new = NewSession { title: Some(title.clone()), ..new_in(&place.project) };
        (place.store.fork(of, ForkPoint::End, new).unwrap().id().clone(), title)
    };
    let (first, name) = copy(&id);
    assert_eq!(name, "fix the login (fork)");
    assert_eq!(copy(&first).1, "fix the login (fork 2)");
    assert_eq!(copy(&id).1, "fix the login (fork 3)");
    let long = talk(&place, &place.project, &[&"a long story ".repeat(20)]);
    let name = copy(&long).1;
    assert!(name.ends_with("… (fork)") && name.chars().count() < 80, "{name}");
}

/// STATE-002, STATE-033, STATE-168, STATE-169: the files are the truth.
#[test]
fn an_index_that_is_behind_catches_up() {
    let place = Place::new();
    let first = talk(&place, &place.project, &["first question"]);
    let gone = talk(&place, &place.project, &["gone question"]);
    place.store.refresh_index().unwrap();
    // Behind the back of the index: one less, one more.
    let folder = sessions_folder(place.store.data());
    fs::remove_file(folder.join(format!("{gone}.jsonl"))).unwrap();
    let text = fs::read_to_string(folder.join(format!("{first}.jsonl"))).unwrap();
    fs::write(folder.join("copy.jsonl"), text.replace(first.as_str(), "copy")).unwrap();
    place.store.refresh_index().unwrap();
    assert_eq!(found(&place.store, "question").len(), 2);
}

fn sessions_folder(data: &Path) -> std::path::PathBuf {
    // `.open` is beside it, with what is open now.
    let is_project = |path: &std::path::PathBuf| path.is_dir() && !path.ends_with(".open");
    fs::read_dir(data.join("sessions")).unwrap().map(|e| e.unwrap().path()).find(is_project).unwrap()
}

/// STATE-002: whatever happens to the index, the list is complete at once and the search soon.
#[test]
fn a_missing_or_damaged_index_is_made_again() {
    let made = Place::new();
    talk(&made, &made.project, &["first question"]);
    talk(&made, &made.project, &["second question"]);
    let folder = sessions_folder(made.store.data());
    for damage in ["missing", "table", "empty", "not a database", "half", "twice"] {
        // A data folder that no program has open, as after a restart.
        let place = Place::new();
        let to = place.store.data().join("sessions").join(folder.file_name().unwrap());
        fs::create_dir_all(&to).unwrap();
        for entry in fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
        {
            let store = Store::open(place.store.data()).unwrap();
            store.refresh_index().unwrap();
            assert_eq!(found(&store, "question").len(), 2);
        }
        let path = index_file(&place);
        let rounds = if damage == "twice" { 2 } else { 1 };
        for _ in 0..rounds {
            // The one in use is the one with the highest number.
            let last = (1..9).map(|n| path.with_extension(format!("{n}.sqlite"))).rfind(|p| p.exists());
            let path = last.unwrap_or(path.clone());
            match damage {
                "missing" => fs::remove_file(&path).unwrap(),
                "table" => {
                    let db = rusqlite::Connection::open(&path).unwrap();
                    db.execute_batch("DROP TABLE sessions").unwrap();
                }
                "empty" => fs::write(&path, "").unwrap(),
                "half" => {
                    let half = fs::metadata(&path).unwrap().len() / 2;
                    fs::File::options().write(true).open(&path).unwrap().set_len(half).unwrap();
                }
                _ => fs::write(&path, "not a database ".repeat(1000)).unwrap(),
            }
            let store = Store::open(place.store.data()).unwrap();
            assert_eq!(titles(&store, &ListQuery::default()).len(), 2, "complete at once after {damage:?}");
            store.refresh_index().unwrap();
            wait_until_ready(&store);
            assert_eq!(found(&store, "question").len(), 2, "after {damage:?}");
        }
    }
}

/// STATE-028, STATE-143: one bad session hides no other, and strangers are not sessions.
#[test]
fn a_damaged_session_is_marked_and_the_others_are_fine() {
    let place = Place::new();
    let bad = talk(&place, &place.project, &["bad", "x"]);
    talk(&place, &place.project, &["good"]);
    let folder = sessions_folder(place.store.data());
    let path = folder.join(format!("{bad}.jsonl"));
    fs::copy(&path, folder.join(format!("{bad} (conflicted copy).jsonl"))).unwrap();
    fs::create_dir(folder.join("folder.jsonl")).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replacen("\"seq\":2", "\"seq\":\"two\"", 1)).unwrap();
    fs::write(folder.join("nonsense.jsonl"), "x\ny\n").unwrap();
    for refreshed in [false, true] {
        if refreshed {
            place.store.refresh_index().unwrap();
        }
        let mut all = place.store.list(&ListQuery::default()).unwrap().sessions;
        all.sort_by(|a, b| a.title.cmp(&b.title));
        let seen: Vec<_> = all.iter().map(|s| (s.title.as_str(), s.damaged)).collect();
        // The prompt of the first is lost, so from its file alone it has nothing to be listed
        // by. The index saw it when it was whole.
        let from_file = [("(can't be read)", true), ("good", false)];
        let from_index = [("(can't be read)", true), ("bad", true), ("good", false)];
        // The first list has the index made beside it, which can be there already.
        let is_right = seen == from_index || !refreshed && seen == from_file;
        assert!(is_right, "{refreshed}: {seen:?}");
    }
}

/// The system doesn't let us read a file, or the folder of the sessions, for a while. They are named in the list all the
/// time, and are what they were as soon as they can be read again. A project never passes for a new one meanwhile.
#[cfg(unix)]
#[test]
fn what_cannot_be_read_now_is_named_and_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    for is_indexed in [false, true] {
        let place = Place::new();
        let one = talk(&place, &place.project, &["the first"]);
        talk(&place, &place.project, &["the second"]);
        let project = place.store.project(&place.project).unwrap().id;
        let folder = sessions_folder(place.store.data());
        let list = |store: &Store| {
            let mut all =
                titles(store, &ListQuery { project: Some(project.clone()), ..ListQuery::default() });
            all.sort();
            all
        };
        let file = folder.join(format!("{one}.jsonl"));
        let may = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        if is_indexed {
            fs::remove_file(index_file(&place)).ok();
        }
        // As another program, which knows nothing of it yet.
        let store = Store::open(place.store.data()).unwrap();
        may(&file, 0o000);
        assert!(fs::File::open(&file).is_err(), "whoever runs this may read everything");
        if is_indexed {
            store.refresh_index().unwrap();
            wait_until_ready(&store);
        }
        let seen = list(&store);
        assert!(seen.contains(&"the second".into()) && seen.len() == 2, "{is_indexed}: {seen:?}");
        may(&file, 0o600);
        assert_eq!(list(&store), ["the first", "the second"], "{is_indexed}");
        store.refresh_index().unwrap();
        wait_until_ready(&store);
        assert_eq!(list(&store), ["the first", "the second"], "{is_indexed}");

        may(&folder.join("project.json"), 0o000);
        assert!(store.project(&place.project).is_err(), "it passed for a new one");
        may(&folder.join("project.json"), 0o600);
        assert_eq!(store.project(&place.project).unwrap().id, project);

        // Its names can be seen, and nothing else.
        let fresh = Store::open(place.dir.path().join("fresh")).unwrap();
        let copy = fresh.data().join("sessions").join(project.as_str());
        fs::create_dir_all(&copy).unwrap();
        for entry in fs::read_dir(&folder).unwrap().map(Result::unwrap) {
            fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
        }
        may(&copy, 0o600);
        assert_eq!(list(&fresh), ["(can't be read)", "(can't be read)"], "{is_indexed}");
        may(&copy, 0o700);
        assert_eq!(list(&fresh), ["the first", "the second"], "{is_indexed}");
    }
}

/// A folder that can't be read for a while has no fewer sessions. Nobody says that there are none, nobody goes on with an
/// earlier one, and the index forgets nothing.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_is_not_an_empty_one() {
    use std::os::unix::fs::PermissionsExt;
    for is_indexed in [false, true] {
        let place = Place::new();
        talk(&place, &place.project, &["the first"]);
        let last = talk(&place, &place.project, &["the second"]);
        let other = place.dir.path().join("other");
        fs::create_dir(&other).unwrap();
        talk(&place, &other, &["elsewhere"]);
        let project = place.store.project(&place.project).unwrap().id;
        let folder = place.store.data().join("sessions").join(project.as_str());
        let may = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        fs::remove_file(index_file(&place)).ok();
        let store = Store::open(place.store.data()).unwrap();
        if is_indexed {
            store.refresh_index().unwrap();
            wait_until_ready(&store);
        }
        let query = ListQuery { project: Some(project.clone()), ..ListQuery::default() };
        may(&folder, 0o000);
        assert!(fs::read_dir(&folder).is_err(), "whoever runs this may read everything");
        assert!(store.project(&place.project).is_err(), "{is_indexed}");
        assert!(store.list(&query).is_err(), "{is_indexed}");
        assert!(store.latest(&project).is_err(), "{is_indexed}");
        // The others are there, and a list of all says when some are missing.
        store.refresh_index().unwrap();
        let all = store.list(&ListQuery::default()).unwrap();
        assert!(all.sessions.iter().any(|one| one.title == "elsewhere"), "{is_indexed}: {all:?}");
        if is_indexed {
            assert_eq!(all.sessions.len(), 3, "what was known stays: {all:?}");
        }
        may(&folder, 0o700);
        let page = store.list(&query).unwrap();
        assert!(page.is_whole, "{is_indexed}");
        assert_eq!(titles(&store, &query), ["the second", "the first"], "{is_indexed}");

        // Only the last one is closed. It is the last one all the same.
        let file = folder.join(format!("{last}.jsonl"));
        let fresh = Store::open(place.dir.path().join("fresh")).unwrap();
        let copy = fresh.data().join("sessions").join(project.as_str());
        fs::create_dir_all(&copy).unwrap();
        for entry in fs::read_dir(&folder).unwrap().map(Result::unwrap) {
            if entry.path() != file {
                fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        let copy = copy.join(file.file_name().unwrap());
        fs::copy(&file, &copy).unwrap();
        may(&copy, 0o000);
        if is_indexed {
            fresh.refresh_index().unwrap();
            wait_until_ready(&fresh);
        }
        let latest = fresh.latest(&project).unwrap().unwrap();
        assert!(latest.id == last && latest.is_unread(), "{is_indexed}: {latest:?}");
        assert!(!fresh.list(&query).unwrap().is_whole, "{is_indexed}");
        may(&copy, 0o600);
        let latest = fresh.latest(&project).unwrap().unwrap();
        assert!(latest.id == last && !latest.is_unread(), "{is_indexed}: {latest:?}");
        assert!(fresh.list(&query).unwrap().is_whole, "{is_indexed}");
    }
}

/// An empty file is no session, and nobody waits for it.
#[test]
fn a_list_with_an_empty_file_is_whole() {
    let place = Place::new();
    let one = talk(&place, &place.project, &["the first"]);
    let project = place.store.project(&place.project).unwrap().id;
    let (id, last) = one.as_str().split_at(one.as_str().len() - 1);
    let empty = format!("{id}{}.jsonl", if last == "x" { "y" } else { "x" });
    fs::write(place.store.data().join("sessions").join(project.as_str()).join(empty), "").unwrap();
    let query = ListQuery { project: Some(project), ..ListQuery::default() };
    for _ in 0..2 {
        assert!(place.store.list(&query).unwrap().is_whole);
        place.store.refresh_index().unwrap();
        wait_until_ready(&place.store);
    }
}

/// Another program has the file for itself. When that is over in a moment, nobody notices.
#[cfg(windows)]
#[test]
fn a_file_that_another_program_has_for_itself_is_named() {
    use std::os::windows::fs::OpenOptionsExt;
    let place = Place::new();
    let one = talk(&place, &place.project, &["the first"]);
    let project = Some(place.store.project(&place.project).unwrap().id);
    let file = sessions_folder(place.store.data()).join(format!("{one}.jsonl"));
    let data = place.dir.path().join("another");
    let copy = data.join("sessions").join(project.as_ref().unwrap().as_str());
    fs::create_dir_all(&copy).unwrap();
    let copy = copy.join(file.file_name().unwrap());
    fs::copy(&file, &copy).unwrap();
    let alone = || fs::File::options().read(true).share_mode(0).open(&copy).unwrap();
    let query = ListQuery { project, ..ListQuery::default() };
    let store = Store::open(&data).unwrap();
    let held = alone();
    assert_eq!(titles(&store, &query), ["(can't be read)"]);
    drop(held);
    assert_eq!(titles(&store, &query), ["the first"]);
}

/// STATE-043: a clock that was set back does not put new sessions behind old ones.
#[test]
fn a_new_session_is_first_whatever_the_clock_says() {
    let place = Place::new();
    let old = talk(&place, &place.project, &["from the future"]);
    let folder = sessions_folder(place.store.data());
    let path = folder.join(format!("{old}.jsonl"));
    let text = fs::read_to_string(&path).unwrap();
    let at =
        text.lines().nth(2).unwrap().split("\"at\":").nth(1).unwrap().split(',').next().unwrap().to_owned();
    fs::write(&path, text.replace(&format!("\"at\":{at}"), "\"at\":4102444800000")).unwrap();
    place.store.refresh_index().unwrap();
    fs::remove_file(folder.join(format!("{old}.idx"))).unwrap();
    talk(&place, &place.project, &["new"]);
    assert_eq!(titles(&place.store, &ListQuery::default()), ["new", "from the future"]);
}

/// The marks around a paste are for whoever judges a call. In a title and an export they aren't seen.
#[test]
fn a_paste_is_shown_without_its_marks() {
    let place = Place::new();
    let session = place.start();
    let parts =
        vec![Part::brought("error: no such file\nin src"), Part::Text { text: "why is that?".into() }];
    add(&session, EventBody::MessageAdded { message: Message { role: Role::User, parts } });
    let id = session.id().clone();
    drop(session);
    let title = titles(&place.store, &ListQuery::default()).remove(0);
    assert!(title.starts_with("error: no such file") && !title.contains("pasted"), "{title}");
    let mut out = Vec::new();
    place.store.export(&id, &ExportOptions::default(), &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("in src") && out.contains("why is that?") && !out.contains("pasted>"), "{out}");
}

/// What the program puts beside a prompt is no prompt, no title, not found and not exported.
#[test]
fn only_the_persons_own_words_count() {
    let place = Place::new();
    let session = place.start();
    let say = |parts: &[&str]| {
        let parts = parts.iter().map(|text| Part::Text { text: (*text).into() }).collect();
        add(&session, EventBody::MessageAdded { message: Message { role: Role::User, parts } })
    };
    say(&["<environment>\nWorking folder: /secretfolder\n</environment>"]);
    let asked = say(&["<environment>\nDate: today\n</environment>", "make it faster"]);
    add(&session, assistant("done"));
    let id = session.id().clone();
    let prompts = session.reader().unwrap().prompts().unwrap();
    assert_eq!(
        prompts.iter().map(|p| (p.seq, p.text.as_str())).collect::<Vec<_>>(),
        [(asked, "make it faster")]
    );
    drop(session);
    for refreshed in [false, true] {
        if refreshed {
            place.store.refresh_index().unwrap();
        }
        assert_eq!(titles(&place.store, &ListQuery::default()), ["make it faster"]);
    }
    assert!(found(&place.store, "secretfolder").is_empty() && found(&place.store, "today").is_empty());
    assert_eq!(found(&place.store, "faster").len(), 1);
    let mut out = Vec::new();
    place.store.export(&id, &ExportOptions::default(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("make it faster") && !text.contains("environment"), "{text}");
    assert_eq!(text.matches("## You").count(), 1);
}

/// CC-006, CC-059, CX-022.
#[test]
fn a_session_is_found_by_id_name_or_file() {
    let place = Place::new();
    let one = talk(&place, &place.project, &["one"]);
    let two = talk(&place, &place.project, &["two"]);
    let store = &place.store;
    store.refresh_index().unwrap();
    store.rename(&one, "Login work").unwrap();
    assert_eq!(store.find(one.as_str(), None).unwrap(), one);
    assert_eq!(store.find(&two.as_str()[..25], None).unwrap(), two);
    assert_eq!(store.find("login WORK", None).unwrap(), one);
    let file = file_of(&place, &store.resume(&two).unwrap());
    assert_eq!(store.find(file.to_str().unwrap(), None).unwrap(), two);
    assert!(matches!(store.find(&one.as_str()[..4], None), Err(StoreError::AmbiguousName(_))));
    assert!(matches!(store.find("nothing", None), Err(StoreError::NoSuchSession(_))));
    store.rename(&two, "Login work").unwrap();
    assert!(matches!(store.find("login work", None), Err(StoreError::AmbiguousName(_))));
}

fn everything(place: &Place) -> SessionId {
    let session =
        place.store.create(NewSession { title: Some("All".into()), ..new_in(&place.project) }).unwrap();
    add(&session, started(&place.project));
    let picture = Part::Image { media_type: "image/png".into(), data: noise(40_000, 5) };
    let text = Part::Text { text: "look\u{1b}[2J at `this`".into() };
    add(
        &session,
        EventBody::MessageAdded { message: Message { role: Role::User, parts: vec![text, picture] } },
    );
    let thinking =
        Part::Reasoning { text: "hmm, not sure".into(), opaque: Some(serde_json::json!({"sig": "s3 cret"})) };
    let made = call("c1", "cat x");
    let parts = vec![thinking, Part::Text { text: "I will".into() }, Part::ToolCall(made.clone())];
    add(&session, EventBody::MessageAdded { message: Message { role: Role::Assistant, parts } });
    add(&session, tool_started(&made));
    let output = format!("```\nfenced\n```\n{}", noise(60_000, 6));
    add(&session, tool_finished("c1", &output));
    add(&session, results(vec![ToolResult::ok("c1", output)]));
    let oops = add(&session, user("oops, never mind"));
    add(&session, EventBody::Rewound { to_event: oops, files: vec![], conversation: true, count: None });
    add(&session, user("thanks"));
    session.id().clone()
}

/// CC-746, CX-106, STATE-035, STATE-036, STATE-171.
#[test]
fn markdown_is_for_people() {
    let place = Place::new();
    let id = everything(&place);
    place.store.refresh_index().unwrap();
    assert!(found(&place.store, "hmm not sure").is_empty(), "STATE-051: thinking is not searched");
    let path = place.dir.path().join("out.md");
    place.store.export_to(&id, &ExportOptions::default(), &path).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    for part in [
        "# All",
        "## You, 20",
        "look at `this`",
        "[Picture: image/png, 29 KB.",
        "**Bash**",
        "\"command\": \"cat x\"",
        "````\n```\nfenced",
        "more characters. The JSON export has them.]",
        "thanks",
    ] {
        assert!(text.contains(part), "{part} is missing in\n{}", &text[..2000]);
    }
    for part in ["\u{1b}", "hmm, not", "s3 cret", "oops, never"] {
        assert!(!text.contains(part), "{part}");
    }
    let thinking = ExportOptions { reasoning: true, ..ExportOptions::default() };
    let mut out = Vec::new();
    place.store.export(&id, &thinking, &mut out).unwrap();
    assert!(String::from_utf8(out).unwrap().contains("> hmm, not sure"));

    assert!(place.store.export_to(&id, &ExportOptions::default(), &path).is_err(), "never over a file");
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    #[cfg(unix)]
    {
        let link = place.dir.path().join("link.md");
        std::os::unix::fs::symlink(place.dir.path().join("target"), &link).unwrap();
        assert!(place.store.export_to(&id, &ExportOptions::default(), &link).is_err());
        assert!(!place.dir.path().join("target").exists());
    }
    let nobody = "nobody".parse().unwrap();
    assert!(
        place.store.export_to(&nobody, &ExportOptions::default(), &place.dir.path().join("no.md")).is_err()
    );
    assert!(!place.dir.path().join("no.md").exists(), "no empty file is left");
}

/// OC-008, OC-009, STATE-036, STATE-037, STATE-197.
#[test]
fn json_is_complete_and_comes_back() {
    let place = Place::new();
    let id = everything(&place);
    let json = ExportOptions { format: ExportFormat::Json, ..ExportOptions::default() };
    let path = place.dir.path().join("out.json");
    place.store.export_to(&id, &json, &path).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    let whole: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(whole["events"].as_array().unwrap().len(), 9);

    let elsewhere = Place::new();
    let events = |store: &Store, id: &SessionId| {
        let reader = store.read(id).unwrap();
        let all = reader.records(0..reader.len()).unwrap();
        all.iter().map(|r| reader.whole(r).unwrap()).collect::<Vec<_>>()
    };
    let pretty = place.dir.path().join("pretty.json");
    fs::write(&pretty, serde_json::to_string_pretty(&whole).unwrap()).unwrap();
    for path in [&path, &pretty] {
        let session = elsewhere.store.import_export(path, new_in(&elsewhere.project)).unwrap();
        assert_eq!(events(&elsewhere.store, session.id()), events(&place.store, &id));
        assert_eq!(add(&session, user("and on")), 10);
    }
    elsewhere.store.refresh_index().unwrap();
    let listed = elsewhere.store.list(&ListQuery::default()).unwrap().sessions;
    assert_eq!((listed[0].title.as_str(), listed[0].imported_from.as_deref()), ("All", Some("blinkcode")));

    let before = listed.len();
    for broken in [
        text.replacen(":1", ":99", 1),
        text[..text.len() / 2].into(),
        "[]".into(),
        text.replacen("\"seq\":3", "\"seq\":1", 1),
    ] {
        fs::write(&pretty, broken).unwrap();
        assert!(elsewhere.store.import_export(&pretty, new_in(&elsewhere.project)).is_err());
    }
    elsewhere.store.refresh_index().unwrap();
    assert_eq!(
        elsewhere.store.list(&ListQuery::default()).unwrap().sessions.len(),
        before,
        "nothing half is left"
    );

    let mut out = Vec::new();
    let without = ExportOptions { without_content: true, ..json };
    place.store.export(&id, &without, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    serde_json::from_str::<serde_json::Value>(&text).unwrap();
    // The id is made of random letters, which can spell anything.
    let text = text.replace(&id.to_string(), "");
    assert!(text.contains("\"name\":\"Bash\"") && text.contains("characters]"));
    for secret in ["look", "s3 cret", "cat x", "fenced", "thanks", "All", place.project.to_str().unwrap()] {
        assert!(!text.contains(secret), "{secret}");
    }
}

/// CC-748, CC-016, AG-038, STATE-137.
#[test]
fn cleaning_keeps_what_is_wanted() {
    let place = Place::new();
    let store = &place.store;
    let [kept, deleted, old] = ["kept", "deleted", "old"].map(|name| talk(&place, &place.project, &[name]));
    store.refresh_index().unwrap();
    store.delete(&deleted).unwrap();
    assert_eq!(store.clean(&CleanRules::default()).unwrap(), Default::default(), "nothing is due");
    let rules = CleanRules {
        keep_deleted: Duration::ZERO,
        delete_unused_after: Some(Duration::from_secs(86_400)),
        dry_run: true,
    };
    let sessions = store.data().join("sessions");
    let folder = sessions_folder(place.store.data());
    let ago = std::time::SystemTime::now() - Duration::from_secs(40 * 86_400);
    let age = |name: String| {
        fs::File::options().write(true).open(folder.join(name)).unwrap().set_modified(ago).unwrap()
    };
    age(format!("{old}.jsonl"));
    fs::write(folder.join("orphan.big"), "x").unwrap();
    age("orphan.big".into());
    std::thread::sleep(Duration::from_millis(5));
    let report = store.clean(&rules).unwrap();
    assert_eq!(
        (report.erased.as_slice(), report.deleted.as_slice()),
        ([deleted.clone()].as_slice(), [old.clone()].as_slice())
    );
    assert!(report.bytes > 0 && store.read(&deleted).is_ok(), "a dry run changes nothing");
    store.clean(&CleanRules { dry_run: false, ..rules }).unwrap();
    assert!(store.read(&deleted).is_err() && !folder.join("orphan.big").exists());
    assert!(store.read(&old).is_ok(), "an unused one can still be brought back");
    assert!(matches!(store.resume(&old), Err(StoreError::Deleted(_))));
    assert_eq!(titles(store, &ListQuery::default()), ["kept"]);
    store.resume(&kept).unwrap();

    // AGENT-487: the clock is wrong by a year, in either direction.
    store.delete(&kept).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    let year = 365 * 86_400_000;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let rules = CleanRules { keep_deleted: Duration::ZERO, ..CleanRules::default() };
    for last in [now - year, now + year] {
        fs::write(sessions.join(".cleaned"), last.to_string()).unwrap();
        assert_eq!(store.clean(&rules).unwrap(), Default::default());
        assert!(store.read(&kept).is_ok());
    }
    assert!(store.clean(&rules).unwrap().erased.contains(&kept), "and the next time it is clean again");
}

/// STATE-054: a project whose name is not Unicode is listed and searched like any other.
#[cfg(target_os = "linux")]
#[test]
fn a_project_with_an_odd_name_is_found() {
    use std::os::unix::ffi::OsStrExt;
    let place = Place::new();
    let odd = place.dir.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9 \xff"));
    fs::create_dir(&odd).unwrap();
    talk(&place, &odd, &["a question about it"]);
    place.store.refresh_index().unwrap();
    assert_eq!(found(&place.store, "question"), ["a question about it"]);
    let project = place.store.project(&odd).unwrap().id;
    assert!(place.store.latest(&project).unwrap().is_some());
}

/// STATE-176: files a fork still names stay as long as the fork.
#[test]
fn output_files_live_as_long_as_the_last_fork() {
    let place = Place::new();
    place.store.refresh_index().unwrap();
    let session = place.start();
    add(&session, user("x"));
    let path = session.output_file("a").unwrap().path().to_owned();
    place.store.refresh_index().unwrap();
    let fork = place.store.fork(session.id(), ForkPoint::End, new_in(&place.project)).unwrap();
    let (parent, child) = (session.id().clone(), fork.id().clone());
    add(&fork, user("y"));
    drop((session, fork));
    place.store.erase(&parent).unwrap();
    assert!(path.exists());
    place.store.erase(&child).unwrap();
    let ago = std::time::SystemTime::now() - Duration::from_secs(2 * 86_400);
    let _ = fs::File::open(path.parent().unwrap()).and_then(|f| f.set_modified(ago));
    place.store.clean(&CleanRules::default()).unwrap();
    assert!(cfg!(windows) || !path.exists());
}

/// STATE-163, STATE-193: a disk that takes no writes still shows everything.
#[cfg(unix)]
#[test]
fn a_read_only_data_folder_still_lists() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let id = talk(&place, &place.project, &["still here"]);
    let _ = fs::remove_file(index_file(&place));
    let sessions = place.store.data().join("sessions");
    let folder = sessions_folder(place.store.data());
    let mode = |mode| {
        [&folder, &sessions].map(|p| fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap())
    };
    let files: Vec<_> = fs::read_dir(&folder).unwrap().map(|e| e.unwrap().path()).collect();
    let file_mode =
        |mode| files.iter().for_each(|p| fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap());
    file_mode(0o400);
    mode(0o500);
    let store = Store::open(place.store.data()).unwrap();
    let listed = titles(&store, &ListQuery::default());
    let state = store.index_state();
    let session = store.resume(&id).map(|session| session.append(None, user("more")).unwrap());
    mode(0o700);
    file_mode(0o600);
    assert_eq!(listed, ["still here"]);
    // Root may write everywhere.
    if !rustix::process::geteuid().is_root() {
        assert_eq!(state, IndexState::Unavailable);
        assert!(session.unwrap().unsaved.unwrap().reason.contains("can't write to the data folder"));
    }
}
