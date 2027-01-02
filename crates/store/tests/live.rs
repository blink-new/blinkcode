//! What sessions are doing, seen from another window.

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use blinkcode_protocol::{Access, EventBody, Question, TurnOutcome};
use blinkcode_store::{ForkPoint, LiveSession, SessionState, SessionWriter, Store, WaitsFor};
use common::*;

fn turn(session: &SessionWriter, prompt: &str) {
    add(session, EventBody::TurnStarted { turn: 1 });
    add(session, user(prompt));
}

fn ended(session: &SessionWriter, outcome: TurnOutcome) {
    add(session, EventBody::TurnFinished { turn: 1, outcome, duration_ms: 5 });
}

fn asks(session: &SessionWriter, agent: Option<&str>, id: &str) {
    let call = call("c1", "rm -rf build");
    let access =
        Access::Execute { command: "rm -rf build".into(), cwd: PathBuf::new(), unconfined_reason: None };
    let body = EventBody::PermissionRequested {
        request_id: id.into(),
        call,
        access,
        reason: "It deletes files".into(),
        suggested_rule: None,
        destructive: true,
        by_mode: false,
    };
    let _ = session.append(agent, body).unwrap();
}

fn short(list: &[LiveSession]) -> Vec<(String, SessionState, String)> {
    list.iter().map(|one| (one.summary.title.clone(), one.state, one.line.clone())).collect()
}

/// F-0635, F-0636, F-0638: another window sees who needs the person, who works, who is done, and
/// every change at its next look.
#[test]
fn another_window_sees_what_every_session_does() {
    use SessionState::{Done, NeedsYou, Stopped, Works};
    let place = Place::new();
    // A store of its own, as in another program.
    let elsewhere = Store::open(place.store.data()).unwrap();
    let mut list = elsewhere.live(None);
    assert_eq!(list.look(50).unwrap(), []);

    let (builds, asking, quiet) = (place.start(), place.start(), place.start());
    turn(&builds, "build it");
    turn(&asking, "clean up");
    turn(&quiet, "say hello");
    add(&quiet, assistant("Hello.\n\nAnything else?\n"));
    ended(&quiet, TurnOutcome::Done);
    add(&builds, tool_started(&call("c9", "make all")));
    let seen = short(&list.look(50).unwrap());
    assert_eq!(seen.len(), 3);
    assert!(seen.contains(&("build it".into(), Works, "Bash run".into())), "{seen:?}");
    assert!(seen.contains(&("clean up".into(), Works, "clean up".into())), "{seen:?}");
    assert!(seen.contains(&("say hello".into(), Done, "Anything else?".into())), "{seen:?}");
    assert_eq!(seen[2].1, Done, "what works comes first");

    // Also when an agent of it asks. It moves to the top.
    asks(&asking, Some("a1"), "r1");
    let now = list.look(50).unwrap();
    assert_eq!((now[0].summary.title.as_str(), now[0].state, now[0].is_open), ("clean up", NeedsYou, true));
    assert_eq!(now[0].folder.canonicalize().unwrap(), place.project.canonicalize().unwrap());
    let [WaitsFor::Permission { request_id, title, call, reason, destructive: true, .. }] =
        now[0].waits_for.as_slice()
    else {
        panic!("{:?}", now[0].waits_for);
    };
    assert_eq!((title.as_str(), reason.as_str()), ("Bash rm -rf build", "It deletes files"));
    assert_eq!((request_id.as_str(), call.name.as_str()), ("r1", "Bash"));

    let resolved = EventBody::PermissionResolved { request_id: "r1".into(), allowed: true, by: "you".into() };
    add(&asking, resolved);
    assert_eq!(list.look(50).unwrap()[0].state, Works);

    let question = Question {
        question: "Which one?".into(),
        header: String::new(),
        options: Vec::new(),
        multi_select: false,
    };
    add(&builds, EventBody::QuestionAsked { request_id: "q1".into(), questions: vec![question] });
    let now = list.look(50).unwrap();
    assert_eq!((now[0].state, now[0].line.as_str()), (NeedsYou, "Which one?"));
    ended(&builds, TurnOutcome::Interrupted);
    let now = short(&list.look(50).unwrap());
    assert!(now.contains(&("build it".into(), Stopped, "Which one?".into())), "{now:?}");

    // A plan waits for its answer as well.
    add(&builds, EventBody::TurnStarted { turn: 2 });
    let plan = EventBody::PlanProposed { request_id: "p1".into(), plan: "1. Build".into() };
    add(&builds, plan);
    let now = list.look(50).unwrap();
    assert!(matches!(now[0].waits_for.as_slice(), [WaitsFor::Plan { .. }]) && now[0].since.is_some());
    add(&builds, EventBody::PlanAnswered { request_id: "p1".into(), approved: true, plan: None });
    let now = list.look(50).unwrap();
    assert!(now.iter().all(|one| one.waits_for.is_empty()));

    // Its program goes away in the middle of the work.
    drop(asking);
    let now = list.look(50).unwrap();
    let gone = now.iter().find(|one| one.summary.title == "clean up").unwrap();
    assert_eq!((gone.state, gone.is_open, gone.waits_for.len()), (Stopped, false, 0));
    assert_eq!(gone.since, None);
}

/// A program that was killed leaves its entry behind. The next look takes it away.
#[test]
fn a_killed_program_leaves_no_ghost() {
    let place = Place::new();
    let session = place.start();
    turn(&session, "go");
    let id = session.id().clone();
    drop(session);
    let entry = place.store.data().join("sessions/.open").join(id.to_string());
    let project = place.store.project(&place.project).unwrap().id;
    for left in [project.as_str(), "..", "../../etc", ""] {
        fs::create_dir_all(&entry).unwrap();
        fs::write(entry.join("project"), left).unwrap();
        // One that is empty may be written right now.
        let file = fs::File::options().write(true).open(entry.join("project")).unwrap();
        file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7_200)).unwrap();
        let list = place.store.live(None).look(50).unwrap();
        assert_eq!((list.len(), list[0].is_open, list[0].state), (1, false, SessionState::Stopped));
        assert!(!entry.exists());
    }
}

/// When nobody can tell whether a program has the session, its entry stays.
#[cfg(unix)]
#[test]
fn an_entry_stays_when_its_lock_cannot_be_opened() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let session = place.start();
    let sessions = place.store.data().join("sessions");
    let entry = sessions.join(".open").join(session.id().as_str());
    let project = fs::read_to_string(entry.join("project")).unwrap();
    let lock = sessions.join(&project).join(format!("{}.lock", session.id()));
    drop(session);
    fs::create_dir_all(&entry).unwrap();
    fs::write(entry.join("project"), project).unwrap();
    let may = |mode| fs::set_permissions(&lock, fs::Permissions::from_mode(mode)).unwrap();
    may(0o000);
    assert!(fs::File::open(&lock).is_err(), "whoever runs this may read everything");
    place.store.live(None).look(0).unwrap();
    assert!(entry.exists());
    may(0o600);
    place.store.live(None).look(0).unwrap();
    assert!(!entry.exists());
}

/// A program writes its entry while others look, and one that goes on with a session of a killed program finds an entry
/// that is there. Whoever looks in the middle of it may see nothing, but takes nothing away.
#[test]
fn nobody_takes_away_the_entry_of_a_program_that_begins() {
    let place = Place::new();
    let is_over = AtomicBool::new(false);
    let missing: Vec<usize> = std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while !is_over.load(Ordering::Relaxed) {
                    place.store.live(None).look(0).unwrap();
                }
            });
        }
        let is_listed = |id| place.store.live(None).look(0).unwrap().iter().any(|one| one.summary.id == id);
        let mut missing = Vec::new();
        for round in 0..300 {
            let session = place.start();
            let id = session.id().clone();
            if !is_listed(id.clone()) {
                missing.push(round);
            }
            let entry = place.store.data().join("sessions/.open").join(id.as_str());
            let project = fs::read(entry.join("project")).unwrap_or_default();
            drop(session);
            fs::create_dir_all(&entry).unwrap();
            let _ = fs::write(entry.join("project"), project);
            let session = place.store.resume(&id).unwrap();
            add(&session, user("go on"));
            if !is_listed(id) {
                missing.push(round);
            }
        }
        is_over.store(true, Ordering::Relaxed);
        missing
    });
    assert_eq!(missing, [0; 0], "these were open and in no list");
}

/// F-0495: the copies of a session, and where each began.
#[test]
fn the_copies_of_a_session_are_known() {
    let place = Place::new();
    let session = place.start();
    add(&session, user("one"));
    let second = add(&session, user("two"));
    let copy = |at| place.store.fork(session.id(), at, new_in(&place.project)).unwrap();
    let (whole, half) = (copy(ForkPoint::End), copy(ForkPoint::Before(second)));
    add(&whole, user("all of it"));
    add(&half, user("half of it"));
    for with_index in [false, true] {
        if with_index {
            place.store.refresh_index().unwrap();
        }
        let mut forks: Vec<_> = place
            .store
            .forks(session.id())
            .unwrap()
            .into_iter()
            .map(|fork| (fork.at, fork.session.id))
            .collect();
        forks.sort_by_key(|(at, _)| *at);
        assert_eq!(forks, [(second - 1, half.id().clone()), (second, whole.id().clone())]);
        assert!(place.store.forks(half.id()).unwrap().is_empty());
    }
}

/// A program that ends too quickly leaves its mark in the register, and that names the project.
#[test]
fn an_erased_project_is_named_nowhere() {
    let place = Place::new();
    let (session, other) = (place.start(), place.start());
    turn(&session, "build it");
    let (id, kept) = (session.id().clone(), other.id().clone());
    let mark = |id: &blinkcode_store::SessionId| place.store.data().join("sessions/.open").join(id.as_str());
    let named = fs::read(mark(&id).join("project")).unwrap();
    drop(session);
    assert!(!mark(&id).exists(), "it goes with the session");
    fs::create_dir_all(mark(&id)).unwrap();
    fs::write(mark(&id).join("project"), named).unwrap();
    place.store.erase(&id).unwrap();
    assert!(!mark(&id).exists() && mark(&kept).exists());
}
