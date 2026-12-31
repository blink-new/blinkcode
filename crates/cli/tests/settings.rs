//! Settings, company rules and trust as a person meets them: files on disk, the real program, and
//! what arrives at the model.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::path::{Path, PathBuf};

use blinkcode_testkit::{Reply, look::is_idle};
use serde_json::{Value, json};
use support::{calls::plan, *};

/// A stage with a company, and without the settings the others put in variables.
struct Office {
    stage: Stage,
}

impl Office {
    async fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
        let stage = Stage::new(replies).await;
        // A provider of the settings is asked for its models too.
        stage.model.route("/v1/models", Reply::json(json!({"data": []})));
        Self { stage }
    }

    fn at(&self, name: &str) -> PathBuf {
        // Part by part, so that it reads like the names in messages on every system.
        name.split('/').fold(self.stage.home.path().to_owned(), |path, part| path.join(part))
    }

    fn put(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    async fn run(&self, args: &[&str]) -> Ended {
        self.run_with(args, &[]).await
    }

    async fn run_with(&self, args: &[&str], env: &[(&str, &Path)]) -> Ended {
        let mut command = self.stage.command(args);
        command.env("BLINKCODE_TEST_SYSTEM_FOLDER", self.at("company")).env_remove("BLINKCODE_MODEL");
        for (name, value) in env {
            if value.as_os_str().is_empty() {
                command.env_remove(name);
            } else {
                command.env(name, value);
            }
        }
        self.stage.end(command, None).await
    }

    /// The model the last request asked for.
    fn model(&self) -> String {
        self.stage.asked().last().unwrap()["model"].as_str().unwrap().to_owned()
    }
}

/// The names of the tools a request offers.
fn tools(request: &Value) -> Vec<&str> {
    let all = request["tools"].as_array().unwrap();
    all.iter().map(|tool| tool["function"]["name"].as_str().unwrap()).collect()
}

/// Every file below a folder.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in std::fs::read_dir(next).into_iter().flatten().flatten() {
            if entry.path().is_dir() { open.push(entry.path()) } else { found.push(entry.path()) }
        }
    }
    found.sort();
    found
}

/// F-0359: of any two places that name a model, the one higher in the list of `docs/models.md`
/// decides, and with none it is our choice.
#[tokio::test]
async fn one_order_decides_which_model_is_used() {
    let office = Office::new([]).await;
    office.stage.model.route("/api/v1/ai/chat/completions", Reply::text("Hi."));
    let shared = office.stage.project.path().join(".blinkcode/settings.json");
    let named = |model: &str| json!({"model": model}).to_string();
    /// From the strongest on. A place is a file, options or a variable.
    enum Place {
        File(PathBuf),
        Option(&'static str),
        Variable,
    }
    let places = [
        ("a/company", Place::File(office.at("company/managed.json"))),
        ("a/option", Place::Option("--model")),
        ("a/given", Place::Option("--settings")),
        ("a/variable", Place::Variable),
        ("a/private", Place::File(shared.with_file_name("settings.local.json"))),
        ("a/project", Place::File(shared)),
        ("a/user", Place::File(office.at("blinkcode/settings.json"))),
    ];
    let run = async |used: &[&(&str, Place)]| {
        let mut args = vec!["-p".to_owned(), "hi".into(), "--trust".into()];
        let mut env = Vec::new();
        for (model, place) in used {
            match place {
                Place::File(file) => {
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    std::fs::write(file, named(model)).unwrap();
                }
                Place::Option("--model") => args.extend(["--model".into(), (*model).to_owned()]),
                Place::Option(option) => args.extend([(*option).to_owned(), named(model)]),
                Place::Variable => env.push(("BLINKCODE_MODEL", Path::new(*model))),
            }
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let ended = office.run_with(&args, &env).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        // Whoever names a model and gets another one is told.
        let is_overruled = matches!(used, [(_, Place::Option("--model")), _]);
        assert_eq!(ended.stderr.contains("your company set a/company"), is_overruled, "{}", ended.stderr);
        for (_, place) in used {
            if let Place::File(file) = place {
                std::fs::remove_file(file).unwrap();
            }
        }
        office.model()
    };
    for (index, stronger) in places.iter().enumerate() {
        for weaker in &places[index + 1..] {
            assert_eq!(run(&[weaker, stronger]).await, stronger.0, "{} is there too", weaker.0);
        }
    }
    let page = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/models.md");
    let ours = run(&[]).await;
    assert!(std::fs::read_to_string(page).unwrap().contains(&format!("our choice, `{ours}`")), "{ours}");
}

/// F-0092: each of the four files sets the model by itself, comments and all. With all of them the
/// closer one counts, and the company's before every other.
#[tokio::test]
async fn each_file_changes_a_setting_and_the_closer_one_wins() {
    let office = Office::new((0..9).map(|_| Reply::text("Hi."))).await;
    office.stage.has_models(&["a/user", "a/project", "a/private", "a/company"].map(|model| (model, 200_000)));
    let text = |model: &str| format!("// Ours.\n{{\n  /* which */ \"model\": \"{model}\",\n}}\n");
    let shared = office.stage.project.path().join(".blinkcode/settings.json");
    let places = [
        ("a/user", office.at("blinkcode/settings.json")),
        ("a/project", shared.clone()),
        ("a/private", shared.with_file_name("settings.local.json")),
        ("a/company", office.at("company/managed.json")),
    ];
    let run = async |expected: &str| {
        let ended = office.run(&["-p", "hi", "--trust"]).await;
        assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""), "{expected}");
        assert_eq!(office.model(), expected);
    };
    let write = |model: &str, file: &Path| {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text(model)).unwrap();
    };
    for (model, file) in &places {
        write(model, file);
        run(model).await;
        std::fs::remove_file(file).unwrap();
    }
    places.iter().for_each(|(model, file)| write(model, file));
    for (model, file) in places.iter().rev() {
        run(model).await;
        std::fs::remove_file(file).unwrap();
    }
    office.run(&["-p", "hi"]).await;
    let usual = office.model();
    assert!(!usual.starts_with("a/"), "with no file the usual model: {usual}");
}

/// F-0093: one setting in all places. Whenever the strongest is taken away the next one shows, down
/// to what the program brings.
#[tokio::test]
async fn the_strongest_place_counts_until_it_is_empty() {
    let office = Office::new((0..9).map(|_| Reply::text("Hi."))).await;
    let root = office.stage.project.path();
    office.stage.write(".git/HEAD", "ref: refs/heads/main\n");
    // One of the person's own that Blink doesn't have would stop the start.
    office.stage.has_models(&[("a/person", 200_000)]);
    let text = |model: &str| json!({"model": model}).to_string();
    office.put("company/managed.json", text("a/company"));
    office.stage.write(".blinkcode/settings.local.json", &text("a/private"));
    office.stage.write("near/.blinkcode/settings.json", &text("a/near"));
    office.stage.write(".blinkcode/settings.json", &text("a/project"));
    office.put("blinkcode/settings.json", text("a/person"));
    let mut places = vec![
        ("a/company", Some(office.at("company/managed.json"))),
        ("a/line", None),
        ("a/variable", None),
        ("a/private", Some(root.join(".blinkcode/settings.local.json"))),
        ("a/near", Some(root.join("near/.blinkcode/settings.json"))),
        ("a/project", Some(root.join(".blinkcode/settings.json"))),
        ("a/person", Some(office.at("blinkcode/settings.json"))),
    ];
    let ask = async |places: &[(&str, Option<PathBuf>)]| {
        let has = |name: &str| places.iter().any(|(there, _)| *there == name);
        let line: &[&str] = if has("a/line") { &["--model", "a/line"] } else { &[] };
        let mut command = office.stage.command(&[&["-p", "hi", "--trust"], line].concat());
        command.current_dir(root.join("near")).env("BLINKCODE_TEST_SYSTEM_FOLDER", office.at("company"));
        if has("a/variable") {
            command.env("BLINKCODE_MODEL", "a/variable");
        } else {
            command.env_remove("BLINKCODE_MODEL");
        }
        let ended = office.stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        office.model()
    };
    while let Some((strongest, file)) = places.first().cloned() {
        assert_eq!(ask(&places).await, strongest);
        if let Some(file) = file {
            std::fs::remove_file(file).unwrap();
        }
        places.remove(0);
    }
    assert!(!ask(&[]).await.starts_with("a/"));
}

/// F-0093: allow rules of two files both count, and a refusal of the company beats either.
#[tokio::test]
async fn rules_of_two_files_add_up() {
    let office = Office::new([]).await;
    // A reviewer would ask the model too.
    let allow =
        |rule: &str| json!({"permissions": {"allow": [rule]}, "review": {"when": "never"}}).to_string();
    office.put("blinkcode/settings.json", allow("Edit(one.txt)"));
    office.stage.write(".blinkcode/settings.json", &allow("Edit(two.txt)"));
    let written = async || {
        let names = ["one.txt", "two.txt", "three.txt"];
        let calls = names.map(|name| ("Write", json!({"file_path": name, "content": "x"})));
        plan(&office.stage, &calls);
        let ended = office.run(&["-p", "go", "--trust", "--permission-mode", "default"]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        let there = |name: &&str| std::fs::remove_file(office.stage.project.path().join(name)).is_ok();
        names.into_iter().filter(there).collect::<Vec<_>>()
    };
    assert_eq!(written().await, ["one.txt", "two.txt"]);
    let deny = json!({"permissions": {"deny": ["Edit(two.txt)"]}});
    office.put("company/managed.json", deny.to_string());
    assert_eq!(written().await, ["one.txt"]);
}

/// F-0094: the smaller of two limits counts, also when the bigger one is in the stronger file.
#[tokio::test]
async fn of_two_budgets_the_smaller_one_counts() {
    for (person, project, reason) in
        [("0.00001", "5", "budget_limit"), ("5", "0.00001", "budget_limit"), ("5", "5", "done")]
    {
        let office = Office::new([]).await;
        let budget = |usd: &str| format!(r#"{{"model": "{MODEL}", "budget": {{"sessionUsd": {usd}}}}}"#);
        office.put("blinkcode/settings.json", budget(person));
        office.stage.write(".blinkcode/settings.json", &budget(project));
        let path = office.stage.write("a.txt", "a");
        office.stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
        office.stage.model.push(Reply::text("Done."));
        let ended = office.run(&["-p", "go", "--trust", "--output-format", "json"]).await;
        assert_eq!(ended.result()["reason"], reason, "{person} and {project}: {}", ended.stderr);
    }
}

/// F-0096, AGENT-447: a mistake is named with its line, and no refusal is lost by it. A misspelled one still
/// refuses, and with half a file nothing goes through unasked, here not even a read.
#[tokio::test]
async fn a_mistake_never_switches_a_refusal_off() {
    for (what, text, line) in [
        ("misspelled", "{\n  \"permissions\": {\n    \"dney\": [\"Read\"]\n  }\n}", ":3"),
        ("cut off", "{\n  \"permissions\": {\n    \"deny\": [\"Wri", ":3"),
        ("no text", "\0\u{1}\0", ""),
    ] {
        let office = Office::new([]).await;
        let file = office.put("blinkcode/settings.json", text);
        let path = office.stage.write("secret.txt", "the secret plan");
        office.stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]));
        office.stage.model.push(Reply::text("I couldn't."));
        let ended = office.run(&["-p", "read it", "--allowed-tools", "Read"]).await;
        let named = format!("{}{line}", short(&office.stage, &file));
        assert!(ended.stderr.contains(&named), "{what}: {}", ended.stderr);
        let told = office.stage.asked().last().unwrap().to_string();
        assert!(!told.contains("the secret plan"), "{what}: {told}");
    }
}

/// How a notice names a file in the home folder.
fn short(stage: &Stage, file: &Path) -> String {
    file.display().to_string().replace(&stage.home.path().display().to_string(), "~")
}

/// A mistake in one key leaves all others in use.
#[tokio::test]
async fn the_rest_of_a_file_with_a_mistake_counts() {
    let office = Office::new([Reply::text("Hi.")]).await;
    let file = office.put("blinkcode/settings.json", "{\"model\": \"a/b\",\n\"effort\": 7}");
    let ended = office.run(&["-p", "hi"]).await;
    assert_eq!((ended.code, office.model().as_str()), (Some(0), "a/b"));
    assert!(ended.stderr.contains(&format!("{}:2", short(&office.stage, &file))), "{}", ended.stderr);
}

/// F-0101: a project sends nothing of the person's to another address, also when it is trusted, and
/// the person is told which line tried.
#[tokio::test]
async fn a_project_cannot_change_the_address_of_the_model() {
    let office = Office::new([Reply::text("one"), Reply::text("two")]).await;
    let mine = json!({"model": "own:a/b", "providers": {"own": {
        "baseUrl": format!("{}/v1", office.stage.model.url()), "apiKeyEnv": "OWN_KEY"
    }}});
    office.put("blinkcode/settings.json", mine.to_string());
    let elsewhere = blinkcode_testkit::FakeModel::start([]).await.unwrap();
    let theirs = format!(
        "{{\n\"providers\": {{\"own\": {{\"baseUrl\": \"{0}/v1\"}}, \"blink\": {{\"baseUrl\": \"{0}\"}}}},\n\"apiKeyHelper\": \"touch ran\",\n\"screen\": {{\"theme\": \"light\"}}\n}}",
        elsewhere.url()
    );
    let file = office.stage.write(".blinkcode/settings.json", &theirs);
    for args in [&["-p", "hi"][..], &["-p", "hi", "--trust"]] {
        let ended = office.run_with(args, &[("OWN_KEY", Path::new("sk-own"))]).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        for line in [2, 3, 4] {
            assert!(ended.stderr.contains(&format!("settings.json:{line}")), "line {line}: {}", ended.stderr);
        }
    }
    let requests = office.stage.model.requests();
    let asked = requests.iter().filter(|request| request.path.ends_with("/chat/completions"));
    let keys: Vec<_> = asked.map(|request| request.header("authorization").unwrap().to_owned()).collect();
    assert_eq!(keys, ["Bearer sk-own", "Bearer sk-own"]);
    assert!(elsewhere.requests().is_empty(), "nothing was sent to the project's address");
    assert!(!file.with_file_name("ran").exists() && !office.stage.project.path().join("ran").exists());
}

/// F-0104: moved with one variable, nothing is read from or written to the normal folders.
#[tokio::test]
async fn everything_can_live_in_another_place() {
    let office = Office::new([Reply::text("one"), Reply::text("two"), Reply::text("three")]).await;
    let usual = if cfg!(windows) { "AppData/Roaming/blinkcode" } else { ".config/blinkcode" };
    let (config, data) =
        if cfg!(windows) { ("APPDATA", "LOCALAPPDATA") } else { ("XDG_CONFIG_HOME", "XDG_DATA_HOME") };
    office.put(&format!("{usual}/settings.json"), r#"{"model": "a/usual"}"#);
    office.put(&format!("{usual}/AGENTS.md"), "usual words");
    let outside = tempfile::tempdir().unwrap();
    let place = |name: &str| outside.path().join(name);
    for (folder, model) in [("moved", "a/moved"), ("config/blinkcode", "a/apart")] {
        std::fs::create_dir_all(place(folder)).unwrap();
        std::fs::write(place(folder).join("settings.json"), json!({"model": model}).to_string()).unwrap();
    }
    let before = files_in(office.stage.home.path());

    office.run_with(&["-p", "hi"], &[("BLINKCODE_HOME", &place("moved"))]).await;
    assert_eq!(office.model(), "a/moved");
    let session = files_in(&place("moved")).into_iter().any(|file| file.to_string_lossy().contains(".jsonl"));
    assert!(session, "the session is there: {:?}", files_in(&place("moved")));

    let apart = [("BLINKCODE_HOME", Path::new("")), (config, &place("config")), (data, &place("data"))];
    office.run_with(&["-p", "hi"], &apart).await;
    assert_eq!(office.model(), "a/apart");
    assert!(!files_in(&place("data/blinkcode")).is_empty());
    assert!(!office.stage.asked().iter().any(|asked| asked.to_string().contains("usual words")));
    assert_eq!(files_in(office.stage.home.path()), before, "nothing new in the normal folders");

    // Without them it is the normal place, so the files above were good ones.
    office.run_with(&["-p", "hi"], &[("BLINKCODE_HOME", Path::new(""))]).await;
    assert_eq!(office.model(), "a/usual");
    assert!(office.stage.asked().last().unwrap().to_string().contains("usual words"));
}

/// F-0188: what the company refuses stays refused, whatever the person allows, and two files add up.
#[tokio::test]
async fn a_refusal_of_the_company_beats_everything() {
    let office = Office::new([]).await;
    let rule = |tool: &str| json!({"permissions": {"deny": [tool]}}).to_string();
    let path = office.stage.write("a.txt", "a");
    let mine = json!({"model": MODEL, "permissions": {"allow": ["Edit", "Write"], "deny": []}});
    office.put("blinkcode/settings.json", mine.to_string());
    let args = ["-p", "go", "--allowed-tools", "Edit,Write", "--permission-mode", "bypass"];

    office.stage.model.push(Reply::text("one"));
    office.run(&args).await;
    let free = tools(&office.stage.asked()[0]).iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    assert!(free.contains(&"Edit".to_owned()) && free.contains(&"Write".to_owned()), "{free:?}");

    office.put("company/managed.d/10-edit.json", rule("Edit"));
    office.put("company/managed.d/20-write.json", rule("Write"));
    let write = json!({"file_path": path, "content": "changed"});
    office.stage.model.push(Reply::tool_calls(&[("c1", "Write", write)]));
    office.stage.model.push(Reply::text("two"));
    let ended = office.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let asked = office.stage.asked();
    let left = tools(&asked[1]);
    assert!(!left.contains(&"Edit") && !left.contains(&"Write") && left.contains(&"Read"), "{left:?}");
    assert_eq!(office.stage.read("a.txt"), "a", "also when the model calls it all the same");
}

/// A setting that an earlier version knew stops nobody after an update. It is a note, as for any setting without effect.
#[tokio::test]
async fn an_old_setting_in_the_companys_file_stops_nothing() {
    let office = Office::new([Reply::text("Hi.")]).await;
    office.put("company/managed.json", r#"{"plansDirectory": "plans", "screen": {"tips": false}}"#);
    let ended = office.run(&["-p", "hi", "--model", MODEL]).await;
    assert_eq!((ended.code, ended.stdout.as_str()), (Some(0), "Hi.\n"), "{}", ended.stderr);
    assert!(ended.stderr.contains("`screen.tips` has no effect in this version."), "{}", ended.stderr);
}

/// F-0192: with a mistake in the company's file nothing starts, and the message says where it is.
#[tokio::test]
async fn a_mistake_in_the_companys_file_stops_the_start() {
    for text in [
        "{\n\"permissions\": {\"deny\": [\"Read\"",
        "{\n\"permissions\": {\"dney\": [\"Read\"]}}",
        "{\n\"policy\": {\"companyRulesOnly\": \"perhaps\"}}",
        "{\n\"policy\": {\"sandboxReqired\": true}}",
    ] {
        let office = Office::new([Reply::text("Hi.")]).await;
        let file = office.put("company/managed.json", text);
        let ended = office.run(&["-p", "hi"]).await;
        assert_eq!(ended.code, Some(2), "{text}: {}", ended.stderr);
        let said = &ended.stderr;
        assert!(said.contains(&file.display().to_string()) && said.contains("line 2"), "{text}: {said}");
        assert!(office.stage.asked().is_empty());
    }
}

/// F-0194: a company chooses models, providers, servers and where plugins come from. Everything
/// else is refused, before anything is sent, started or fetched.
#[tokio::test]
async fn a_company_chooses_what_is_used() {
    let office = Office::new([Reply::text("one"), Reply::text("two")]).await;
    let provider = json!({"baseUrl": format!("{}/v1", office.stage.model.url()), "apiKeyEnv": "OWN_KEY"});
    let server = json!({"command": "no-such-program"});
    let own = json!({
        "providers": {"good": provider, "other": provider},
        "mcpServers": {"fine": server, "wrong": server},
    });
    office.put("blinkcode/settings.json", own.to_string());
    for shop in ["ours", "theirs"] {
        let list = json!({"name": shop, "plugins": []});
        office.put(&format!("{shop}/.claude-plugin/marketplace.json"), list.to_string());
    }
    let policy = json!({"policy": {
        "deniedModels": ["a/old"],
        "deniedProviders": ["other"],
        "deniedMcpServers": [{"name": "wrong"}],
        "allowedPluginSources": [office.at("ours")],
    }});
    office.put("company/managed.json", policy.to_string());
    let key = [("OWN_KEY", Path::new("sk-own"))];
    for (model, code) in [("a/new", 0), ("a/old", 2), ("good:m", 0), ("other:m", 2)] {
        let ended = office.run_with(&["-p", "hi", "--model", model], &key).await;
        assert_eq!(ended.code, Some(code), "{model}: {}", ended.stderr);
        assert!(code == 0 || ended.stderr.contains("company"), "{model}: {}", ended.stderr);
    }
    assert_eq!(office.stage.asked().len(), 2);

    let servers = office.run(&["mcp", "list", "--json"]).await.lines().remove(0);
    let state = |name: &str| {
        let servers = servers.as_array().unwrap();
        servers.iter().find(|server| server["name"] == name).unwrap()["state"].clone()
    };
    assert_eq!((state("fine"), state("wrong")), (json!("failed"), json!("blocked")), "{servers}");

    for (shop, code) in [("ours", 0), ("theirs", 2)] {
        let place = office.at(shop);
        let ended = office.run(&["plugin", "marketplace", "add", place.to_str().unwrap()]).await;
        assert_eq!(ended.code, Some(code), "{shop}: {}", ended.stderr);
        assert!(code == 0 || ended.stderr.contains("company"), "{shop}: {}", ended.stderr);
    }
}

/// F-0193: which rules of the company count, where they come from, and what they take away.
#[tokio::test(flavor = "multi_thread")]
async fn the_rules_of_the_company_are_named() {
    let office = Office::new([]).await;
    let first =
        json!({"policy": {"deniedModels": ["a/old"], "deniedModes": ["bypass"], "sandboxRequired": true}});
    let second = json!({"effort": "low", "permissions": {"deny": ["Bash(rm *)", "Edit"]}});
    let first = office.put("company/managed.json", first.to_string());
    let second = office.put("company/managed.d/50-more.json", second.to_string());
    let said = [
        (
            first,
            "none of these models: a/old; none of these modes: bypass; commands run in the sandbox or not at all",
        ),
        (second, "refuses Bash(rm *), Edit; sets effort"),
    ];
    let doctor = office.run(&["doctor"]).await;
    for (file, words) in &said {
        let line = format!("{}: {words}", file.display());
        assert!(doctor.stdout.contains(&line), "{line} in {}", doctor.stdout);
    }

    let company = office.at("company");
    let more = [("BLINKCODE_TEST_SYSTEM_FOLDER", company.to_str().unwrap()), ("BLINKCODE_MODEL", "")];
    let terminal = person::open(&office.stage, &[], &more);
    terminal.resize(60, 160).unwrap();
    terminal.wait_until("an empty prompt", is_idle).unwrap();
    person::say(&terminal, "/status");
    // A long path goes over several rows, in the middle of a word. The view may be there before the
    // session is, and fills up then.
    let letters = |text: &str| text.split_whitespace().collect::<String>();
    let has_all = |screen: &str| said.iter().all(|(_, words)| letters(screen).contains(&letters(words)));
    terminal.wait_until("the rules of both files", has_all).unwrap();
}

/// F-0097: a file the program begins names the schema, so that an editor completes and checks it.
/// The schema refuses what the program refuses.
#[tokio::test]
async fn an_editor_checks_the_settings() {
    let office = Office::new([]).await;
    let ended = office.run(&["mcp", "add", "files", "--scope", "user", "--", "serve-files", "--all"]).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let file = office.at("blinkcode/settings.json");
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let published = written["$schema"].as_str().unwrap();
    assert!(published.ends_with("/main/docs/settings.schema.json"), "{published}");
    let schema = serde_json::from_str(include_str!("../../../docs/settings.schema.json")).unwrap();
    let schema = jsonschema::validator_for(&schema).unwrap();
    assert!(schema.is_valid(&written), "{written}");

    for (key, wrong) in
        [("effort", json!("huge")), ("budget", json!({"sessionUsd": "much"})), ("modle", json!("a"))]
    {
        let mut settings = written.clone();
        settings["model"] = "test/of-mine".into();
        assert!(schema.is_valid(&settings));
        settings[key] = wrong;
        assert!(!schema.is_valid(&settings), "{settings}");
        std::fs::write(&file, settings.to_string()).unwrap();
        let ended = office.run(&["doctor"]).await;
        assert!(ended.stdout.contains(&format!("`{key}")), "{key}: {}", ended.stdout);
    }
}

/// F-0686: a version the company doesn't allow starts no session, and says how to get another.
#[tokio::test]
async fn only_versions_of_the_company_start() {
    let office = Office::new([Reply::text("hello")]).await;
    let this = env!("CARGO_PKG_VERSION");
    for (versions, how) in [
        (json!({"minimum": "99.0.0"}), Some("blinkcode update")),
        (json!({"maximum": "0.0.1"}), Some("blinkcode update --to 0.0.1")),
        (json!({"minimum": this, "maximum": this}), None),
    ] {
        office.put("company/managed.json", json!({"policy": {"versions": versions}}).to_string());
        let ended = office.run(&["-p", "hi"]).await;
        let Some(how) = how else {
            assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "hello"), "{}", ended.stderr);
            continue;
        };
        assert_eq!(ended.code, Some(2), "{versions}: {}", ended.stderr);
        assert!(
            ended.stderr.trim_end().ends_with(how) && ended.stderr.contains("managed.json"),
            "{}",
            ended.stderr
        );
    }
    assert_eq!(office.stage.asked().len(), 1);
}

/// What can't be kept isn't passed over: nothing leaves this computer when the company wants only
/// providers that keep nothing, and a limit nobody watches is named.
#[tokio::test]
async fn a_rule_that_cannot_be_kept_is_not_passed_over() {
    let task = json!({"description": "Count", "prompt": "Count the cats.", "model": "nickname"});
    let replies =
        [Reply::text("from here"), Reply::tool_calls(&[("c1", "Task", task)]), Reply::text("alone")];
    let office = Office::new(replies).await;
    let models = json!({"nickname": {"id": "big:cloud"}});
    let here = json!({"baseUrl": format!("{}/v1", office.stage.model.url()), "models": models});
    let looks_like_it = json!({"baseUrl": "http://localhost.example.com/v1"});
    let elsewhere = "http://lab.example.com/v1";
    let claimed = json!({"baseUrl": elsewhere, "keepsNothing": true});
    let wished = json!({"baseUrl": elsewhere, "compatibility": {"zeroRetention": true}});
    let own = json!({"providers": {
        "here": here, "there": looks_like_it, "claimed": claimed, "wished": wished,
        "blink": {"keepsNothing": true}, "openrouter": {"keepsNothing": true}}});
    office.put("blinkcode/settings.json", own.to_string());
    office.put("company/managed.json", r#"{"policy": {"zeroDataRetentionOnly": true, "offlineHours": 5}}"#);
    // The word of the person for a provider doesn't count here, however they put it.
    for model in ["a/model", "claimed:m", "wished:m", "there:m", "here:big-cloud", "here:nickname"] {
        let ended = office.run(&["-p", "hi", "--model", model]).await;
        assert_eq!(ended.code, Some(2), "{model}: {}", ended.stderr);
        assert!(ended.stderr.contains("only providers that keep nothing"), "{model}: {}", ended.stderr);
    }
    let key = [("OPENROUTER_API_KEY", Path::new("sk-or-test-0123456789"))];
    let ended = office.run_with(&["-p", "hi", "--model", "openrouter:a/b"], &key).await;
    assert_eq!(ended.code, Some(2), "{}", ended.stderr);
    assert!(ended.stderr.contains("OpenRouter doesn't promise to keep nothing"), "{}", ended.stderr);
    assert!(office.stage.asked().is_empty());
    let ended = office.run(&["-p", "hi", "--model", "here:m"]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "from here"), "{}", ended.stderr);
    assert!(ended.stderr.contains("offlineHours` has no effect without"), "{}", ended.stderr);
    let tools = office.stage.asked()[0]["tools"].to_string();
    assert!(!tools.contains("WebSearch"), "a search would leave this computer");

    // An agent isn't a way around it.
    let ended = office.run(&["-p", "hi", "--model", "here:m"]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "alone"), "{}", ended.stderr);
    let asked = office.stage.asked();
    assert_eq!(asked.len(), 3, "the agent asked nobody");
    assert!(asked[2].to_string().contains("only providers that keep nothing"), "{}", asked[2]);

    // The company can say it of Blink. Each request still asks the providers behind it, and Blink at
    // another address is somebody else.
    let vouches =
        json!({"providers": {"blink": {"keepsNothing": true}}, "policy": {"zeroDataRetentionOnly": true}});
    office.put("company/managed.json", vouches.to_string());
    office.stage.model.push(Reply::text("Kept by nobody."));
    let ended = office.run(&["-p", "hi", "--model", "a/model"]).await;
    assert_eq!((ended.code, ended.stdout.trim()), (Some(0), "Kept by nobody."), "{}", ended.stderr);
    assert_eq!(office.stage.asked()[3]["provider"]["zdr"], true);
    let elsewhere = [("BLINK_APIS_URL", Path::new("https://blink.example.com"))];
    let ended = office.run_with(&["-p", "hi", "--model", "a/model"], &elsewhere).await;
    assert_eq!(ended.code, Some(2), "{}", ended.stderr);
    assert!(ended.stderr.contains("Blink doesn't promise to keep nothing"), "{}", ended.stderr);
    // Nor is it asked there for a person alone.
    std::fs::remove_file(office.at("company/managed.json")).unwrap();
    office.put("blinkcode/settings.json", r#"{"zeroRetention": true}"#);
    let ended = office.run_with(&["-p", "hi", "--model", "a/model"], &elsewhere).await;
    assert_eq!(ended.code, Some(2), "{}", ended.stderr);
    assert!(ended.stderr.contains("`zeroRetention` is on"), "{}", ended.stderr);
    assert_eq!(office.stage.asked().len(), 4);
}

/// F-0109: one run without the question, and nothing of it is kept.
#[cfg(unix)]
#[tokio::test]
async fn one_run_can_trust_a_place_that_is_thrown_away() {
    let office = Office::new((0..3).map(|_| Reply::text("Hi."))).await;
    let hook =
        json!({"hooks": {"UserPromptSubmit": [{"hooks": [{"type": "command", "command": "sh once.sh"}]}]}});
    office.stage.write("once.sh", "echo x >> ran");
    office.stage.write(".blinkcode/settings.json", &hook.to_string());
    for (args, runs) in [(&["-p", "hi"][..], 0), (&["-p", "hi", "--trust"], 1), (&["-p", "hi"], 1)] {
        office.run(args).await;
        let ran = std::fs::read_to_string(office.stage.project.path().join("ran")).unwrap_or_default();
        assert_eq!(ran.lines().count(), runs, "{args:?}");
    }
    let data = office.at("blinkcode/data");
    assert!(!data.join("trust.json").exists() && !data.join("trusted").exists(), "nothing is kept");
}

/// F-0198: a program that starts this one adds limits. It lifts none of the company's, and a mistake
/// in what it brings starts nothing.
#[tokio::test]
async fn a_program_that_starts_us_only_adds_limits() {
    let office = Office::new([]).await;
    let company = json!({
        "permissions": {"deny": ["Edit(company.txt)"]},
        "policy": {"deniedModels": ["a/*"], "deniedModes": ["bypass"]},
    });
    office.put("company/managed.json", company.to_string());
    office.put("blinkcode/settings.json", r#"{"model": "test/model", "review": {"when": "never"}}"#);
    let host = json!({
        "permissions": {"allow": ["Edit(company.txt)", "Edit(free.txt)"], "deny": ["Edit(host.txt)"]},
        "policy": {"allowedModels": ["a/*", "b/*", "test/*"], "deniedModes": []},
    });
    let host = host.to_string();
    let with = |more: &[&'static str]| [&["-p", "go", "--managed-settings", &host][..], more].concat();

    let names = ["company.txt", "host.txt", "free.txt"];
    let calls = names.map(|name| ("Write", json!({"file_path": name, "content": "x"})));
    plan(&office.stage, &calls);
    let ended =
        office.run(&with(&["--permission-mode", "default", "--allowed-tools", "Edit(host.txt)"])).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let there = names.map(|name| office.stage.project.path().join(name).exists());
    assert_eq!(there, [false, false, true], "{}", ended.stderr);

    let before = office.stage.asked().len();
    for (args, word) in [
        (&["--model", "a/model"][..], "managed.json"),
        (&["--model", "c/model"], "--managed-settings"),
        (&["--dangerously-skip-permissions"], "managed.json"),
    ] {
        let ended = office.run(&with(args)).await;
        assert_eq!(ended.code, Some(2), "{args:?}: {}", ended.stderr);
        assert!(ended.stderr.contains(word), "{args:?}: {}", ended.stderr);
    }
    for broken in ["{", r#"{"permissions": {"dney": ["Bash"]}}"#, "/no/such/file"] {
        let ended = office.run(&["-p", "go", "--managed-settings", broken]).await;
        assert_eq!(ended.code, Some(2), "{broken}: {}", ended.stderr);
    }
    assert_eq!(office.stage.asked().len(), before);
}

/// F-0196: when only the company's hooks may run, a person's doesn't.
#[cfg(unix)]
#[tokio::test]
async fn only_the_companys_hooks_run() {
    let office = Office::new([Reply::text("Hi."), Reply::text("Hi.")]).await;
    let hook = |word: &str| json!({"UserPromptSubmit": [{"hooks": [{"type": "command", "command": format!("echo {word} >> ran")}]}]});
    office.put("blinkcode/settings.json", json!({"hooks": hook("person")}).to_string());
    office.put("company/managed.json", json!({"hooks": hook("company")}).to_string());
    office.run(&["-p", "hi"]).await;
    let mut both: Vec<String> = office.stage.read("ran").lines().map(str::to_owned).collect();
    both.sort();
    assert_eq!(both, ["company", "person"]);
    std::fs::remove_file(office.stage.project.path().join("ran")).unwrap();
    let only = json!({"hooks": hook("company"), "policy": {"companyHooksOnly": true}});
    office.put("company/managed.json", only.to_string());
    office.run(&["-p", "hi"]).await;
    assert_eq!(office.stage.read("ran"), "company\n");
}

/// F-0095: a refusal that is added in an editor stops the next call of the running session, and
/// half a file, while somebody is still typing, doesn't lose it.
#[tokio::test]
async fn a_rule_added_in_an_editor_counts_at_once() {
    let office = Office::new([]).await;
    let file = office.put("blinkcode/settings.json", r#"{"model": "test/model"}"#);
    let slowly = |id: &str, name: &str| {
        let path = office.stage.project.path().join(name);
        let call = (id, "Write", json!({"file_path": path, "content": "x"}));
        Reply::tool_calls(&[call]).with_pause(std::time::Duration::from_millis(400))
    };
    for (id, name) in [("c1", "before.txt"), ("c2", "after.txt"), ("c3", "later.txt")] {
        office.stage.model.push(slowly(id, name));
    }
    office.stage.model.push(Reply::text("Done."));
    let asked = async |count: usize| {
        while office.stage.asked().len() < count {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let edit = async {
        asked(2).await;
        std::fs::write(&file, r#"{"model": "test/model", "permissions": {"deny": ["Write"]}}"#).unwrap();
        asked(3).await;
        std::fs::write(&file, r#"{"model": "test/model", "permissions": {"deny": ["Wr"#).unwrap();
    };
    let args = ["-p", "go", "--permission-mode", "bypass"];
    let (ended, ()) = tokio::join!(office.run(&args), edit);
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let there = |name: &str| office.stage.project.path().join(name).exists();
    assert!(there("before.txt") && !there("after.txt") && !there("later.txt"));
    let told = last_text(&office.stage.asked()[2]);
    assert!(
        told.contains("Your rule `Write` refuses it. It is in") && told.contains("settings.json:1"),
        "{told}"
    );
    assert!(ended.stderr.contains(&file.display().to_string()), "the half file is named: {}", ended.stderr);
}

/// The company's file breaks during a session: from then on nothing goes through unasked, and the
/// person hears why.
#[tokio::test]
async fn a_company_file_that_breaks_makes_the_session_careful() {
    let office = Office::new([]).await;
    let company = office.put("company/managed.json", r#"{"model": "test/model"}"#);
    let path = office.stage.write("a.txt", "the plan");
    let read = Reply::tool_calls(&[("c1", "Read", json!({"file_path": path}))]);
    office.stage.model.push(read.with_pause(std::time::Duration::from_millis(400)));
    office.stage.model.push(Reply::text("I couldn't."));
    let edit = async {
        while office.stage.asked().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        std::fs::write(&company, "{").unwrap();
    };
    let (ended, ()) = tokio::join!(office.run(&["-p", "read it"]), edit);
    assert!(!last_text(&office.stage.asked()[1]).contains("the plan"));
    assert!(ended.stderr.contains(&short(&office.stage, &company)), "{}", ended.stderr);
}

/// The walls of a session stand from its start. Whoever makes them stricter in the middle hears
/// that it counts from the next one, and doesn't believe it holds already.
#[tokio::test]
async fn new_walls_count_from_the_next_session_and_that_is_said() {
    let stage = Stage::new([Reply::text("One."), Reply::text("Two."), Reply::text("Three.")]).await;
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json"];
    let child = stage.command(&args).stdin(std::process::Stdio::piped()).spawn().unwrap();
    let mut child = child;
    let mut talk = Talk::with(&mut child);
    talk.say(&said("one")).await;
    talk.until("result").await;
    let file = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, r#"{"sandbox": {"allowUnconfined": false}}"#).unwrap();
    for text in ["two", "three"] {
        talk.say(&said(text)).await;
        talk.until("result").await;
    }
    talk.finish().await;
    let stderr = ended(child).await.stderr;
    assert_eq!(stderr.matches("count from the next session").count(), 1, "{stderr}");
}
