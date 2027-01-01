//! What sessions are doing, seen from another window.

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{fs, path::PathBuf};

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
    let access = Access::Execute {
        command: "rm -rf build".into(),
        cwd: PathBuf::new(),
        unconfined_reason: None,
        hosts: vec![],
    };
    let body = EventBody::PermissionRequested {
        request_id: id.into(),
        call,
        access,
        reason: "It deletes files".into(),
        suggested_rule: None,
        destructive: true,
        leaves_sandbox: false,
        secret: None,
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

    // And so does the card for a key.
    let card = serde_json::json!({
        "type": "secret_requested", "request_id": "s1", "name": "STRIPE_KEY", "label": "Stripe\nsecret key",
        "why": "", "keep": [],
    });
    add(&builds, serde_json::from_value(card).unwrap());
    let now = list.look(50).unwrap();
    assert_eq!(
        (now[0].state, &*now[0].waits_for[0].in_short()),
        (NeedsYou, "for STRIPE_KEY: Stripe secret key")
    );
    add(
        &builds,
        EventBody::SecretAnswered { request_id: "s1".into(), name: "STRIPE_KEY".into(), given: false },
    );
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
    let project = fs::read_dir(place.store.data().join("sessions")).unwrap().flatten();
    let project =
        project.map(|e| e.file_name().into_string().unwrap()).find(|name| !name.starts_with('.')).unwrap();
    for left in [project.as_str(), "..", "../../etc", ""] {
        fs::create_dir_all(&entry).unwrap();
        fs::write(entry.join("project"), left).unwrap();
        let list = place.store.live(None).look(50).unwrap();
        assert_eq!((list.len(), list[0].is_open, list[0].state), (1, false, SessionState::Stopped));
        assert!(!entry.exists());
    }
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
