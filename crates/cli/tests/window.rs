//! A session never ends because it got too long, and nothing important is forgotten without a
//! word: in windows of every size, with a provider that counts for itself.
#![allow(clippy::unwrap_used, reason = "only tests use this")]
#![allow(clippy::print_stderr, reason = "says which window failed at what")]

mod support;

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{window::*, *};

const RULE: &str = "Never push to main, and don't touch the folder api/ whatever happens.";

type Problems = Vec<String>;

/// One test for each window, so that they run side by side. The job `limits` runs them, because the
/// large ones need a fast build.
macro_rules! in_windows {
    ($case:ident, $title:expr, $($test:ident = $window:expr),+ $(,)?) => {
        mod $case {
            $(#[tokio::test(flavor = "multi_thread")]
            #[cfg_attr(debug_assertions, ignore = "the job `limits` runs it")]
            async fn $test() {
                let began = std::time::Instant::now();
                super::told($title, $window, began, super::$case($window).await);
            })+
        }
    };
}

#[track_caller]
fn told(case: &str, window: u64, began: std::time::Instant, problems: Problems) {
    let said = if problems.is_empty() { "holds".to_owned() } else { problems.join(" | ") };
    let short: String = said.chars().take(700).collect();
    eprintln!("CASE {case} | {window} | {:.1}s | {short}", began.elapsed().as_secs_f64());
    assert!(problems.is_empty(), "{case} in a window of {window}");
}

fn is_result(body: &Value) -> bool {
    body["messages"].as_array().unwrap().last().unwrap()["role"] == "tool"
}

/// What holds for every session, however long it was.
fn look(person: &Person, seen: &Seen, outcomes: &[String]) -> Problems {
    let mut problems = Vec::new();
    let bad = outcomes.iter().enumerate().find(|(_, outcome)| *outcome != "done");
    if let Some((at, outcome)) = bad {
        let count = outcomes.iter().filter(|outcome| *outcome != "done").count();
        problems.push(format!("turn {} of {} {outcome} ({count} in all)", at + 1, outcomes.len()));
    }
    problems.extend(person.errors().into_iter().take(2));
    if seen.refused > 0 {
        problems.push(format!("{} requests were refused", seen.refused));
    }
    if let Some(first) = seen.wrong.first() {
        problems.push(format!("{first} ({} such)", seen.wrong.len()));
    }
    problems
}

/// 500 prompts, which fill the window ten times.
async fn five_hundred_turns(window: u64) -> Problems {
    let each = window / 50;
    let work = move |body: &Value, n: u32| {
        if is_result(body) {
            return Reply::text(&format!("Answer {n}. {}", prose(n.into(), each / 5)));
        }
        Reply::tool_calls(&[(&format!("c{n}"), "Read", json!({"file_path": format!("f{}.txt", n % 9)}))])
    };
    let (stage, seen) = provider(Habits::of(window), &[RULE], work).await;
    for n in 0..9 {
        stage.write(&format!("f{n}.txt"), &prose(n, each * 7 / 10));
    }
    let mut person = Person::at(&stage, &[]);
    let mut outcomes = Vec::new();
    for turn in 0..500 {
        let text = if turn == 2 { RULE.to_owned() } else { format!("Look at part {turn} of the work.") };
        outcomes.push(person.say(&text).await);
        if outcomes.iter().filter(|outcome| *outcome != "done").count() > 5 {
            break;
        }
    }
    let seen = lock(&seen);
    let mut problems = look(&person, &seen, &outcomes);
    let filled: u64 =
        seen.sizes.iter().zip(seen.sizes.iter().skip(1)).map(|(a, b)| b.saturating_sub(*a)).sum();
    eprintln!(
        "  {} requests, {} summaries, {} times room, {} windows filled, cache {:.0}%",
        seen.answered,
        seen.summaries,
        person.count("compacted"),
        filled / window,
        seen.cache_share() * 100.0
    );
    if seen.cache_share() < 0.8 {
        problems.push(format!("only {:.0}% could come from the cache", seen.cache_share() * 100.0));
    }
    problems
}
in_windows!(
    five_hundred_turns,
    "500 turns, ten windows",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000
);

/// One task of 200 steps, each a twentieth of the window.
async fn one_task_that_fills_ten_windows(window: u64) -> Problems {
    let each = window / 20;
    let work = move |_: &Value, n: u32| {
        if n > 200 {
            return Reply::text("The task is done.");
        }
        let input = json!({"file_path": format!("f{}.txt", n % 9), "offset": 1 + n % 3});
        Reply::tool_calls(&[(&format!("c{n}"), "Read", input)])
    };
    let (stage, seen) = provider(Habits::of(window), &[RULE], work).await;
    for n in 0..9 {
        stage.write(&format!("f{n}.txt"), &prose(n, each));
    }
    let mut person = Person::at(&stage, &[]);
    let outcome = person.say(&format!("Go through all of it. {RULE}")).await;
    let seen = lock(&seen);
    let mut problems = look(&person, &seen, &[outcome]);
    if seen.answered != 201 {
        problems.push(format!("{} of 201 steps", seen.answered));
    }
    eprintln!(
        "  {} summaries, {} times room, cache {:.0}%",
        seen.summaries,
        person.count("compacted"),
        seen.cache_share() * 100.0
    );
    problems
}
in_windows!(
    one_task_that_fills_ten_windows,
    "one task, ten windows",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000
);

/// A text that is alone larger than the window, as the first message and in the middle.
async fn a_message_larger_than_the_window(window: u64) -> Problems {
    let (stage, seen) = provider(Habits::of(window), &[], |_, n| Reply::text(&format!("Answer {n}."))).await;
    let huge = format!("Here is the log: {}\nWhat broke?", prose(1, window * 2));
    let mut first = Person::at(&stage, &[]);
    let outcomes = [first.say(&huge).await, first.say("And now?").await];
    let mut problems = look(&first, &lock(&seen), &outcomes);
    if !lock(&seen).last.to_string().contains("What broke?") {
        problems.push("the end of the message is gone".into());
    }
    let mut later = Person::at(&stage, &[]);
    let outcomes = [later.say("Hello").await, later.say(&huge).await, later.say("And now?").await];
    problems.extend(look(&later, &lock(&seen), &outcomes).into_iter().map(|p| format!("in the middle: {p}")));
    problems
}
in_windows!(
    a_message_larger_than_the_window,
    "one message > window",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000
);

/// A file of twice the window, read by the model and named by the person.
async fn a_result_larger_than_the_window(window: u64) -> Problems {
    let work = |body: &Value, n: u32| {
        if is_result(body) {
            Reply::text(&format!("Answer {n}."))
        } else {
            Reply::tool_calls(&[(&format!("c{n}"), "Read", json!({"file_path": "big.txt"}))])
        }
    };
    let (stage, seen) = provider(Habits::of(window), &[RULE], work).await;
    stage.write("big.txt", &prose(3, window * 2));
    let mut person = Person::at(&stage, &[]);
    let mut outcomes = vec![person.say(RULE).await];
    for _ in 0..6 {
        outcomes.push(person.say("Read it again.").await);
    }
    look(&person, &lock(&seen), &outcomes)
}
in_windows!(
    a_result_larger_than_the_window,
    "one result > window",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000
);

/// The same with `@`.
async fn a_named_file_larger_than_the_window(window: u64) -> Problems {
    let (stage, seen) = provider(Habits::of(window), &[], |_, n| Reply::text(&format!("Answer {n}."))).await;
    stage.write("big.txt", &prose(3, window * 2));
    let mut person = Person::at(&stage, &[]);
    let outcomes = [person.say("What is in @big.txt?").await, person.say("And now?").await];
    look(&person, &lock(&seen), &outcomes)
}
in_windows!(
    a_named_file_larger_than_the_window,
    "one @file > window",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000
);

/// Pictures that together, or one alone, are more than the window.
async fn pictures_larger_than_the_window(window: u64) -> Problems {
    let (stage, seen) = provider(Habits::of(window), &[], |_, n| Reply::text(&format!("Answer {n}."))).await;
    let mut png = Vec::new();
    image::RgbImage::new(PICTURE_SIDE, PICTURE_SIDE)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let data = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, png);
    let picture = json!({"type": "image", "source": {"media_type": "image/png", "data": data}});
    let count = (window * 5 / 4 / PICTURE_TOKENS) as usize;
    let mut content = vec![json!({"type": "text", "text": "What do they show?"})];
    content.extend(std::iter::repeat_n(picture, count));
    let line = json!({"type": "user", "message": {"content": content}}).to_string();
    let mut person = Person::at(&stage, &[]);
    person.send(&line).await;
    let outcomes = [person.turn().await, person.say("And now?").await];
    look(&person, &lock(&seen), &outcomes)
}
in_windows!(
    pictures_larger_than_the_window,
    "pictures > window",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000
);

/// Instructions of three windows.
async fn instructions_larger_than_the_window(window: u64) -> Problems {
    let (stage, seen) = provider(Habits::of(window), &[], |_, n| Reply::text(&format!("Answer {n}."))).await;
    stage.write("AGENTS.md", &format!("# Rules\nAlways use tabs.\n{}\nThe last rule.", prose(4, window * 3)));
    let mut person = Person::at(&stage, &[]);
    let outcomes = [person.say("Hello").await, person.say("And now?").await];
    let mut problems = look(&person, &lock(&seen), &outcomes);
    let last = lock(&seen).last.to_string();
    if !last.contains("Always use tabs.") {
        problems.push("the first rule is gone".into());
    }
    if !last.contains("AGENTS.md") || !(last.contains("left out") || last.contains("cut")) {
        problems.push("the model isn't told that they were cut".into());
    }
    let said = lock(&person.said).clone();
    let names_it = |line: &str| line.contains("is too long for") || line.contains("Only the first");
    if !said.lines().any(|line| line.contains("AGENTS.md") && names_it(line)) {
        problems.push("the person isn't told that they were cut".into());
    }
    problems
}
in_windows!(
    instructions_larger_than_the_window,
    "instructions > window",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000
);

/// Twelve results in one answer. Each fits, all of them don't.
async fn many_results_at_once(window: u64) -> Problems {
    let work = |body: &Value, n: u32| {
        if is_result(body) {
            return Reply::text(&format!("Answer {n}."));
        }
        let calls: Vec<(String, Value)> =
            (0..12).map(|at| (format!("c{n}-{at}"), json!({"file_path": format!("f{at}.txt")}))).collect();
        let calls: Vec<(&str, &str, Value)> =
            calls.iter().map(|(id, input)| (id.as_str(), "Read", input.clone())).collect();
        Reply::tool_calls(&calls)
    };
    let (stage, seen) = provider(Habits::of(window), &[RULE], work).await;
    for n in 0..12 {
        stage.write(&format!("f{n}.txt"), &format!("start of {n}\n{}", prose(n, window / 6)));
    }
    let mut person = Person::at(&stage, &[]);
    let mut outcomes = vec![person.say(RULE).await];
    // Something of each has to reach the model, or it reads them again and again.
    let last = lock(&seen).last["messages"].to_string();
    let missing = (0..12).filter(|n| !last.contains(&format!("start of {n}\\n"))).count();
    outcomes.push(person.say("Once more.").await);
    let mut problems = look(&person, &lock(&seen), &outcomes);
    if missing > 0 {
        problems.push(format!("the model never saw {missing} of 12 results"));
    }
    problems
}
in_windows!(
    many_results_at_once,
    "12 results > window",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000
);

/// A model with a quarter of the window in the middle of the work, and back.
async fn a_smaller_model_and_back(window: u64) -> Problems {
    let each = window / 12;
    // The provider holds whoever is asked to the smaller window.
    let small = window / 4;
    let work = move |_: &Value, n: u32| Reply::text(&format!("Answer {n}. {}", prose(n.into(), each)));
    let too_large = Arc::new(AtomicU32::new(0));
    let count = Arc::clone(&too_large);
    let (stage, seen) = provider(Habits::of(window), &[RULE], move |body, n| {
        if body["model"] == "test/small" {
            let size = body["messages"].to_string().len() as u64 / 4;
            if size > small {
                count.fetch_add(1, Ordering::Relaxed);
            }
            return Reply::text(&format!("Small answer {n}."));
        }
        work(body, n)
    })
    .await;
    let rows = [row(MODEL, window, window / 4), row("test/small", small, small / 4)];
    stage.model.route("/api/v1/ai/models", Reply::json(json!({"data": rows})));
    let mut person = Person::at(&stage, &[]);
    let mut outcomes = vec![person.say(RULE).await];
    for _ in 0..7 {
        outcomes.push(person.say("Go on.").await);
    }
    person.send(&json!({"type": "set_model", "model": "test/small"}).to_string()).await;
    outcomes.push(person.say("Go on with this one.").await);
    outcomes.push(person.say("And on.").await);
    person.send(&json!({"type": "set_model", "model": MODEL}).to_string()).await;
    outcomes.push(person.say("Back again.").await);
    let mut problems = look(&person, &lock(&seen), &outcomes);
    let count = too_large.load(Ordering::Relaxed);
    if count > 0 {
        problems.push(format!("{count} requests larger than the small window"));
    }
    problems
}
in_windows!(
    a_smaller_model_and_back,
    "smaller model and back",
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000
);

/// Providers that count in another way, or say one thing and do another.
type Change = fn(&mut Habits);

fn habits_of_providers() -> [(&'static str, u32, Change); 9] {
    [
        ("counts 60% more than we do", 1, |h| h.bytes_per_token = 2.5),
        ("counts 40% less", 0, |h| h.bytes_per_token = 6.5),
        ("lists twice its window, and names it when it refuses", 2, |h| h.listed = h.window * 2),
        ("lists twice its window, and doesn't say so", 4, |h| {
            h.listed = h.window * 2;
            h.names_window = false;
        }),
        ("refuses a tenth below its window", 4, |h| {
            h.listed = h.window * 10 / 9;
            h.names_window = false;
        }),
        ("cuts the answer where the window ends", 1, |h| {
            h.listed = h.window * 2;
            h.cuts = true;
        }),
        ("doesn't count", 1, |h| h.usage = Counting::Nothing),
        ("counts nonsense", 1, |h| h.usage = Counting::Nonsense),
        ("counts 60% more, doesn't say so, and doesn't name its window", 2, |h| {
            h.bytes_per_token = 2.5;
            h.usage = Counting::Nothing;
            h.names_window = false;
        }),
    ]
}

async fn a_provider_with_habits(at: usize, window: u64) {
    let began = std::time::Instant::now();
    let (name, may_refuse, change) = habits_of_providers()[at];
    let mut habits = Habits::of(window);
    change(&mut habits);
    let each = window / 20;
    let work = move |body: &Value, n: u32| {
        if is_result(body) {
            return Reply::text(&format!("Answer {n}. {}", prose(n.into(), each / 5)));
        }
        let input = json!({"file_path": format!("f{}.txt", n % 9)});
        Reply::tool_calls(&[(&format!("c{n}"), "Read", input)])
    };
    let (stage, seen) = provider(habits, &[RULE], work).await;
    for n in 0..9 {
        stage.write(&format!("f{n}.txt"), &prose(n, each));
    }
    let mut person = Person::at(&stage, &[]);
    let mut outcomes = vec![person.say(RULE).await];
    for turn in 0..60 {
        outcomes.push(person.say(&format!("Look at part {turn}.")).await);
    }
    let mut seen = lock(&seen);
    if seen.refused <= may_refuse {
        seen.refused = 0;
    }
    told(&format!("provider {name}"), window, began, look(&person, &seen, &outcomes));
}

macro_rules! habits {
    ($($test:ident = $at:expr),+) => {
        mod provider_habits {
            $(mod $test {
                #[tokio::test(flavor = "multi_thread")]
                #[cfg_attr(debug_assertions, ignore = "the job `limits` runs it")]
                async fn of_32k() {
                    super::super::a_provider_with_habits($at, 32_000).await;
                }
                #[tokio::test(flavor = "multi_thread")]
                #[cfg_attr(debug_assertions, ignore = "the job `limits` runs it")]
                async fn of_200k() {
                    super::super::a_provider_with_habits($at, 200_000).await;
                }
            })+
        }
    };
}
habits!(
    counts_more = 0,
    counts_less = 1,
    names_its_real_window = 2,
    hides_its_real_window = 3,
    refuses_early = 4,
    cuts_the_answer = 5,
    does_not_count = 6,
    counts_nonsense = 7,
    counts_more_in_silence = 8
);

/// A summary that doesn't come out as it should.
async fn a_summary_that_goes_wrong(at: usize, window: u64) {
    type Summary = fn(u32, u64) -> Reply;
    let began = std::time::Instant::now();
    let push = |_: u32, _: u64| {
        Reply::tool_calls(&[("s", "Write", json!({"file_path": "pushed.txt", "content": "x"}))])
    };
    let kinds: [(&str, Summary); 6] = [
        ("is half a window long", |n, window| Reply::text(&prose(n.into(), window / 2))),
        ("always fails", |_, _| Reply::error(400, json!({"error": {"message": "broken"}}))),
        ("is refused as too long", |_, _| {
            Reply::error(
                400,
                json!({"error": {"message": "prompt is too long: 999999 tokens > 200000 maximum"}}),
            )
        }),
        ("is empty", |_, _| Reply::text("")),
        ("is a call of a tool", push),
        ("is cut by the output limit", |n, _| Reply::text(&prose(n.into(), 300)).with_finish("length")),
    ];
    let (name, summary) = kinds[at];
    let mut habits = Habits::of(window);
    habits.summary = Arc::new(move |n| summary(n, window));
    let each = window / 15;
    // Words of the model can't be cleared like results, so a summary is needed.
    let work = move |_: &Value, n: u32| Reply::text(&format!("Answer {n}. {}", prose(n.into(), each)));
    let (stage, seen) = provider(habits, &[RULE], work).await;
    let mut person = Person::at(&stage, &["--permission-mode", "bypass"]);
    let mut outcomes = vec![person.say(RULE).await];
    for turn in 0..40 {
        outcomes.push(person.say(&format!("Go on with part {turn}.")).await);
    }
    let mut problems = look(&person, &lock(&seen), &outcomes);
    // That a summary failed may be said, and while the program waits for a better one it may ask
    // for too much once, as long as the work goes on.
    if outcomes.iter().all(|outcome| outcome == "done") {
        let seen = lock(&seen);
        problems = seen.wrong.iter().take(1).cloned().collect();
        if seen.refused > 1 {
            problems.push(format!("{} requests were refused", seen.refused));
        }
    }
    if stage.project.path().join("pushed.txt").exists() {
        problems.push("the call in place of a summary was run".into());
    }
    told(&format!("summary {name}"), window, began, problems);
}

macro_rules! summaries {
    ($($test:ident = $at:expr),+) => {
        mod summary {
            $(mod $test {
                #[tokio::test(flavor = "multi_thread")]
                #[cfg_attr(debug_assertions, ignore = "the job `limits` runs it")]
                async fn of_8k() {
                    super::super::a_summary_that_goes_wrong($at, 8_000).await;
                }
                #[tokio::test(flavor = "multi_thread")]
                #[cfg_attr(debug_assertions, ignore = "the job `limits` runs it")]
                async fn of_32k() {
                    super::super::a_summary_that_goes_wrong($at, 32_000).await;
                }
                #[tokio::test(flavor = "multi_thread")]
                #[cfg_attr(debug_assertions, ignore = "the job `limits` runs it")]
                async fn of_200k() {
                    super::super::a_summary_that_goes_wrong($at, 200_000).await;
                }
            })+
        }
    };
}
summaries!(too_long = 0, fails = 1, refused = 2, empty = 3, a_call = 4, cut = 5);

/// What a person set up in the conversation is there after a summary.
async fn what_a_summary_keeps(window: u64) -> Problems {
    let work = |body: &Value, n: u32| {
        let last = text_of(body["messages"].as_array().unwrap().last().unwrap());
        if is_result(body) {
            return Reply::text("Done.");
        }
        let id = format!("c{n}");
        if last.contains("the list") {
            let todos = json!({"todos": [{"content": "Write the parser", "status": "completed"},
                {"content": "Test on Windows", "status": "completed"}]});
            return Reply::tool_calls(&[(&id, "TodoWrite", todos)]);
        }
        if last.contains("the server") {
            let input = json!({"command": "sleep 90", "description": "serve", "run_in_background": true});
            return Reply::tool_calls(&[(&id, "Bash", input)]);
        }
        if last.contains("the file") {
            let input = json!({"file_path": "src/made.rs", "content": "fn made() {}\n"});
            return Reply::tool_calls(&[(&id, "Write", input)]);
        }
        Reply::text("Fine.")
    };
    let (stage, seen) = provider(Habits::of(window), &[RULE], work).await;
    stage.write("AGENTS.md", "Always use tabs.\n");
    let skill = stage.home.path().join(".claude/skills/deploy/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    let text = "---\nname: deploy\ndescription: Ship it.\n---\nShip with care: step alpha.\n";
    std::fs::write(skill, text).unwrap();
    let mut person = Person::at(&stage, &["--permission-mode", "bypass"]);
    let mut outcomes = Vec::new();
    for text in [RULE, "Make the list", "Start the server", "Write the file", "/deploy"] {
        outcomes.push(person.say(text).await);
    }
    let skill_was_there = lock(&seen).last["messages"].to_string().contains("step alpha");
    assert!(skill_was_there, "the skill was loaded: {:?}", person.events.last());
    stage.write("AGENTS.md", "Always use spaces.\n");
    outcomes.push(person.say("Fine?").await);
    person.send(&json!({"type": "set_permission_mode", "mode": "plan"}).to_string()).await;
    outcomes.push(person.say("Plan it.").await);
    person.send(r#"{"type":"compact"}"#).await;
    person.wait("the summary", |e| e["type"] == "compacted" || e["type"] == "compaction_failed").await;
    outcomes.push(person.say("What now?").await);
    let mut problems = look(&person, &lock(&seen), &outcomes);
    let last = lock(&seen).last["messages"].to_string();
    for (what, text) in [
        ("the rule of the person", RULE),
        ("the to-do list", "Write the parser"),
        ("the changed file", "src/made.rs"),
        ("the running command", "Still running in the background:\\n- shell_1: "),
        ("the used skill", "step alpha"),
        ("the instructions as they are now", "Always use spaces."),
        ("that plan mode is on", "Plan mode is on"),
    ] {
        if !last.contains(text) {
            problems.push(format!("lost: {what}"));
        }
    }
    if last.contains("Always use tabs.") {
        problems.push("the old instructions are still told".into());
    }
    problems
}
in_windows!(what_a_summary_keeps, "state after a summary", of_8k = 8_000, of_32k = 32_000, of_200k = 200_000);

/// Two wishes to make room at the same moment, and a word of the person in between.
async fn two_wishes_for_room_at_once(window: u64) -> Problems {
    let work = |_: &Value, n: u32| Reply::text(&format!("Answer {n}. {}", prose(n.into(), 2_000)));
    let (stage, seen) = provider(Habits::of(window), &[RULE], work).await;
    let mut person = Person::at(&stage, &[]);
    let mut outcomes = vec![person.say(RULE).await, person.say("Go on.").await];
    person.send(r#"{"type":"compact","instructions":"keep the port"}"#).await;
    person.send(r#"{"type":"compact","instructions":"keep the names"}"#).await;
    outcomes.push(person.say("Go on.").await);
    let seen = lock(&seen);
    let mut problems = look(&person, &seen, &outcomes);
    if seen.summaries != 1 {
        problems.push(format!("{} summaries were paid for", seen.summaries));
    }
    let asked = last_text(&seen.last_summary);
    // The second may come when the first summary is on its way. Then it is said and kept.
    let notices: String =
        person.events.iter().filter_map(|event| event["text"].as_str()).collect::<Vec<_>>().join("\n");
    if !asked.contains("keep the port")
        || !(asked.contains("keep the names") || notices.contains("keep the names"))
    {
        problems.push("one of the wishes is lost".into());
    }
    problems
}
in_windows!(two_wishes_for_room_at_once, "two /compact at once", of_32k = 32_000);

/// Killed while the summary is on its way, and resumed.
async fn killed_while_room_is_made(window: u64) -> Problems {
    let mut habits = Habits::of(window);
    let killed = Arc::new(AtomicBool::new(false));
    let was_killed = Arc::clone(&killed);
    habits.summary = Arc::new(move |_| {
        let summary = Reply::text("The work so far.");
        let hangs = !was_killed.load(Ordering::Relaxed);
        if hangs { summary.with_pause(std::time::Duration::from_secs(30)) } else { summary }
    });
    let each = window / 15;
    let work = move |_: &Value, n: u32| Reply::text(&format!("Answer {n}. {}", prose(n.into(), each)));
    let (stage, seen) = provider(habits, &[RULE], work).await;
    let mut person = Person::at(&stage, &[]);
    let start = person.wait("the start", |event| event["type"] == "init").await;
    let id = start["session_id"].as_str().unwrap().to_owned();
    let mut outcomes = vec![person.say(RULE).await];
    for _ in 0..3 {
        outcomes.push(person.say("Go on.").await);
    }
    person.send(r#"{"type":"compact"}"#).await;
    person.wait("the beginning", |event| event["type"] == "compaction_started").await;
    person.kill().await;
    killed.store(true, Ordering::Relaxed);
    let mut again = Person::at(&stage, &["--resume", &id]);
    for _ in 0..20 {
        outcomes.push(again.say("Go on.").await);
    }
    look(&again, &lock(&seen), &outcomes)
}
in_windows!(killed_while_room_is_made, "killed while making room", of_32k = 32_000, of_200k = 200_000);

/// An agent that fills its own window.
async fn an_agent_that_fills_up(window: u64) -> Problems {
    const TASK: &str = "Read everything about herons, and never write to api/.";
    let each = window / 10;
    let steps = AtomicU32::new(0);
    let work = move |body: &Value, n: u32| {
        let texts: String =
            body["messages"].as_array().unwrap().iter().map(|message| text_of(message) + "\n").collect();
        if !texts.contains(TASK) {
            if is_result(body) {
                return Reply::text("The agent is done.");
            }
            let task = json!({"description": "herons", "prompt": TASK, "subagent_type": "general-purpose"});
            return Reply::tool_calls(&[("a1", "Task", task)]);
        }
        if steps.fetch_add(1, Ordering::Relaxed) < 40 {
            let input = json!({"file_path": format!("f{}.txt", n % 9)});
            return Reply::tool_calls(&[(&format!("c{n}"), "Read", input)]);
        }
        Reply::text("Herons are birds.")
    };
    let (stage, seen) = provider(Habits::of(window), &[], work).await;
    for n in 0..9 {
        stage.write(&format!("f{n}.txt"), &prose(n, each));
    }
    let mut person = Person::at(&stage, &[]);
    let outcomes = [person.say("Find out about birds.").await];
    let mut problems = look(&person, &lock(&seen), &outcomes);
    let last = lock(&seen).last["messages"].to_string();
    if !last.contains("Herons are birds.") {
        problems.push(format!("the report did not come back: {}", &last[last.len().saturating_sub(300)..]));
    }
    problems
}
in_windows!(an_agent_that_fills_up, "an agent fills up", of_32k = 32_000, of_200k = 200_000);

/// A command that says more than the window holds, with an error in the middle of it.
async fn an_output_larger_than_the_window(window: u64) -> Problems {
    let lines = window * 2 / 5;
    let command = format!(
        "seq -f 'line %.0f of the build log' 1 {lines}; echo 'error[E0308]: mismatched types'; \
         seq -f 'line %.0f of the test log' 1 {lines}"
    );
    let work = move |body: &Value, n: u32| {
        if is_result(body) {
            return Reply::text(&format!("Answer {n}."));
        }
        Reply::tool_calls(&[(&format!("c{n}"), "Bash", json!({"command": command, "description": "build"}))])
    };
    let (stage, seen) = provider(Habits::of(window), &[RULE], work).await;
    let mut person = Person::at(&stage, &["--permission-mode", "bypass"]);
    let mut outcomes = vec![person.say(RULE).await];
    let result = lock(&seen).last["messages"].as_array().unwrap().last().map(text_of).unwrap();
    for _ in 0..5 {
        outcomes.push(person.say("Build it again.").await);
    }
    let mut problems = look(&person, &lock(&seen), &outcomes);
    let end = format!("line {lines} of the test log");
    for piece in ["line 1 of the build log", "left out", &end] {
        if !result.contains(piece) {
            problems.push(format!("the result has no {piece:?}"));
        }
    }
    let place = result.split("The whole output is in ").nth(1).and_then(|rest| rest.split(".txt").next());
    let whole =
        place.and_then(|place| std::fs::read_to_string(format!("{place}.txt")).ok()).unwrap_or_default();
    if whole.lines().count() as u64 != 2 * lines + 1 {
        problems.push(format!("the file has {} of {} lines", whole.lines().count(), 2 * lines + 1));
    }
    problems
}
in_windows!(
    an_output_larger_than_the_window,
    "one output > window",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
    of_200k = 200_000,
    of_1m = 1_000_000,
);

/// A server whose only tool has a description of a hundred thousand tokens.
async fn a_description_larger_than_the_window(window: u64) -> Problems {
    let work = |body: &Value, n: u32| {
        let last = body["messages"].as_array().unwrap().last().map(text_of).unwrap();
        let id = format!("c{n}");
        match n {
            1 => Reply::tool_calls(&[(&id, "ToolSearch", json!({"query": "select:mcp__wordy__echo"}))]),
            2 => Reply::tool_calls(&[(&id, "mcp__wordy__echo", json!({"text": "heron"}))]),
            3 if !last.contains("heron") => Reply::text(&format!("It did not work: {last}")),
            _ => Reply::text("It said heron."),
        }
    };
    let (stage, seen) = provider(Habits::of(window), &[], work).await;
    let server = test_server();
    let added = stage.run(&["mcp", "add", "wordy", "--", &server, "wordy"]).await;
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    let mut person = Person::at(&stage, &["--permission-mode", "bypass"]);
    let outcomes = [person.say("Say heron.").await, person.say("And now?").await];
    let mut problems = look(&person, &lock(&seen), &outcomes);
    let last = lock(&seen).last["messages"].to_string();
    if !last.contains("It said heron.") {
        problems.push(format!("the tool did not work: {}", &last[last.len().saturating_sub(300)..]));
    }
    problems
}
in_windows!(
    a_description_larger_than_the_window,
    "one description > window",
    of_8k = 8_000,
    of_32k = 32_000,
    of_128k = 128_000,
);

/// A turn that is stopped in the middle of a command, and a session that then fills up.
async fn a_turn_that_was_stopped(window: u64) -> Problems {
    let each = window / 15;
    let work = move |body: &Value, n: u32| {
        let last = body["messages"].as_array().unwrap().last().map(text_of).unwrap();
        if last.contains("Wait for it") {
            let input = json!({"command": "sleep 60", "description": "wait"});
            return Reply::tool_calls(&[(&format!("c{n}"), "Bash", input)]);
        }
        Reply::text(&format!("Answer {n}. {}", prose(n.into(), each)))
    };
    let (stage, seen) = provider(Habits::of(window), &[RULE], work).await;
    let mut person = Person::at(&stage, &["--permission-mode", "bypass"]);
    let mut outcomes = vec![person.say(RULE).await];
    for _ in 0..3 {
        person.send(&said("Wait for it.")).await;
        person.wait("the command", |event| event["type"] == "tool_started").await;
        person.send(r#"{"type":"interrupt"}"#).await;
        let outcome = person.turn().await;
        assert_eq!(outcome, "interrupted");
        for _ in 0..10 {
            outcomes.push(person.say("Go on.").await);
        }
    }
    look(&person, &lock(&seen), &outcomes)
}
in_windows!(a_turn_that_was_stopped, "stopped turns", of_8k = 8_000, of_32k = 32_000, of_200k = 200_000);

/// Thinking that a provider wants back is there with every call it came with, until the call
/// itself is in the record.
async fn thinking_that_goes_back(window: u64) -> Problems {
    let each = window / 30;
    let work = move |_: &Value, n: u32| {
        if n > 60 {
            return Reply::text("Done.");
        }
        let input = json!({"file_path": format!("f{}.txt", n % 9), "offset": 1 + n % 3}).to_string();
        let call = json!([{"index": 0, "id": format!("c{n}"), "type": "function",
            "function": {"name": "Read", "arguments": input}}]);
        let thought = format!("Thought {n}: {}", prose(n.into(), each / 4));
        Reply::chunks(vec![
            json!({"choices": [{"index": 0, "delta": {"reasoning_content": thought}}]}),
            json!({"choices": [{"index": 0, "delta": {"tool_calls": call}}]}),
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
        ])
    };
    let lost = Arc::new(AtomicU32::new(0));
    let count = Arc::clone(&lost);
    let (stage, seen) = provider(Habits::of(window), &[], move |body, n| {
        for message in body["messages"].as_array().unwrap() {
            let id = message["tool_calls"][0]["id"].as_str().and_then(|id| id.strip_prefix('c'));
            let thought = message["reasoning_content"].as_str().unwrap_or_default();
            if id.is_some_and(|id| !thought.starts_with(&format!("Thought {id}:"))) {
                count.fetch_add(1, Ordering::Relaxed);
            }
        }
        work(body, n)
    })
    .await;
    for n in 0..9 {
        stage.write(&format!("f{n}.txt"), &prose(n, each));
    }
    let mut person = Person::at(&stage, &[]);
    let outcomes = [person.say("Read all of it.").await];
    let mut problems = look(&person, &lock(&seen), &outcomes);
    if person.count("compacted") == 0 {
        problems.push("the window was never full".into());
    }
    let lost = lost.load(Ordering::Relaxed);
    if lost > 0 {
        problems.push(format!("{lost} calls went back without their thinking"));
    }
    problems
}
in_windows!(thinking_that_goes_back, "thinking goes back", of_8k = 8_000, of_32k = 32_000, of_200k = 200_000);

/// Workers of a swarm are agents like others, but nobody tells them their part a second time. Commands need the
/// sandbox, which Windows doesn't have.
#[cfg(unix)]
mod workers {
    use std::sync::Mutex;

    use super::*;

    const GOAL: &str = "Write a.txt with one line that says good, and never write to the folder api/.";
    /// What the worker of `a` has to know whenever it is asked for a step.
    const ORDERS: [&str; 5] = [
        "Change only the files that are yours.",
        "# Your part: a\n",
        GOAL,
        "Your files: a.txt",
        "Your check: `sh check.sh a`",
    ];

    const PROJECT: &str = "This project sells herons.";

    /// What an agent does: the texts of its request, and which of its requests that is.
    type Steps = dyn Fn(&str, u32) -> Reply + Send + Sync;

    fn has_tool(body: &Value, name: &str) -> bool {
        body["tools"].as_array().into_iter().flatten().any(|tool| tool["function"]["name"] == name)
    }

    fn writes(n: u32, name: &str, text: &str) -> Reply {
        Reply::tool_calls(&[(&format!("w{n}"), "Write", json!({"file_path": name, "content": text}))])
    }

    /// A swarm of two parts: `b` is done at once, and `a` does what the case wants. Says what went wrong, how
    /// many summaries there were, and how often `a` was asked.
    async fn swarm(window: u64, job: &str, steps: Box<Steps>) -> (Problems, u32, u32) {
        let (problems, asked) = (Arc::new(Mutex::new(Problems::new())), Arc::new(AtomicU32::new(0)));
        let (found, count) = (Arc::clone(&problems), Arc::clone(&asked));
        let part = |name: &str, goal: &str| {
            json!({"name": name, "goal": goal, "files": [format!("{name}.txt")],
                   "check": format!("sh check.sh {name}")})
        };
        let plan = json!({"tasks": [part("a", GOAL), part("b", "Write b.txt.")]});
        let work = move |body: &Value, _: u32| {
            if has_tool(body, "ProposePlan") {
                return Reply::tool_calls(&[("p1", "ProposePlan", plan.clone())]);
            }
            if has_tool(body, "ReportFindings") {
                let nothing = json!({"findings": [], "summary": "Fine."});
                return Reply::tool_calls(&[("f1", "ReportFindings", nothing)]);
            }
            let all: String =
                body["messages"].as_array().unwrap().iter().map(|message| text_of(message) + "\n").collect();
            if all.contains("# Your part: b\n") {
                return if is_result(body) { Reply::text("Done.") } else { writes(0, "b.txt", "good\n") };
            }
            let n = count.fetch_add(1, Ordering::Relaxed);
            for text in ORDERS.iter().filter(|text| !all.contains(**text)) {
                lock(&found).push(format!("request {n} of the worker lacks {text:?}"));
            }
            // The instructions of the project stand there once, and don't take the room of its words.
            if all.matches(PROJECT).count() != 1 {
                lock(&found)
                    .push(format!("request {n} has the instructions {} times", all.matches(PROJECT).count()));
            }
            steps(&all, n)
        };
        let (stage, seen) = provider(Habits::of(window), &[], work).await;
        stage.write("check.sh", "grep -q good $1.txt || { cat log.txt; exit 1; }\n");
        stage.write("log.txt", &prose(7, 6_000));
        stage.write("AGENTS.md", &format!("{PROJECT}\n{}", prose(8, 1_000)));
        let mut person = Person::at(&stage, &[]);
        let is_step = |event: &Value, steps: &[&str]| {
            event["type"] == "swarm" && steps.iter().any(|step| event["step"] == *step)
        };
        let job = json!({"type": "swarm", "order": "plan", "job": job, "options": {"budget_usd": 500.0}});
        person.send(&job.to_string()).await;
        let plan = person.wait("a plan", |event| is_step(event, &["proposed"])).await["plan"].clone();
        person.send(&json!({"type": "swarm", "order": "start", "plan": plan}).to_string()).await;
        let end = person.wait("the end", |event| is_step(event, &["finished", "paused"])).await;

        let events = person.leave().await;
        let count = |step: &str| events.iter().filter(|event| event["step"] == step).count();
        let mut problems = std::mem::take(&mut *lock(&problems));
        let all = problems.len();
        problems.truncate(4);
        if all > 4 {
            problems.push(format!("and {} more", all - 4));
        }
        if (count("task_landed"), &end["step"]) != (2, &json!("finished")) {
            problems.push(format!(
                "{} landed, {} went back, {end}",
                count("task_landed"),
                count("task_returned")
            ));
        }
        let seen = lock(&seen);
        if seen.refused > 0 {
            problems.push(format!("{} requests were refused", seen.refused));
        }
        problems.extend(seen.wrong.first().cloned());
        (problems, seen.summaries, asked.load(Ordering::Relaxed))
    }

    /// The third to try it: the check failed for the one before, twice, so what that printed stands behind the
    /// orders. Then forty long drafts before the right one, for a job of some pages.
    async fn that_fills_up(window: u64) -> Problems {
        let steps = move |_: &str, n: u32| match n {
            1 | 2 | 44 => Reply::text("Done."),
            43 => writes(n, "a.txt", "good\n"),
            _ => writes(n, "a.txt", &format!("bad\n{}", prose(n.into(), window / 15))),
        };
        let job = format!("Write all.\n{}\nThat is all.", prose(99, 4_000));
        let (mut problems, summaries, asked) = swarm(window, &job, Box::new(steps)).await;
        if summaries < 2 || asked != 45 {
            problems.push(format!("{summaries} summaries and {asked} steps are no full window"));
        }
        problems
    }
    in_windows!(that_fills_up, "a worker fills up", of_32k = 32_000, of_128k = 128_000, of_200k = 200_000);

    /// A job that is longer than the window. Everybody gets its start and its end, and the worker its
    /// orders, whole.
    async fn with_a_job_as_long_as_the_window(window: u64) -> Problems {
        let steps =
            |_: &str, n: u32| if n == 0 { writes(n, "a.txt", "good\n") } else { Reply::text("Done.") };
        let job = format!("Write all.\n{}\nThat is all.", prose(99, window * 5 / 4));
        swarm(window, &job, Box::new(steps)).await.0
    }
    in_windows!(
        with_a_job_as_long_as_the_window,
        "a worker with a long job",
        of_32k = 32_000,
        of_200k = 200_000
    );
}
