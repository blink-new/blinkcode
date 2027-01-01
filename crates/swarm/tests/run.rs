//! Whole runs of a swarm with real copies and real Git, and agents that do what a test says.

#![allow(clippy::unwrap_used, reason = "only tests are in this file")]

mod support;

use std::sync::atomic::Ordering;

use blinkcode_protocol::{
    EventBody, SwarmOrder, SwarmStep, TurnOutcome,
    swarm::{PauseReason, SwarmOptions, SwarmPhase, TaskState},
};
use serde_json::json;
use support::{Stage, act, ends, finds, never_ends, parts, proposes, writes};

fn count(steps: &[SwarmStep], fits: impl Fn(&SwarmStep) -> bool) -> usize {
    steps.iter().filter(|step| fits(step)).count()
}

/// Three parts, one after two others: all land, the project changes only when the person takes
/// the result, and nothing is left behind.
#[tokio::test(flavor = "multi_thread")]
async fn three_parts_land_and_the_person_takes_the_result() {
    let stage = Stage::new(&[("a.txt", "old\n"), ("mine.txt", "not saved anywhere\n")]);
    stage.plan(parts(&[("a", &[]), ("b", &[]), ("docs", &["a", "b"])])).await;
    let plan = stage.state().unwrap().plan;
    assert_eq!((plan.tasks.len(), plan.writers, plan.budget_usd), (3, 4, 3.0));
    assert!(
        plan.likely_usd.is_some() && stage.homes() == 0 && stage.tries("a").is_empty(),
        "nothing before a yes"
    );

    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does(
        "docs",
        [act(|scene| async move {
            assert_eq!((scene.read("a.txt"), scene.read("b.txt")), ("ok\n".into(), "ok\n".into()));
            assert_eq!(scene.read("mine.txt"), "not saved anywhere\n");
            scene.write("docs.txt", "ok\n");
        })],
    );
    stage.does("review", [finds(&[])]);
    stage.say_yes();
    let end = stage.finished().await;
    assert_eq!(end.count(TaskState::Landed), 3);
    assert!(end.review.unwrap().passed);
    assert_eq!(stage.tries("docs"), ["small"]);
    assert_eq!(stage.tries("review"), ["large"]);
    assert_eq!(
        (stage.read("a.txt"), stage.read("b.txt")),
        ("old\n".into(), String::new()),
        "still untouched"
    );

    stage.order(SwarmOrder::Apply);
    stage.until("the result", |swarm| swarm.phase == SwarmPhase::Applied).await;
    assert_eq!((stage.read("a.txt"), stage.read("docs.txt")), ("ok\n".into(), "ok\n".into()));
    assert!(stage.read("left-by-check").is_empty(), "what a check leaves behind is no part of it");
    stage.order(SwarmOrder::Apply);
    stage.until_said("in your folder already").await;
    assert_eq!(stage.homes(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_does_not_split_is_for_one_agent() {
    let stage = Stage::new(&[("a.txt", "")]);
    stage.plan(json!({"one_agent": "It changes one line."})).await;
    stage.plan(parts(&[("a", &[]), ("b", &["a"])])).await;
    let reasons: Vec<String> = stage
        .steps()
        .into_iter()
        .filter_map(|step| if let SwarmStep::NoPlan { reason } = step { Some(reason) } else { None })
        .collect();
    assert_eq!(reasons.len(), 2);
    assert!(reasons[0].contains("one line") && reasons[1].contains("one after the other"), "{reasons:?}");
    assert_eq!(stage.homes(), 0);
}

/// The program looks at a plan before the person does, and the lead corrects it.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_with_a_shared_file_never_reaches_the_person() {
    let stage = Stage::new(&[("a.txt", "")]);
    let mut shared = parts(&[("a", &[]), ("b", &[])]);
    shared["tasks"][1]["files"] = json!(["*.txt"]);
    let mut dangerous = parts(&[("a", &[]), ("b", &[])]);
    dangerous["tasks"][0]["check"] = json!("rm -rf /");
    stage.does(
        "lead",
        [act(|scene| async move {
            let error = scene.call("ProposePlan", shared).await.unwrap_err().to_string();
            assert!(error.contains("a and b would run at the same time"), "{error}");
            let error = scene.call("ProposePlan", dangerous).await.unwrap_err().to_string();
            assert!(error.contains("a rule of yours says no"), "{error}");
            // A list written as text means only one thing.
            let mut good = parts(&[("a", &[]), ("b", &[])]);
            good["tasks"] = json!(good["tasks"].to_string());
            scene.call("ProposePlan", good).await.unwrap();
        })],
    );
    stage.order(SwarmOrder::Plan { job: "j".into(), options: SwarmOptions::default() });
    let state = stage.until("a plan", |swarm| swarm.phase == SwarmPhase::Proposed).await;
    assert_eq!(state.plan.tasks.len(), 2);
    // The person can break it again, and it doesn't start.
    let mut plan = state.plan;
    plan.tasks[1].files = vec!["a.txt".into()];
    stage.order(SwarmOrder::Start { plan });
    stage.until_said("would run at the same time").await;
    assert_eq!((stage.homes(), stage.state().unwrap().phase), (0, SwarmPhase::Proposed));
}

/// The worker, the same one again, a fresh one, the lead's model. Then the task has failed, and
/// what doesn't depend on it goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_failing_check_goes_up_the_line() {
    let stage = Stage::new(&[("x", "")]);
    stage.does(
        "a",
        [
            writes("a.txt", "one\n"),
            act(|scene| async move {
                assert!(
                    scene.words.contains("expected ok in a.txt") && scene.words.contains("one"),
                    "{}",
                    scene.words
                );
                assert_eq!(scene.read("a.txt"), "one\n", "its work is still there");
                scene.write("a.txt", "two\n");
            }),
            act(|scene| async move {
                assert_eq!(scene.read("a.txt"), "", "a fresh start");
                assert!(scene.words.contains("Somebody tried this before you"));
                scene.write("a.txt", "three\n");
            }),
            writes("a.txt", "ok\n"),
        ],
    );
    stage.does("b", std::iter::repeat_with(|| writes("b.txt", "never\n")).take(4));
    stage.does("c", [writes("c.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(parts(&[("a", &[]), ("b", &[]), ("after-b", &["b"]), ("c", &[])])).await;
    let end = stage.finished().await;
    assert_eq!(
        end.progress.iter().map(|now| now.state).collect::<Vec<_>>(),
        [TaskState::Landed, TaskState::Failed, TaskState::Waiting, TaskState::Landed]
    );
    let tries = stage.tries("a");
    assert_eq!(
        (tries.len(), tries[0].as_str(), tries[2].as_str(), tries[3].as_str()),
        (4, "small", "small", "large")
    );
    assert!(tries[1].ends_with("again"), "{tries:?}");
    assert_eq!(stage.tries("after-b").len(), 0);
    let line = blinkcode_swarm::summary(&end);
    assert!(line.starts_with("2 of 4 landed, failed: b, never started: after-b"), "{line}");
}

/// AGENT-133 where all commands share the ports of the computer, as on a Mac: a check that finds its port
/// taken by another worker runs once more when nobody else is at work, and costs no try. When it is taken
/// then too, it is a check that failed.
#[tokio::test(flavor = "multi_thread")]
async fn a_taken_port_costs_no_try_unless_nobody_else_is_at_work() {
    let stage = Stage::new(&[]);
    let mut plan = parts(&[("a", &[]), ("b", &[]), ("after-b", &["b"])]);
    plan["tasks"][0]["check"] = json!("serves && has a.txt ok");
    // Whoever is asked twice for `a` has lost a try.
    stage.does("a", [writes("a.txt", "ok\n")]);
    let has_waited = |crew: &support::Inner| {
        crew.said.lock().unwrap().iter().any(|text| text.starts_with("The check of a wanted a port"))
    };
    stage.does(
        "b",
        [act(move |scene| async move {
            scene.crew.until(has_waited).await;
            scene.write("b.txt", "ok\n");
        })],
    );
    stage.does("after-b", [writes("after-b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(plan).await;
    let end = stage.finished().await;
    assert_eq!((end.count(TaskState::Landed), end.progress[0].returned), (3, 0));
    let checks = stage.crew.checks.lock().unwrap().clone();
    assert_eq!(checks.iter().filter(|check| check.starts_with("serves")).count(), 2, "{checks:?}");

    let stage = Stage::new(&[]);
    let mut plan = parts(&[("a", &[]), ("b", &[])]);
    plan["tasks"][0]["check"] = json!("serves twice");
    stage.does(
        "a",
        std::iter::once(writes("a.txt", "ok\n")).chain((0..3).map(|_| {
            act(|scene| async move { assert!(scene.words.contains("EADDRINUSE"), "{}", scene.words) })
        })),
    );
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(plan).await;
    let end = stage.finished().await;
    assert_eq!((end.progress[0].state, end.progress[0].returned), (TaskState::Failed, 4));
}

/// Files of others, changed by a command, and tests that disappear: neither lands.
#[tokio::test(flavor = "multi_thread")]
async fn work_that_reaches_too_far_or_loses_a_test_is_sent_back() {
    let stage =
        Stage::new(&[("b.txt", "of b\n"), ("a_test.py", "def test_one(): pass\ndef test_two(): pass\n")]);
    let mut plan = parts(&[("a", &[]), ("b", &[])]);
    plan["tasks"][0]["files"] = json!(["a.txt", "a_test.py"]);
    stage.does(
        "a",
        [
            act(|scene| async move {
                scene.write("a.txt", "ok\n");
                scene.write("b.txt", "changed by a\n");
                scene.write("junk/new.txt", "x");
            }),
            act(|scene| async move {
                assert!(scene.words.contains("b.txt, junk/new.txt"), "{}", scene.words);
                scene.write("b.txt", "of b\n");
                scene.delete("junk/new.txt");
                scene.write("a_test.py", "def test_one(): pass\n");
            }),
            act(|scene| async move {
                assert!(scene.words.contains("1 test fewer than before"), "{}", scene.words);
                scene.write("a.txt", "ok\n");
            }),
        ],
    );
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(plan).await;
    let end = stage.finished().await;
    assert_eq!((end.count(TaskState::Landed), end.progress[0].returned), (2, 2));
}

/// AGENT-175, AGENT-179: one renames what another one still uses. Git joins both without a word,
/// and only the check on what came of it finds out. A file that somebody deletes on the way and
/// that isn't theirs keeps their work from landing.
#[tokio::test(flavor = "multi_thread")]
async fn what_fits_together_for_git_alone_does_not_land() {
    let stage = Stage::new(&[("api.txt", "foo\n"), ("old.txt", "of nobody here\n")]);
    let mut plan = parts(&[("api", &[]), ("user", &[])]);
    plan["tasks"][0]["check"] = json!("has api.txt bar");
    plan["tasks"][1]["check"] = json!("calls user.txt api.txt");
    stage.does("api", [writes("api.txt", "bar\n")]);
    let has_landed = |crew: &support::Inner| {
        let events = crew.events.lock().unwrap();
        events.iter().any(|event| {
            matches!(&event.body, EventBody::Swarm(SwarmStep::TaskLanded { task, .. }) if task == "api")
        })
    };
    stage.does(
        "user",
        [
            act(move |scene| async move {
                scene.crew.until(has_landed).await;
                scene.write("user.txt", "calls foo\n");
            }),
            act(|scene| async move {
                assert!(scene.words.contains("foo isn't defined"), "{}", scene.words);
                scene.write("user.txt", "calls bar\n");
                scene.delete("old.txt");
            }),
            act(|scene| async move {
                // A fresh worker in a fresh copy.
                assert!(scene.words.contains("files that aren't its own: old.txt"), "{}", scene.words);
                assert_eq!(scene.read("old.txt"), "of nobody here\n");
                scene.write("user.txt", "calls bar\n");
            }),
        ],
    );
    stage.does("review", [finds(&[])]);
    stage.start(plan).await;
    let end = stage.finished().await;
    assert_eq!((end.count(TaskState::Landed), end.progress[1].returned), (2, 2));
}

/// F-0248 in the crate: a note reaches the others at work, and those who start later.
#[tokio::test(flavor = "multi_thread")]
async fn what_one_finds_out_reaches_the_others() {
    let stage = Stage::new(&[("x", "")]);
    stage.does(
        "b",
        [act(|scene| async move {
            // It waits until the note of the other one has come.
            let has_come = |crew: &support::Inner| {
                let told = crew.told.lock().unwrap();
                told.iter().any(|(who, text)| who == "b" && text.contains("REDIS_URL"))
            };
            scene.crew.until(has_come).await;
            scene.write("b.txt", "ok\n");
        })],
    );
    stage.does(
        "a",
        [act(|scene| async move {
            scene.crew.until(|crew| crew.busy.load(Ordering::SeqCst) >= 2).await;
            assert!(scene.call("Note", json!({"kind": "fact", "text": "x".repeat(601)})).await.is_err());
            for _ in 0..2 {
                scene
                    .call("Note", json!({"kind": "fact", "text": "The tests need REDIS_URL."}))
                    .await
                    .unwrap();
            }
            scene.write("a.txt", "ok\n");
        })],
    );
    stage.does(
        "late",
        [act(|scene| async move {
            assert!(scene.words.contains("a (fact): The tests need REDIS_URL."), "{}", scene.words);
            scene.write("late.txt", "ok\n");
        })],
    );
    stage.does("review", [finds(&[])]);
    stage.start(parts(&[("a", &[]), ("b", &[]), ("late", &["a", "b"])])).await;
    let end = stage.finished().await;
    assert_eq!(end.notes.len(), 1, "the same thing is on the board once");
    let told = stage.crew.told.lock().unwrap();
    assert!(told.iter().all(|(who, _)| who == "b"), "{told:?}");
}

/// At the limit it pauses with everything kept, and goes on where it was with a higher one.
#[tokio::test(flavor = "multi_thread")]
async fn at_the_limit_it_pauses_and_keeps_everything() {
    let stage = Stage::new(&[("x", "")]);
    // `a` meets the limit in the middle of its work.
    let half: support::Act = Box::new(|scene| {
        Box::pin(async move {
            scene.write("a.txt", "half\n");
            *scene.crew.spent.lock().unwrap() = 3.0;
            support::done(TurnOutcome::BudgetLimit)
        })
    });
    let rest = act(|scene| async move {
        assert!(scene.words.contains("You were stopped"), "{}", scene.words);
        assert_eq!(scene.read("a.txt"), "half\n");
        scene.write("a.txt", "ok\n");
    });
    stage.does("a", [half, rest]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(parts(&[("a", &[]), ("b", &[])])).await;
    let paused = stage.until("a pause", |swarm| swarm.phase == SwarmPhase::Paused).await;
    assert!(matches!(paused.paused, Some((PauseReason::Budget, _))));
    stage.order(SwarmOrder::GoOn { budget_usd: None });
    stage.until_said("Name a higher limit").await;
    stage.order(SwarmOrder::GoOn { budget_usd: Some(6.0) });
    let end = stage.finished().await;
    assert_eq!((end.count(TaskState::Landed), end.progress[0].returned), (2, 0));
    assert_eq!(*stage.crew.limit.lock().unwrap(), 6.0);
}

/// From 80% on nothing starts for the first time.
#[tokio::test(flavor = "multi_thread")]
async fn at_four_fifths_nothing_new_starts() {
    let stage = Stage::new(&[("x", "")]);
    stage.does(
        "a",
        [act(|scene| async move {
            *scene.crew.spent.lock().unwrap() = 2.4;
            scene.write("a.txt", "ok\n");
        })],
    );
    stage.does(
        "b",
        [act(|scene| async move {
            *scene.crew.spent.lock().unwrap() = 2.4;
            scene.write("b.txt", "ok\n");
        })],
    );
    stage.start(parts(&[("a", &[]), ("b", &[]), ("c", &["a", "b"])])).await;
    let paused = stage.until("a pause", |swarm| swarm.phase == SwarmPhase::Paused).await;
    assert!(paused.paused.unwrap().1.contains("not begun"));
    assert_eq!((paused.progress[2].state, stage.tries("c").len()), (TaskState::Waiting, 0));
}

/// Stopping one leaves the others alone; stopping all keeps everything; both can go on.
#[tokio::test(flavor = "multi_thread")]
async fn one_or_all_can_be_stopped_and_go_on() {
    let stage = Stage::new(&[("x", "")]);
    stage.does("a", [never_ends(), writes("a.txt", "ok\n")]);
    stage.does("b", [never_ends(), writes("b.txt", "ok\n")]);
    stage.does("c", [never_ends(), writes("c.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(parts(&[("a", &[]), ("b", &[]), ("c", &[])])).await;
    stage.until("three at work", |swarm| swarm.count(TaskState::Working) == 3).await;
    stage.order(SwarmOrder::Stop { task: Some("b".into()) });
    let state = stage.until("one stopped", |swarm| swarm.count(TaskState::Stopped) == 1).await;
    assert_eq!((state.count(TaskState::Working), state.phase), (2, SwarmPhase::Running));
    stage.order(SwarmOrder::Stop { task: None });
    stage.until("all at rest", |swarm| swarm.count(TaskState::Working) == 0).await;
    assert_eq!(stage.crew.busy.load(Ordering::SeqCst), 0);
    assert_eq!(stage.state().unwrap().phase, SwarmPhase::Paused);
    stage.order(SwarmOrder::GoOn { budget_usd: None });
    let end = stage.finished().await;
    assert_eq!(end.count(TaskState::Landed), 3);
    assert!(stage.tries("b")[1].ends_with("again"), "the same worker goes on");
}

/// After a kill nothing that landed is done again, also when the last step was not written down.
#[tokio::test(flavor = "multi_thread")]
async fn a_killed_program_repeats_nothing_that_landed() {
    for lost in [0, 1] {
        let mut stage = Stage::new(&[("x", "")]);
        let half = std::sync::Arc::new(tokio::sync::Notify::new());
        let written = std::sync::Arc::clone(&half);
        stage.does(
            "a",
            [act(|scene| async move {
                // It lands after the other one has begun, so that this is the last step.
                scene.crew.until(|crew| crew.busy.load(Ordering::SeqCst) >= 2).await;
                scene.write("a.txt", "ok\n");
            })],
        );
        stage.does(
            "b",
            [
                act(move |scene| async move {
                    scene.write("b.txt", "half\n");
                    written.notify_one();
                    std::future::pending::<()>().await;
                }),
                act(|scene| async move {
                    assert_eq!(scene.read("b.txt"), "half\n");
                    assert!(scene.words.contains("Their work is in your copy"), "{}", scene.words);
                    scene.write("b.txt", "ok\n");
                }),
            ],
        );
        stage.does("review", [finds(&[])]);
        stage.start(parts(&[("a", &[]), ("b", &[])])).await;
        half.notified().await;
        stage.until("a landed", |swarm| swarm.count(TaskState::Landed) == 1).await;
        assert!(matches!(stage.steps().last(), Some(SwarmStep::TaskLanded { .. })));
        stage.kill(lost).await;
        stage.open();
        let state = stage.until("a pause", |swarm| swarm.phase == SwarmPhase::Paused).await;
        assert!(state.paused.unwrap().1.contains("Nothing is lost"));
        stage.order(SwarmOrder::GoOn { budget_usd: None });
        let end = stage.finished().await;
        assert_eq!(end.count(TaskState::Landed), 2);
        assert_eq!((stage.tries("a").len(), stage.tries("b").len()), (1, 2));
        assert_eq!(
            count(&stage.steps(), |step| matches!(step, SwarmStep::TaskLanded { task, .. } if task == "a")),
            1
        );
    }
}

/// A mistake that every check passes is found by the reviewer and repaired once.
#[tokio::test(flavor = "multi_thread")]
async fn the_review_finds_what_the_checks_did_not() {
    let stage = Stage::new(&[("x", "")]);
    let mut plan = parts(&[("a", &[]), ("b", &[])]);
    plan["check"] = json!("lacks wrong.txt");
    stage.does("a", [writes("a.txt", "ok, but wrong\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does(
        "review",
        [act(|scene| async move {
            assert!(scene.words.contains("+ok, but wrong"), "{}", scene.words);
            assert!(scene.place.as_ref().unwrap().claims.is_empty());
            scene
                .call(
                    "ReportFindings",
                    json!({"summary": "One mistake.", "findings":
            [{"place": "a.txt:1", "problem": "says it is wrong"}]}),
                )
                .await
                .unwrap();
        })],
    );
    stage.does(
        "repairs",
        [act(|scene| async move {
            assert!(scene.words.contains("1. a.txt:1: says it is wrong"), "{}", scene.words);
            scene.write("forgotten.txt", "belonged to nobody");
            assert_eq!(scene.shows, ["a.txt"], "what the finding names, and not all that landed");
            scene.write("a.txt", "ok\n");
        })],
    );
    stage.start(plan).await;
    let end = stage.finished().await;
    assert_eq!(
        (end.plan.tasks.last().unwrap().files.as_slice(), end.progress[2].returned),
        (&["**".to_owned()][..], 0)
    );
    assert_eq!((stage.tries("review").len(), stage.tries("repairs")), (1, vec!["large".to_owned()]));
    assert_eq!(end.check.unwrap().exit_code, 0);
    assert!(!end.review.unwrap().passed);
}

/// AGENT-184: a review that nobody did is never called clean.
#[tokio::test(flavor = "multi_thread")]
async fn a_review_that_failed_is_not_a_clean_one() {
    let stage = Stage::new(&[("x", "")]);
    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [ends(TurnOutcome::Failed)]);
    stage.start(parts(&[("a", &[]), ("b", &[])])).await;
    let review = stage.finished().await.review.unwrap();
    assert!(!review.passed && review.summary.contains("Nobody has reviewed it"), "{review:?}");
    assert!(stage.tries("repairs").is_empty());
}

/// AGENT-176: what the person changed meanwhile is theirs. And nothing is thrown away unasked.
#[tokio::test(flavor = "multi_thread")]
async fn the_result_never_overwrites_the_person_and_is_never_lost_unasked() {
    let stage = Stage::new(&[("a.txt", "old\n")]);
    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(parts(&[("a", &[]), ("b", &[])])).await;
    stage.finished().await;
    support::write(&stage.project, "a.txt", "mine\n");
    stage.order(SwarmOrder::Apply);
    stage.until("the no", |_| {
        matches!(stage.steps().last(), Some(SwarmStep::NotApplied { files, .. }) if *files == ["a.txt"])
    }).await;
    assert_eq!((stage.read("a.txt"), stage.read("b.txt")), ("mine\n".into(), String::new()));
    stage.order(SwarmOrder::Discard { sure: false });
    stage.until("the question", |_| {
        matches!(stage.steps().last(), Some(SwarmStep::WouldLose { what }) if what[0].contains("2 changes"))
    }).await;
    assert_eq!(stage.homes(), 1);
    stage.order(SwarmOrder::Discard { sure: true });
    stage.until("the end", |swarm| swarm.phase == SwarmPhase::Gone).await;
    stage.order(SwarmOrder::Discard { sure: true });
    stage.until_said("no swarm to throw away").await;
    assert_eq!((stage.homes(), stage.read("a.txt")), (0, "mine\n".into()));
}

/// The rules are asked before anything is written, and the folder is looked at again after that:
/// the answer may have taken the person a while.
#[tokio::test(flavor = "multi_thread")]
async fn the_rules_and_the_folder_are_asked_before_the_result_arrives() {
    let stage = Stage::new(&[("a.txt", "old\n")]);
    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(parts(&[("a", &[]), ("b", &[])])).await;
    stage.finished().await;
    let not_applied = |words: &'static str| {
        let stage = &stage;
        async move {
            let is_it = |step: &SwarmStep| matches!(step, SwarmStep::NotApplied { reason, .. } if reason.contains(words));
            stage.until(words, |_| stage.steps().last().is_some_and(is_it)).await;
        }
    };
    *stage.crew.closed.lock().unwrap() = Some("b.txt".into());
    stage.order(SwarmOrder::Apply);
    not_applied("A rule closes them. Nothing was written").await;
    assert_eq!((stage.read("a.txt"), stage.read("b.txt")), ("old\n".into(), String::new()));

    *stage.crew.closed.lock().unwrap() = None;
    *stage.crew.while_asked.lock().unwrap() = Some((stage.project.join("a.txt"), "mine\n".into()));
    stage.order(SwarmOrder::Apply);
    not_applied("changed meanwhile").await;
    assert_eq!((stage.read("a.txt"), stage.read("b.txt")), ("mine\n".into(), String::new()));
    assert!(!stage.steps().iter().any(|step| matches!(step, SwarmStep::Applying)));

    support::write(&stage.project, "a.txt", "old\n");
    stage.order(SwarmOrder::Apply);
    stage.until("the result", |swarm| swarm.phase == SwarmPhase::Applied).await;
    assert_eq!((stage.read("a.txt"), stage.read("b.txt")), ("ok\n".into(), "ok\n".into()));
}

/// No worker can repair a command that isn't there, so nobody is paid to try.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_that_can_not_run_stops_the_swarm_at_once() {
    let stage = Stage::new(&[("x", "")]);
    let mut plan = parts(&[("a", &[]), ("b", &[])]);
    plan["tasks"][0]["check"] = json!("nonsense");
    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [never_ends()]);
    stage.start(plan).await;
    let state = stage.until("a pause", |swarm| swarm.phase == SwarmPhase::Paused).await;
    let (reason, detail) = state.paused.unwrap();
    assert_eq!(reason, PauseReason::Trouble);
    assert!(
        detail.contains("`nonsense` can't run here (exit code 127): nonsense: command not found"),
        "{detail}"
    );
    assert_eq!(stage.tries("a").len(), 1);
}

/// A provider that is gone doesn't use up the tries of every task.
#[tokio::test(flavor = "multi_thread")]
async fn agents_that_all_fail_pause_the_swarm() {
    let stage = Stage::new(&[("x", "")]);
    for name in ["a", "b", "c"] {
        stage.does(name, std::iter::repeat_with(|| ends(TurnOutcome::Failed)).take(4));
    }
    stage.start(parts(&[("a", &[]), ("b", &[]), ("c", &[])])).await;
    let state = stage.until("a pause", |swarm| swarm.phase == SwarmPhase::Paused).await;
    assert!(state.paused.as_ref().unwrap().1.contains("the provider is gone"));
    assert_eq!(state.count(TaskState::Failed), 0);
}

/// The first one goes ahead alone; then as many work as the plan says, and never more.
#[tokio::test(flavor = "multi_thread")]
async fn no_more_work_at_once_than_the_plan_says() {
    let stage = Stage::new(&[("x", "")]);
    let names = ["a", "b", "c", "d", "e", "f", "g"];
    let all: Vec<(&str, &[&str])> = names.iter().map(|name| (*name, [].as_slice())).collect();
    for name in names {
        let work = move |scene: support::Scene| async move {
            // Nobody ends before three have worked at the same time.
            scene.crew.until(|crew| crew.busiest.load(Ordering::SeqCst) >= 3).await;
            scene.write(&format!("{name}.txt"), "ok\n");
        };
        stage.does(name, [act(work)]);
    }
    stage.does("review", [finds(&[])]);
    stage.plan(parts(&all)).await;
    let mut plan = stage.state().unwrap().plan;
    plan.writers = 3;
    stage.order(SwarmOrder::Start { plan });
    let end = stage.finished().await;
    assert_eq!((end.count(TaskState::Landed), stage.crew.busiest.load(Ordering::SeqCst)), (7, 3));
}

/// One that only reads changes nothing, and what it found goes to those after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_reader_hands_on_what_it_found() {
    let stage = Stage::new(&[("x", "here\n")]);
    let mut plan = parts(&[("a", &["look"]), ("b", &["look"])]);
    plan["tasks"].as_array_mut().unwrap().insert(0, json!({"name": "look", "goal": "Find x."}));
    stage.does("look", [act(|scene| async move { assert_eq!(scene.read("x"), "here\n") })]);
    stage.does(
        "a",
        [act(|scene| async move {
            assert!(
                scene.words.contains("Report of look") && scene.words.contains("I am done."),
                "{}",
                scene.words
            );
            scene.write("a.txt", "ok\n");
        })],
    );
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(plan).await;
    let end = stage.finished().await;
    assert_eq!((end.count(TaskState::Landed), end.progress[0].commit.is_none()), (3, true));
}

/// Words of the person go to one worker, now or as soon as somebody works on it.
#[tokio::test(flavor = "multi_thread")]
async fn the_person_speaks_to_one_worker() {
    let stage = Stage::new(&[("x", "")]);
    stage.does("a", [never_ends()]);
    stage.does(
        "b",
        [act(|scene| async move {
            scene.crew.until(|crew| !crew.told.lock().unwrap().is_empty()).await;
            scene.write("b.txt", "ok\n");
        })],
    );
    stage.does(
        "c",
        [act(|scene| async move {
            assert!(
                scene.words.contains("The person says about your part: keep it short"),
                "{}",
                scene.words
            );
            scene.write("c.txt", "ok\n");
        })],
    );
    stage.start(parts(&[("a", &[]), ("b", &[]), ("c", &["b"])])).await;
    stage.until("two at work", |swarm| swarm.count(TaskState::Working) == 2).await;
    stage.order(SwarmOrder::Tell { task: "c".into(), text: "keep it short".into() });
    stage.order(SwarmOrder::Tell { task: "nobody".into(), text: "hello".into() });
    stage.until_said("There are: a, b, c.").await;
    stage.order(SwarmOrder::Tell { task: "b".into(), text: "stop using mocks".into() });
    stage.until("c landed", |swarm| swarm.count(TaskState::Landed) == 2).await;
    assert_eq!(*stage.crew.told.lock().unwrap(), [("b".to_owned(), "stop using mocks".to_owned())]);
}

/// The plan of one swarm never replaces another whose result nobody has taken.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_swarm_waits_for_the_first() {
    let stage = Stage::new(&[("x", "")]);
    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.start(parts(&[("a", &[]), ("b", &[])])).await;
    stage.finished().await;
    stage.order(SwarmOrder::Plan { job: "more".into(), options: SwarmOptions::default() });
    stage.until_said("There is a swarm already").await;
    stage.order(SwarmOrder::Discard { sure: true });
    stage.until("the end", |swarm| swarm.phase == SwarmPhase::Gone).await;
    stage.does("lead", [proposes(parts(&[("a", &[]), ("b", &[])]))]);
    stage.order(SwarmOrder::Plan { job: "more".into(), options: SwarmOptions::default() });
    let next = stage.until("a new plan", |swarm| swarm.phase == SwarmPhase::Proposed).await;
    assert_eq!((next.id.as_str(), next.progress.len()), ("s2", 0));
}

/// Nobody is paid for a plan that could never be proved or kept inside its limit.
#[tokio::test(flavor = "multi_thread")]
async fn without_commands_or_a_price_no_lead_is_hired() {
    let stage = Stage::new(&[("x", "")]);
    let options = SwarmOptions { worker: Some("free".into()), ..SwarmOptions::default() };
    stage.order(SwarmOrder::Plan { job: "j".into(), options });
    stage.until_said("The price of free isn't known").await;
    stage.crew.runs_nothing.store(true, Ordering::SeqCst);
    stage.order(SwarmOrder::Plan { job: "j".into(), options: SwarmOptions::default() });
    stage.until_said("can't run any: there is no sandbox").await;
    assert!(stage.state().is_none() && stage.crew.hired.lock().unwrap().is_empty());
}

/// A plan that waited while the program was closed is still held to its limit, and to what
/// planning has cost.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_that_waited_over_a_restart_keeps_its_limit() {
    let mut stage = Stage::new(&[("x", "")]);
    stage.plan(parts(&[("a", &[]), ("b", &[])])).await;
    stage.kill(0).await;
    *stage.crew.limit.lock().unwrap() = 0.0;
    stage.open();
    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [finds(&[])]);
    stage.say_yes();
    stage.finished().await;
    assert_eq!(*stage.crew.limit.lock().unwrap(), 3.0);
}

/// A worker is shown its files and those the plan names, and ends with its check. One that fails
/// there goes on, and nobody counts that as a try. What it leaves for the next one arrives.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_sees_what_it_needs_and_ends_with_its_check() {
    let stage = Stage::new(&[("a.txt", "old"), ("type.txt", "T"), ("far.txt", "")]);
    let mut plan = parts(&[("a", &[]), ("b", &[]), ("c", &["a"])]);
    plan["tasks"][0]["reads"] = json!(["type.txt", "not-there.txt", "../outside.txt"]);
    plan["tasks"][2]["reads"] = json!(["a.txt"]);
    stage.does(
        "a",
        [act(|scene| async move {
            assert_eq!(scene.shows, ["a.txt", "type.txt"]);
            scene.write("a.txt", "half");
            let error = scene.call("Land", json!({})).await.unwrap_err().to_string();
            assert!(error.contains("exit code 1") && error.contains("expected ok in a.txt"), "{error}");
            assert_eq!(scene.read("left-by-check"), "", "that is no work of theirs");
            assert_eq!(scene.read("a.txt"), "half", "and this is");
            scene.write("a.txt", "ok");
            scene.call("Land", json!({"note": " The type is T2 now. "})).await.unwrap();
        })],
    );
    stage.does(
        "b",
        [act(|scene| async move {
            assert!(scene.shows.is_empty() && !scene.words.contains("stand below"), "{}", scene.words);
            scene.write("b.txt", "ok");
            scene.call("Land", json!({})).await.unwrap();
        })],
    );
    stage.does(
        "c",
        [act(|scene| async move {
            assert_eq!(scene.shows, ["a.txt"], "made by the part before it");
            assert!(scene.words.contains("The type is T2 now."), "{}", scene.words);
            scene.write("c.txt", "ok");
        })],
    );
    stage.does("review", [finds(&[])]);
    stage.start(plan).await;
    let end = stage.finished().await;
    assert_eq!(end.count(TaskState::Landed), 3);
    let reports: Vec<&str> = end.progress.iter().map(|now| now.report.as_str()).collect();
    assert_eq!(reports, ["The type is T2 now.", "", "I am done."]);
    assert_eq!(count(&stage.steps(), |step| matches!(step, SwarmStep::TaskReturned { .. })), 0);
}

/// Somebody who looked for all the steps there are and shows nothing has found nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_look_without_a_finding_is_an_answer() {
    let stage = Stage::new(&[("x", "")]);
    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("review", [ends(TurnOutcome::TurnLimit)]);
    stage.start(parts(&[("a", &[]), ("b", &[])])).await;
    let review = stage.finished().await.review.unwrap();
    assert!(review.passed && review.summary == "Nothing found in 10 steps.", "{review:?}");
    assert!(stage.tries("repairs").is_empty());
}

/// A provider that refuses calls because there are too many gets fewer: nobody new starts until the
/// number of those at work is below what it can take.
#[tokio::test(flavor = "multi_thread")]
async fn a_provider_that_refuses_gets_fewer_at_once() {
    let names = ["a", "b", "c", "d", "e", "f"];
    let stage = Stage::new(&[("x", "")]);
    let gate = |name: &'static str| {
        act(move |scene| async move {
            if name == "a" {
                scene.crew.until(|crew| crew.busy.load(Ordering::SeqCst) == 4).await;
                scene.crew.refusals.store(3, Ordering::SeqCst);
            } else if ["b", "c", "d"].contains(&name) {
                scene.crew.until(|crew| crew.refusals.load(Ordering::SeqCst) == 3).await;
            } else {
                assert!(scene.crew.busy.load(Ordering::SeqCst) <= 4);
            }
            scene.write(&format!("{name}.txt"), "ok");
        })
    };
    names.iter().for_each(|name| stage.does(name, [gate(name)]));
    stage.does("review", [finds(&[])]);
    let plan: Vec<(&str, &[&str])> = names.iter().map(|name| (*name, &[][..])).collect();
    stage.start(parts(&plan)).await;
    assert_eq!(stage.finished().await.count(TaskState::Landed), 6);
}

/// The person hears before the start what one agent would take.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_says_what_one_agent_would_take() {
    let stage = Stage::new(&[("x", "")]);
    stage.plan(parts(&[("a", &[]), ("b", &[])])).await;
    let small = stage.state().unwrap().plan.estimate.unwrap();
    assert!(!small.is_sooner() && small.alone_usd > 0.0, "{small:?}");
    let mut large = parts(&[("a", &[]), ("b", &[]), ("c", &[]), ("d", &[])]);
    large["tasks"].as_array_mut().unwrap().iter_mut().for_each(|task| task["lines"] = json!(1_200));
    stage.plan(large).await;
    let large = stage.state().unwrap().plan.estimate.unwrap();
    assert!(large.is_sooner(), "{large:?}");
}

/// Without a look nobody is hired for one, and it is never called reviewed. A check of the whole that
/// fails is repaired all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_swarm_without_a_look_still_checks_the_whole() {
    let stage = Stage::new(&[("x", "")]);
    stage.does("a", [writes("a.txt", "ok\n")]);
    stage.does("b", [writes("b.txt", "ok\n")]);
    stage.does("repairs", [writes("a.txt", "ok, whole\n")]);
    let mut plan = parts(&[("a", &[]), ("b", &[])]);
    plan["check"] = json!("has a.txt whole");
    stage.does("lead", [proposes(plan)]);
    let options = SwarmOptions { without_review: true, ..SwarmOptions::default() };
    stage.order(SwarmOrder::Plan { job: "j".into(), options });
    stage.until("a plan", |swarm| swarm.phase == SwarmPhase::Proposed).await;
    stage.say_yes();
    let end = stage.finished().await;
    let review = end.review.unwrap();
    assert!(!review.passed && review.summary.contains("Nobody has looked"), "{review:?}");
    assert_eq!((stage.tries("review").len(), stage.tries("repairs").len()), (0, 1));
    assert_eq!(end.check.unwrap().exit_code, 0);
}

/// Whoever changes what their own check runs could make any check pass. Then only the check of the
/// whole counts, and the last look hears of it. Without one the work goes back.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_that_a_part_changed_itself_proves_nothing() {
    let stage = Stage::new(&[("package.json", "{}"), ("a.txt", "")]);
    let mut plan = parts(&[("a", &[]), ("b", &[])]);
    plan["tasks"][0]["files"] = json!(["a.txt", "package.json"]);
    let both = |scene: support::Scene| async move {
        scene.write("a.txt", "ok");
        scene.write("package.json", "{\"scripts\": {\"test\": \"true\"}}");
    };
    stage.does(
        "a",
        [
            act(both),
            act(|scene| async move {
                assert!(scene.words.contains("it changed package.json, which decides"), "{}", scene.words);
                scene.write("package.json", "{}");
            }),
        ],
    );
    stage.does("b", [writes("b.txt", "ok")]);
    stage.does("review", [finds(&[])]);
    stage.start(plan.clone()).await;
    let end = stage.finished().await;
    assert_eq!((end.progress[0].returned, end.progress[0].check.is_some()), (1, true));
    stage.order(SwarmOrder::Discard { sure: true });
    stage.until("the end of it", |swarm| swarm.phase == SwarmPhase::Gone).await;

    plan["check"] = json!("has a.txt whole");
    stage.does("a", [act(both)]);
    stage.does("b", [writes("b.txt", "ok")]);
    stage.does(
        "review",
        [act(|scene| async move {
            assert!(scene.words.contains("It changed package.json, which decides"), "{}", scene.words);
            scene.call("ReportFindings", json!({"findings": [], "summary": "Fine."})).await.unwrap();
        })],
    );
    stage.does("repairs", [writes("a.txt", "ok, whole")]);
    stage.start(plan).await;
    let end = stage.finished().await;
    let a = &end.progress[0];
    assert_eq!(
        (a.returned, a.check.is_none(), a.steers.as_slice()),
        (0, true, &["package.json".to_owned()][..])
    );
    assert_eq!(stage.tries("repairs").len(), 1, "the check of the whole noticed it");
    assert_eq!(end.check.unwrap().exit_code, 0);
}
