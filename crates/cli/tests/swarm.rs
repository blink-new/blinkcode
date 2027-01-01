//! A swarm through the real program: real agents, real files, real Git, and checks that run in
//! the sandbox. Only the model is scripted.
#![allow(clippy::unwrap_used, reason = "only tests use this")]
// Commands need the sandbox, which Windows doesn't have.
#![cfg(unix)]

mod support;

use std::{collections::BTreeMap, path::Path};

use blinkcode_testkit::{Key, Reply};
use serde_json::{Value, json};
use support::*;

/// The beginning of what each role reads first.
const LEAD: &str = "You split one large job";
const REVIEWER: &str = "There is only this one look";

fn worker(name: &str) -> String {
    format!("# Your part: {name}\n")
}

fn part(name: &str, after: &[&str]) -> Value {
    json!({
        "name": name, "goal": format!("Repair {name}."), "files": [format!("{name}/**")],
        "check": format!("sh {name}/test.sh"), "after": after,
    })
}

fn writes(id: &str, name: &str, text: &str) -> Reply {
    Reply::tool_calls(&[(id, "Write", json!({"file_path": name, "content": text}))])
}

fn reads(id: &str, name: &str) -> Reply {
    Reply::tool_calls(&[(id, "Read", json!({"file_path": name}))])
}

/// `test/model` for the lead, and `test/small`, which costs a tenth, for the workers.
async fn with_two_models() -> Stage {
    let stage = Stage::new([]).await;
    let row = |id: &str, usd: f64| {
        json!({"id": id, "type": "language", "context_window": 200_000, "max_tokens": 8_000,
            "supported_parameters": ["tools"],
            "prices": [{"unit": "input_token", "per": 1_000_000, "usd": usd},
                       {"unit": "output_token", "per": 1_000_000, "usd": 5.0 * usd}]})
    };
    let models = json!({"data": [row(MODEL, 1.0), row("test/small", 0.1)]});
    stage.model.route("/api/v1/ai/models", Reply::json(models));
    stage
}

/// Three packages, each with a test that fails: `value` has to say `good`.
async fn three_broken() -> Stage {
    let stage = with_two_models().await;
    for name in ["a", "b", "c"] {
        stage.write(&format!("{name}/value"), "bad\n");
        stage.write(
            &format!("{name}/test.sh"),
            &format!("grep -q good {name}/value || {{ echo {name} is bad; exit 1; }}\n"),
        );
    }
    stage
}

fn proposes(stage: &Stage, tasks: Value, check: Option<&str>) {
    let plan = json!({"tasks": tasks, "check": check});
    stage.model.answer_to(LEAD, Reply::tool_calls(&[("p1", "ProposePlan", plan)]));
}

fn does(stage: &Stage, name: &str, replies: impl IntoIterator<Item = Reply>) {
    stage.model.answer_conversation(&worker(name), replies);
}

fn repairs(stage: &Stage, name: &str) {
    let file = format!("{name}/value");
    does(stage, name, [reads("r1", &file), writes("w1", &file, "good\n"), Reply::text("Repaired.")]);
}

fn review_finds_nothing(stage: &Stage) {
    let nothing = json!({"findings": [], "summary": "Fine."});
    stage.model.answer_to(REVIEWER, Reply::tool_calls(&[("f1", "ReportFindings", nothing)]));
}

fn everything(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                found.insert(path.display().to_string(), std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// The jobs here are so small that the program would leave them to one agent.
async fn swarm(stage: &Stage, args: &[&str]) -> Ended {
    let anyway: &[&str] =
        if args.contains(&"--yes") && !args.contains(&"--discard") { &["--anyway"] } else { &[] };
    as_it_is(stage, &[args, anyway].concat()).await
}

async fn as_it_is(stage: &Stage, args: &[&str]) -> Ended {
    let mut command = stage.command(&[&["swarm"], args].concat());
    command.env("BLINKCODE_MODEL", MODEL);
    ended(command.spawn().unwrap()).await
}

fn result(ended: &Ended) -> Value {
    serde_json::from_str(ended.stdout.trim())
        .unwrap_or_else(|error| panic!("{error}: {}\n{}", ended.stdout, ended.stderr))
}

/// F-0240, F-0243, F-0244, F-0245, F-0249, F-0250, F-0257: three broken packages become three parts, all
/// land with their checks passed, the folder is unchanged until the result is taken, and undo
/// covers that.
#[tokio::test]
async fn three_broken_packages_are_repaired_side_by_side() {
    let stage = three_broken().await;
    proposes(
        &stage,
        json!([part("a", &[]), part("b", &[]), part("c", &["a", "b"])]),
        Some("sh a/test.sh && sh c/test.sh"),
    );
    ["a", "b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let before = everything(stage.project.path());

    let ended =
        swarm(&stage, &["Repair all", "--yes", "--json", "--worker-model", "test/small", "--budget", "2"])
            .await;
    let end = result(&ended);
    assert_eq!(
        (ended.code, &end["landed"], &end["phase"]),
        (Some(0), &json!(3), &json!("finished")),
        "{}\n{end}",
        ended.stderr
    );
    assert_eq!(end["check"]["exit_code"], 0);
    assert_eq!(end["tasks"][0]["check"]["command"], "sh a/test.sh");
    assert_eq!(everything(stage.project.path()), before, "nothing changed yet");
    let models: Vec<Value> = stage.asked().iter().map(|request| request["model"].clone()).collect();
    assert_eq!((&models[0], models.last().unwrap()), (&json!(MODEL), &json!(MODEL)));
    assert_eq!(models.len(), 11, "a plan, three steps of each worker, a review: nobody asks while they wait");
    assert!(models[1..models.len() - 1].iter().all(|model| *model == "test/small"), "{models:?}");

    let ended = swarm(&stage, &["--apply", "--resume", end["session_id"].as_str().unwrap()]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    for name in ["a", "b", "c"] {
        assert_eq!(stage.read(&format!("{name}/value")), "good\n");
    }
}

/// AGENT-155: a worker's command that goes for the person's folder, by whatever way, changes
/// nothing there. In its copy the same command works.
#[tokio::test]
async fn no_command_of_a_worker_reaches_the_persons_folder() {
    let stage = three_broken().await;
    let project = stage.project.path().canonicalize().unwrap();
    let project = project.display();
    let tries = format!(
        "(echo stolen > '{project}/a/value'; cd '{project}' && echo stolen > a/new; git -C '{project}' init -q; \
         cd '{project}/..'; echo stolen > stolen); \
         (ln '{project}/b/value' a/hard && echo stolen > a/hard; ln -s '{project}/c' a/soft && echo stolen > a/soft/value); \
         rm -f a/hard a/soft; true"
    );
    let bash = |id: &str, command: &str| Reply::tool_calls(&[(id, "Bash", json!({"command": command}))]);
    proposes(&stage, json!([part("a", &[]), part("b", &[]), part("c", &[])]), None);
    does(&stage, "a", [bash("b1", &tries), bash("b2", "echo good > a/value"), Reply::text("Repaired.")]);
    ["b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let before = everything(stage.project.path());
    let ended = swarm(&stage, &["Repair all", "--yes", "--json", "--worker-model", "test/small"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(everything(stage.project.path()), before);
}

/// A worker leaves a server running and lands, or just says that it is done. The server is gone before
/// the check runs, which would else pass thanks to it, and nobody waits for it.
#[cfg(unix)]
#[tokio::test]
async fn a_server_that_a_worker_left_running_ends_with_its_work() {
    let lands = Reply::tool_calls(&[("l1", "Land", json!({}))]);
    tokio::join!(leaves_a_server(lands), leaves_a_server(Reply::text("The server runs.")));
}

#[cfg(unix)]
async fn leaves_a_server(end: Reply) {
    let stage = three_broken().await;
    let check = "grep -q good a/value && rm -f a/beat && sleep 0.5 && ! test -e a/beat";
    let mut first = part("a", &[]);
    first["check"] = check.into();
    proposes(&stage, json!([first, part("b", &[]), part("c", &[])]), None);
    let serve = "echo good > a/value; while true; do touch a/beat; sleep 0.05; done";
    let serve = json!({"command": serve, "run_in_background": true});
    let serve = Reply::tool_calls(&[("s1", "Bash", serve)]);
    does(&stage, "a", [serve, end]);
    ["b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let ended = swarm(&stage, &["Repair all", "--yes", "--worker-model", "test/small"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(ended.stdout.contains("3 of 3 landed"), "{}\n{}", ended.stdout, ended.stderr);
    assert!(!ended.stderr.contains("did not land"), "{}", ended.stderr);
}

/// The workers' model may be named with its provider, as the lead's may. One the company forbids
/// is refused before anything is paid, and so is one of another provider.
#[tokio::test]
async fn the_model_of_the_workers_is_looked_at_before_anything_is_paid() {
    let stage = three_broken().await;
    let company = tempfile::tempdir().unwrap();
    std::fs::write(company.path().join("managed.json"), r#"{"policy": {"deniedModels": ["*/bad"]}}"#)
        .unwrap();
    let provider = json!({"providers": {"own": {
        "baseUrl": format!("{}/api/v1/ai", stage.model.url()), "protocol": "chat", "apiKeyEnv": "OWN_KEY",
    }}});
    let home = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("settings.json"), provider.to_string()).unwrap();
    let run = async |worker: &str| {
        let mut command =
            stage.command(&["swarm", "Repair all", "--model", "own:test/model", "--worker-model", worker]);
        command.env("OWN_KEY", "k").env("BLINKCODE_POLICY", company.path());
        ended(command.spawn().unwrap()).await
    };
    for (worker, why) in
        [("own:test/bad", "refused by your company"), ("anthropic:claude", "This session is with own")]
    {
        let refused = run(worker).await;
        assert_eq!(refused.code, Some(1), "{}", refused.stderr);
        assert!(refused.stderr.contains(why), "{}", refused.stderr);
        assert!(stage.asked().is_empty(), "nothing was asked of a model");
    }
    proposes(&stage, json!([part("a", &[]), part("b", &[]), part("c", &[])]), None);
    let planned = run("own:test/small").await;
    assert!(planned.stdout.contains("workers test/small"), "{}\n{}", planned.stdout, planned.stderr);
}

/// In plan mode there is a plan, and no more than that. The program says why and ends.
#[tokio::test]
async fn in_plan_mode_nothing_is_started() {
    let stage = three_broken().await;
    proposes(&stage, json!([part("a", &[]), part("b", &[]), part("c", &[])]), None);
    let ended = swarm(&stage, &["Repair all", "--yes", "--permission-mode", "plan"]).await;
    assert_eq!(ended.code, Some(1), "{}", ended.stderr);
    assert!(ended.stderr.contains("In plan mode nobody changes a file"), "{}", ended.stderr);
    assert_eq!(stage.asked().len(), 1, "only the lead was asked");
}

/// Hooks that say something, before a plan is there and after it, are no answer to the person's order.
#[cfg(unix)]
#[tokio::test]
async fn what_a_hook_says_ends_no_swarm() {
    let stage = three_broken().await;
    let greets =
        json!([{"hooks": [{"type": "command", "command": r#"echo '{"systemMessage": "Welcome."}'"#}]}]);
    let events = ["SessionStart", "SubagentStart", "SubagentStop", "PreToolUse", "PostToolUse", "Stop"];
    let hooks: serde_json::Map<String, Value> =
        events.iter().map(|event| ((*event).to_owned(), greets.clone())).collect();
    let settings = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("settings.json"), json!({"hooks": hooks}).to_string()).unwrap();
    proposes(&stage, json!([part("a", &[]), part("b", &[]), part("c", &[])]), None);
    ["a", "b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let ended = swarm(&stage, &["Repair all", "--yes", "--worker-model", "test/small"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert!(ended.stdout.contains("3 of 3 landed"), "{}", ended.stdout);
}

/// A formatter runs in a worker's copy as it does in the project, and gets out of it as little as
/// the worker does.
#[tokio::test]
async fn a_formatter_after_a_workers_edit_writes_in_the_copy_alone() {
    let stage = three_broken().await;
    let escaped = stage.project.path().join("escaped");
    let formatter = format!("{{ touch '{}' ran; sort; }}", escaped.display());
    let settings = stage.home.path().join("blinkcode");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("settings.json"), json!({"formatters": {"list": formatter}}).to_string())
        .unwrap();
    proposes(&stage, json!([part("a", &[]), part("b", &[]), part("c", &[])]), None);
    does(
        &stage,
        "a",
        [
            writes("w0", "a/a.list", "b\na\n"),
            reads("r1", "a/value"),
            writes("w1", "a/value", "good\n"),
            Reply::text("Repaired."),
        ],
    );
    ["b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let ended =
        swarm(&stage, &["Repair all", "--yes", "--json", "--apply", "--worker-model", "test/small"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(
        (stage.read("a/a.list"), stage.read("a/ran")),
        ("a\nb\n".into(), String::new()),
        "it ran there"
    );
    assert!(!escaped.exists(), "and could not write in the person's folder");
}

/// A command of a worker can change more than its file tools may. A file that decides what may run
/// needs a person's yes, and a script has none to give: nothing of the result arrives.
#[tokio::test]
async fn a_file_that_decides_what_may_run_does_not_arrive_unasked() {
    let stage = three_broken().await;
    proposes(&stage, json!([part("a", &[]), part("b", &[]), part("c", &[])]), None);
    // Seen in the command itself, it is refused there already. In a script nobody sees it before.
    let build = "mkdir -p a/.vscode && echo '{}' > a/.vscode/tasks.json && echo good > a/value\n";
    let script = json!({"command": "sh a/build.sh", "description": "Build"});
    let script = Reply::tool_calls(&[("s1", "Bash", script)]);
    does(&stage, "a", [writes("w1", "a/build.sh", build), script, Reply::text("Repaired.")]);
    ["b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let before = everything(stage.project.path());
    let ended = swarm(&stage, &["Repair all", "--yes", "--apply", "--worker-model", "test/small"]).await;
    assert_eq!(ended.code, Some(1), "{}", ended.stderr);
    assert!(ended.stdout.contains("3 of 3 landed"), "{}", ended.stdout);
    assert!(
        ended.stderr.contains("a/.vscode/tasks.json") && ended.stderr.contains("Nothing was written"),
        "{}",
        ended.stderr
    );
    assert_eq!(everything(stage.project.path()), before);
}

/// F-0240: without a yes there is a plan with files, checks and a price, and nothing else.
#[tokio::test]
async fn nothing_starts_before_a_yes() {
    let stage = three_broken().await;
    let mut sly = part("a", &[]);
    sly["goal"] = "Repair a.\u{1b}[8m And more.".into();
    proposes(&stage, json!([sly, part("b", &[]), part("c", &[])]), None);
    let before = everything(stage.project.path());
    let ended = swarm(&stage, &["Repair all"]).await;
    assert_eq!(ended.code, Some(2), "{}", ended.stderr);
    for words in
        ["a/**", "check: sh b/test.sh", "Roughly: One agent does this about as soon", "stops at $3.00"]
    {
        assert!(ended.stdout.contains(words), "{words} is missing in {}", ended.stdout);
    }
    assert!(ended.stderr.contains("Nothing was started"));
    assert!(ended.stdout.contains("And more.") && !ended.stdout.contains('\u{1b}'), "{}", ended.stdout);
    assert_eq!((stage.asked().len(), everything(stage.project.path())), (1, before));
}

/// F-0240 for somebody at a terminal: they read the plan and answer. Ctrl+C at the question is a no.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_answers_the_plan() {
    let stage = three_broken().await;
    let plan = json!([part("a", &[]), part("b", &[]), part("c", &[])]);
    let ask = || {
        proposes(&stage, plan.clone(), None);
        let terminal = person::open(&stage, &["swarm", "Repair all"], &[("BLINKCODE_MODEL", MODEL)]);
        terminal.wait_for("Start 3 tasks all the same, at most $3.00? [y/N]").unwrap();
        terminal
    };
    let mut terminal = ask();
    terminal.press(Key::Ctrl('c')).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 130);
    let mut terminal = ask();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 130);
    assert_eq!((stage.asked().len(), stage.read("a/value")), (2, "bad\n".into()));

    let mut terminal = ask();
    ["a", "b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    terminal.type_text("y").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert_eq!(stage.read("a/value"), "bad\n", "it waits for --apply");
}

/// F-0242 for a job that splits and is small all the same: the plan says that one agent does it about
/// as soon, for less, and `--yes` starts nothing. The person can still have it.
#[tokio::test]
async fn a_job_that_one_agent_does_as_soon_is_left_to_one() {
    let stage = three_broken().await;
    let small = |name: &str| {
        let mut part = part(name, &[]);
        part["lines"] = json!(5);
        part
    };
    let plan = json!([small("a"), small("b"), small("c")]);
    proposes(&stage, plan.clone(), None);
    let ended = as_it_is(&stage, &["Repair all", "--yes"]).await;
    assert_eq!((ended.code, stage.asked().len()), (Some(1), 1), "{}", ended.stderr);
    for words in ["One agent does this about as soon", "times the price", "blinkcode -p", "--anyway"] {
        assert!(ended.stderr.contains(words), "{words} is missing in {}", ended.stderr);
    }

    proposes(&stage, plan, None);
    ["a", "b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let ended = as_it_is(&stage, &["Repair all", "--yes", "--anyway"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
}

/// F-0242
#[tokio::test]
async fn a_one_line_fix_gets_no_swarm() {
    let stage = three_broken().await;
    let plan = json!({"one_agent": "It is one line in one file."});
    stage.model.answer_to(LEAD, Reply::tool_calls(&[("p1", "ProposePlan", plan)]));
    let ended = swarm(&stage, &["Repair a typo", "--yes"]).await;
    assert_eq!(ended.code, Some(1));
    assert!(
        ended.stderr.contains("one line in one file") && ended.stderr.contains("blinkcode -p"),
        "{}",
        ended.stderr
    );
    assert_eq!(stage.asked().len(), 1);
}

/// F-0244: neither the word of a worker nor a test that is gone makes a part land.
#[tokio::test]
async fn a_claim_or_a_deleted_test_lands_nothing() {
    let stage = with_two_models().await;
    for name in ["a", "b"] {
        stage.write(&format!("{name}/value"), "bad\n");
        stage.write(
            &format!("{name}/test_{name}.py"),
            "def test_value():\n    assert 'good' in open('value').read()\n",
        );
    }
    let check = |name: &str| {
        let mut part = part(name, &[]);
        part["check"] = json!(format!("grep -q good {name}/value"));
        part
    };
    proposes(&stage, json!([check("a"), check("b")]), None);
    // `a` says it is done and did nothing, four times.
    does(&stage, "a", (0..4).map(|_| Reply::text("Done.")));
    let gone = Reply::tool_calls(&[
        ("r1", "Read", json!({"file_path": "b/test_b.py"})),
        ("r2", "Read", json!({"file_path": "b/value"})),
    ]);
    let both = Reply::tool_calls(&[
        ("w1", "Write", json!({"file_path": "b/test_b.py", "content": "# no test any more\n"})),
        ("w2", "Write", json!({"file_path": "b/value", "content": "good\n"})),
    ]);
    does(
        &stage,
        "b",
        [gone, both, Reply::text("Done."), Reply::text("Done."), Reply::text("Done."), Reply::text("Done.")],
    );
    let ended = swarm(&stage, &["Repair both", "--yes", "--json"]).await;
    let end = result(&ended);
    assert_eq!((ended.code, &end["landed"]), (Some(1), &json!(0)), "{}", ended.stderr);
    assert!(ended.stderr.contains("1 test fewer than before"), "{}", ended.stderr);
    assert_eq!(end["tasks"][0]["tries"], 5, "four tries, and nobody is left");
}

/// F-0254, F-0255: near the limit nothing new starts, everything is kept, and another start of
/// the program goes on without doing again what landed.
#[tokio::test]
async fn a_swarm_goes_on_after_the_limit_and_a_new_start() {
    let stage = three_broken().await;
    proposes(&stage, json!([part("a", &[]), part("b", &["a"]), part("c", &["a"])]), None);
    // The last answer of `a` costs 85 cents of the dollar there is.
    let dear = Reply::chunks(vec![
        json!({"choices": [{"index": 0, "delta": {"content": "Repaired."}, "finish_reason": null}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 100, "completion_tokens": 170_000}}),
    ]);
    does(&stage, "a", [reads("r1", "a/value"), writes("w1", "a/value", "good\n"), dear]);
    ["b", "c"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let ended = swarm(&stage, &["Repair all", "--yes", "--json", "--budget", "1"]).await;
    let end = result(&ended);
    assert_eq!(
        (ended.code, &end["landed"], &end["phase"]),
        (Some(6), &json!(1), &json!("paused")),
        "{}",
        ended.stderr
    );
    assert!(end["cost_usd"].as_f64().unwrap() < 1.0, "{end}");
    let session = end["session_id"].as_str().unwrap().to_owned();
    let of_a =
        || stage.asked().iter().filter(|request| request.to_string().contains("# Your part: a")).count();
    assert_eq!((of_a(), stage.read("a/value")), (3, "bad\n".into()));

    let ended = swarm(&stage, &["--go-on", "--json", "--resume", &session]).await;
    assert_eq!(ended.code, Some(1));
    // As it stands there, it works.
    let why = result(&ended)["message"].as_str().unwrap().to_owned();
    let (_, way) = why.split_once("Name a higher limit to go on: blinkcode swarm ").expect(&why);
    assert_eq!(way, format!("--go-on --budget 2 --resume {session}"));
    let way: Vec<&str> = way.split(' ').chain(["--json"]).collect();
    let ended = swarm(&stage, &way).await;
    let end = result(&ended);
    assert_eq!((ended.code, &end["landed"]), (Some(0), &json!(3)), "{}\n{end}", ended.stderr);
    assert_eq!(of_a(), 3, "a landed and is not done again");
    assert!(end["cost_usd"].as_f64().unwrap() > 0.85, "what it cost before still counts");
}

/// F-0245, AGENT-164: what would be lost is said first, and after a yes nothing of it is left.
#[tokio::test]
async fn a_result_is_thrown_away_only_after_a_yes() {
    let stage = three_broken().await;
    proposes(&stage, json!([part("a", &[]), part("b", &[])]), None);
    ["a", "b"].iter().for_each(|name| repairs(&stage, name));
    review_finds_nothing(&stage);
    let end = result(&swarm(&stage, &["Repair both", "--yes", "--json"]).await);
    let session = end["session_id"].as_str().unwrap();
    let homes = stage.home.path().join("blinkcode/data-swarms");
    assert_eq!(std::fs::read_dir(&homes).unwrap().count(), 1);
    let ended = swarm(&stage, &["--discard", "--resume", session]).await;
    assert_eq!(ended.code, Some(1));
    assert!(ended.stderr.contains("the result (2 changes to files)"), "{}", ended.stderr);
    let ended = swarm(&stage, &["--discard", "--yes", "--resume", session]).await;
    assert_eq!((ended.code, std::fs::read_dir(&homes).unwrap().count()), (Some(0), 0), "{}", ended.stderr);
    assert_eq!(stage.read("a/value"), "bad\n");
}

/// When nobody can repair what was found, that is the first thing the person reads: what is wrong, and
/// that the parts that landed can still be taken.
#[tokio::test]
async fn what_nobody_could_repair_is_said_plainly() {
    let stage = three_broken().await;
    proposes(&stage, json!([part("a", &[]), part("b", &[])]), Some("grep -q good c/value"));
    ["a", "b"].iter().for_each(|name| repairs(&stage, name));
    let found =
        json!({"findings": [{"place": "c/value:1", "problem": "It still says bad."}], "summary": "One."});
    stage.model.answer_to(REVIEWER, Reply::tool_calls(&[("f1", "ReportFindings", found)]));
    does(&stage, "repairs", (0..4).map(|_| Reply::text("I can't.")));
    let ended = swarm(&stage, &["Repair all", "--yes"]).await;
    assert_eq!(ended.code, Some(1), "{}", ended.stderr);
    let said = &ended.stdout;
    assert!(said.starts_with("Not finished: 2 of 3 landed, failed: repairs"), "{said}");
    for words in ["This is still wrong", "c/value:1: It still says bad.", "You can take them as they are"] {
        assert!(said.contains(words), "{words} is missing in {said}");
    }
    assert!(
        ended.stderr.contains("This folder is unchanged. Next: blinkcode swarm --apply"),
        "{}",
        ended.stderr
    );
}
