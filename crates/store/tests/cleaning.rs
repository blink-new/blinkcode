//! What goes by itself, and what never does.
#![allow(clippy::unwrap_used, reason = "a panic is a failed test")]

mod common;

use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_api::{FileChange, FileJournal};
use blinkcode_protocol::{EventBody, Schedule, When};
use blinkcode_store::{
    ChangeLimits, CleanRules, ListQuery, NewSession, OnConflict, RewindScope, SessionId, SessionWriter,
    Store, StoreError, UncoveredReason,
};
use common::*;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn rules(dry_run: bool) -> CleanRules {
    CleanRules { delete_unused_after: Some(30 * DAY), dry_run, ..CleanRules::default() }
}

fn in_days(days: u64) -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH).unwrap() + days as u32 * DAY).as_millis() as u64
}

/// Nobody has written to it for 40 days.
fn age(file: &PathBuf) {
    let then = SystemTime::now() - 40 * DAY;
    fs::File::options().append(true).open(file).unwrap().set_modified(then).unwrap();
}

fn planned(when: When, next: Option<u64>, until: Option<u64>) -> EventBody {
    let (id, prompt) = ("s1".to_owned(), "call them".to_owned());
    let schedule = Schedule { id, prompt, when, next, rounds: 0, spent_usd: 0.0, budget_usd: 5.0, until };
    EventBody::Scheduled { schedule }
}

fn listed(store: &Store) -> Vec<SessionId> {
    let mut all: Vec<_> =
        store.list(&ListQuery::default()).unwrap().sessions.into_iter().map(|one| one.id).collect();
    all.sort();
    all
}

/// CC-358, CC-748: nobody used any of them for 40 days. What has a name, is open, has something to
/// come or was brought back stays, and the number that is said before is the number that goes.
#[test]
fn only_what_nobody_wants_is_deleted() {
    let place = Place::new();
    let store = &place.store;
    let make = |title: Option<&str>, more: Vec<EventBody>| -> SessionWriter {
        let new = NewSession { title: title.map(str::to_owned), ..new_in(&place.project) };
        let session = store.create(new).unwrap();
        add(&session, started(&place.project));
        add(&session, user("hello"));
        for body in more {
            add(&session, body);
        }
        session
    };
    let daily = When::Daily { hour: 9, minute: 0, zone: "UTC".into() };
    let goes = [
        make(None, vec![]),
        make(None, vec![planned(When::Every { seconds: 60 }, Some(in_days(1)), None)]),
        make(None, vec![planned(When::Once, Some(1), None)]),
        make(None, vec![planned(daily.clone(), Some(1), Some(2))]),
    ];
    let named_later = make(None, vec![]);
    store.rename(named_later.id(), "the good one").unwrap();
    let back = make(None, vec![]);
    store.delete(back.id()).unwrap();
    store.undelete(back.id()).unwrap();
    let stays = [
        make(Some("named at once"), vec![]),
        named_later,
        back,
        make(None, vec![planned(When::Once, Some(in_days(1)), None)]),
        make(None, vec![planned(daily, Some(1), Some(in_days(9)))]),
    ];
    let open = make(None, vec![]);
    for session in goes.iter().chain(&stays).chain([&open]) {
        age(&file_of(&place, session));
    }
    let ids = |all: &[SessionWriter]| {
        let mut ids: Vec<_> = all.iter().map(|session| session.id().clone()).collect();
        ids.sort();
        ids
    };
    let (old, mut wanted) = (ids(&goes), ids(&stays));
    wanted.push(open.id().clone());
    wanted.sort();
    drop((goes, stays));

    assert_eq!(store.clean(&rules(true)).unwrap().deleted, old);
    assert_eq!(listed(store).len(), 10, "only said");
    assert_eq!(store.clean(&CleanRules::default()).unwrap(), Default::default(), "no time was set");
    let report = store.clean(&rules(false)).unwrap();
    assert_eq!((&report.deleted, report.erased.len()), (&old, 0));
    assert_eq!(listed(store), wanted);
    assert!(matches!(store.resume(&old[0]), Err(StoreError::Deleted(_))));
    store.undelete(&old[0]).unwrap();
    store.resume(&old[0]).unwrap();
}

/// While one program cleans, a second one leaves it alone, and neither says that anything is wrong.
#[test]
fn two_at_once_do_it_once() {
    let place = Place::new();
    let mut ids = Vec::new();
    for _ in 0..40 {
        let session = place.start();
        add(&session, user("hello"));
        age(&file_of(&place, &session));
        ids.push(session.id().clone());
    }
    ids.sort();
    // Each with an index and connections of its own, as a program has them.
    let stores: Vec<Store> = (0..4).map(|_| Store::open(place.store.data()).unwrap()).collect();
    let start = std::sync::Barrier::new(stores.len());
    let mut deleted: Vec<SessionId> = std::thread::scope(|scope| {
        let clean = |store: &Store| {
            start.wait();
            store.clean(&rules(false)).unwrap().deleted
        };
        let all: Vec<_> = stores.iter().map(|store| scope.spawn(move || clean(store))).collect();
        all.into_iter().flat_map(|one| one.join().unwrap()).collect()
    });
    deleted.sort();
    assert_eq!(deleted, ids, "each one once");
    assert_eq!(listed(&place.store), []);
}

/// Something of a session can't be removed. It is gone all the same, the others are there, and the
/// rest goes later.
#[cfg(unix)]
#[test]
fn a_deletion_that_fails_halfway_leaves_a_store_that_opens() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let [bad, good] = ["bad", "good"].map(|text| {
        let session = place.start();
        add(&session, user(text));
        session
    });
    let output = bad.output_file("a").unwrap().path().to_owned();
    let folder = output.parent().unwrap().to_owned();
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    let (id, other) = (bad.id().clone(), good.id().clone());
    drop((bad, good));
    place.store.delete(&id).unwrap();
    allow(0o500);
    std::thread::sleep(Duration::from_millis(5));
    let at_once = CleanRules { keep_deleted: Duration::ZERO, ..CleanRules::default() };
    let report = place.store.clean(&at_once).unwrap();
    allow(0o700);
    assert_eq!(report.erased, [], "it doesn't say that all of it is gone");
    assert!(output.exists());

    let store = Store::open(place.store.data()).unwrap();
    assert!(matches!(store.read(&id), Err(StoreError::NoSuchSession(_))));
    assert_eq!(listed(&store), std::slice::from_ref(&other));
    store.resume(&other).unwrap();
    let then = SystemTime::now() - 2 * DAY;
    fs::File::open(&folder).and_then(|file| file.set_modified(then)).unwrap();
    store.clean(&at_once).unwrap();
    assert!(!folder.exists());
}

/// CC-748: undo stays under its limits in every project, also in one nobody opens any more. The
/// oldest goes first, the undo says that it went, and a session that is open loses nothing.
#[test]
fn undo_stays_under_its_limits_everywhere() {
    let place = Place::new();
    let limits = ChangeLimits { disk: 300_000, ..ChangeLimits::default() };
    let work = |project: &str| {
        let project = place.dir.path().join(project);
        fs::create_dir_all(&project).unwrap();
        let project = project.canonicalize().unwrap();
        #[cfg(windows)]
        let project = PathBuf::from(project.to_str().unwrap().trim_start_matches(r"\\?\"));
        let session = place.store.create(new_in(&project)).unwrap();
        add(&session, started(&project));
        // As it was made with more room than there is now.
        let journal = place.store.journal(&session, vec![project.clone()], ChangeLimits::default()).unwrap();
        let mut prompts = Vec::new();
        for i in 0..20 {
            prompts.push(add(&session, user("do it")));
            let path = project.join("a.txt");
            has_read(&journal, &path);
            let content = Some(noise(60_000, i).into_bytes());
            journal.apply("call", vec![FileChange { path, content }]).unwrap();
        }
        assert!(journal.disk_used().unwrap() > 300_000);
        (project, session, journal, prompts)
    };
    let (left, session, journal, prompts) = work("left");
    let id = session.id().clone();
    drop((session, journal));
    let (_, open, journal_of_open, _) = work("open");
    let before = journal_of_open.disk_used().unwrap();

    assert!(place.store.clean_changes(&limits) > 0);
    assert_eq!(journal_of_open.disk_used().unwrap(), before, "it is open");
    let session = place.store.resume(&id).unwrap();
    let journal = place.store.journal(&session, vec![left.clone()], limits.clone()).unwrap();
    let used = journal.disk_used().unwrap();
    assert!(used <= 300_000, "{used}");
    let plan = journal.plan_rewind(prompts[0], RewindScope::Files).unwrap();
    assert!(plan.uncovered.iter().any(|one| one.reason == UncoveredReason::Forgotten));
    let plan = journal.plan_rewind(prompts[19], RewindScope::Files).unwrap();
    journal.rewind(&plan, OnConflict::Stop).unwrap();
    assert_eq!(fs::read(left.join("a.txt")).unwrap(), noise(60_000, 18).as_bytes());

    // With a session, all it changed goes. One that only can't be found right now loses nothing.
    let folder = file_of(&place, &session).parent().unwrap().to_owned();
    let used = journal.disk_used().unwrap();
    drop((session, journal));
    let away = place.dir.path().join("away");
    fs::rename(&folder, &away).unwrap();
    assert_eq!(place.store.clean_changes(&limits), 0);
    fs::rename(&away, &folder).unwrap();
    place.store.erase(&id).unwrap();
    assert_eq!(place.store.clean_changes(&limits), used);
    let other = place.store.create(new_in(&left)).unwrap();
    let journal = place.store.journal(&other, vec![left], limits).unwrap();
    assert_eq!(journal.disk_used().unwrap(), 0);
    drop(open);
}
