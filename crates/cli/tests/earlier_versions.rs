//! Sessions that released versions have written go on. The files are theirs, from npm, with only the folder put in
//! again. Whoever releases adds those of that version, so that every later one meets them.
//!
//! 0.1.3 didn't write whose model it was.
#![allow(clippy::unwrap_used, reason = "a test that can't start its program should fail")]

mod support;

use std::{fs, path::Path};

use blinkcode_testkit::{
    FakeModel, Key, Reply, Terminal,
    look::{Marks as _, is_idle, is_over},
};
use serde_json::{Value, json};
use support::{person::*, *};

/// Each of them wrote one file for each of the cases.
const VERSIONS: [&str; 2] = ["0.1.3", "0.1.4"];

/// How the program was set up when it wrote the file of this name.
struct Case {
    file: &'static str,
    /// Whose model it was, in the settings; none for Blink.
    provider: Option<&'static str>,
    title: &'static str,
    model: &'static str,
    /// Chosen by a variable, and not in the settings.
    by_variable: bool,
    key: Option<&'static str>,
}

static CASES: [Case; 5] = [
    Case { file: "blink", provider: None, title: "Blink", model: MODEL, by_variable: true, key: None },
    Case {
        file: "env-key",
        provider: Some("openrouter"),
        title: "OpenRouter",
        model: "acme/coder",
        by_variable: true,
        key: Some("OPENROUTER_API_KEY"),
    },
    Case {
        file: "settings",
        provider: Some("deepseek"),
        title: "DeepSeek",
        model: "deepseek-chat",
        by_variable: false,
        key: Some("DEEPSEEK_API_KEY"),
    },
    Case {
        file: "own-address",
        provider: Some("own"),
        title: "own",
        model: "test",
        by_variable: false,
        key: None,
    },
    Case {
        file: "ollama",
        provider: Some("ollama"),
        title: "Ollama",
        model: "qwen3:8b",
        by_variable: false,
        key: None,
    },
];

fn all() -> impl Iterator<Item = (&'static str, &'static Case)> {
    VERSIONS.into_iter().flat_map(|version| CASES.iter().map(move |case| (version, case)))
}

/// A person with this set-up, and the session of that version.
struct Person {
    stage: Stage,
    /// Who answers them.
    there: FakeModel,
    env: Vec<(&'static str, String)>,
}

impl Case {
    fn named(&self) -> String {
        self.provider.map_or_else(|| self.model.to_owned(), |provider| format!("{provider}:{}", self.model))
    }

    /// `chosen` is the model of today, when it isn't the one of then.
    async fn person(&self, version: &str, chosen: Option<&str>) -> Person {
        let stage = Stage::new([]).await;
        let there = FakeModel::start([]).await.unwrap();
        // Most have no list, or one that nobody can read.
        there.route("/v1/models", Reply::error(404, json!({"error": {"message": "no list"}})));
        let named = chosen.map_or_else(|| self.named(), str::to_owned);
        let mut settings = json!({});
        if let Some(provider) = self.provider {
            settings["providers"][provider]["baseUrl"] = json!(format!("{}/v1", there.url()));
        }
        // An empty one is left out.
        let mut env = vec![("BLINKCODE_MODEL", String::new())];
        if self.by_variable {
            env[0].1 = named;
        } else {
            settings["model"] = json!(named);
        }
        env.extend(self.key.map(|key| (key, "sk-test".to_owned())));
        if self.provider.is_some() {
            // Nobody has signed in, so nothing could go to Blink by mistake and work.
            env.push(("BLINK_API_KEY", String::new()));
        }
        let home = stage.home.path().join("blinkcode");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("settings.json"), settings.to_string()).unwrap();
        let person = Person { stage, there, env };
        person.has_session(version, self.file);
        person
    }

    /// The fake that gets the requests.
    fn model<'a>(&self, person: &'a Person) -> &'a FakeModel {
        if self.provider.is_some() { &person.there } else { &person.stage.model }
    }
}

impl Person {
    fn has_session(&self, version: &str, name: &str) {
        let recorded = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recorded/sessions").join(version);
        let text = fs::read_to_string(recorded.join(format!("{name}.jsonl"))).unwrap();
        let project = self.stage.project.path();
        // As a part of JSON, without the quotes.
        let folder = serde_json::to_string(project.to_str().unwrap()).unwrap();
        let text = text.replace("/the/project", folder.trim_matches('"'));
        let header: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        let store = blinkcode_store::Store::open(self.stage.home.path().join("blinkcode/data")).unwrap();
        let folder = store.data().join("sessions").join(store.project(project).unwrap().id.as_str());
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{}.jsonl", header["id"].as_str().unwrap())), text).unwrap();
    }

    async fn run(&self, args: &[&str]) -> Ended {
        let mut command = self.stage.command(args);
        for (name, value) in &self.env {
            if value.is_empty() {
                command.env_remove(name)
            } else {
                command.env(name, value)
            };
        }
        self.stage.end(command, None).await
    }

    fn open(&self, args: &[&str]) -> Terminal {
        let env: Vec<(&str, &str)> = self.env.iter().map(|(name, value)| (*name, value.as_str())).collect();
        open(&self.stage, args, &env)
    }
}

fn asked(model: &FakeModel) -> Vec<Value> {
    let asked = model.requests().into_iter().filter(|request| request.path.ends_with("/chat/completions"));
    asked.map(|request| request.body).collect()
}

/// It went once to the right one, with the right model and the whole conversation, and nowhere else.
fn went_right(case: &Case, person: &Person, model: &str) {
    let sent = asked(case.model(person));
    assert_eq!(sent.len(), 1, "{}", case.file);
    assert_eq!(sent[0]["model"], *model, "{}", case.file);
    let all = sent[0].to_string();
    assert!(all.contains("the first question") && all.contains("Hello from then."), "{}: {all}", case.file);
    let other = if case.provider.is_some() { &person.stage.model } else { &person.there };
    assert!(asked(other).is_empty(), "{}: it went to somebody else", case.file);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_script_goes_on_with_whom_it_had() {
    for (version, case) in all() {
        let person = case.person(version, None).await;
        // The second time the file says whose model it is, whichever version began it.
        for round in 0..2 {
            case.model(&person).push(Reply::text("Still here."));
            let ended = person.run(&["-p", "--continue", "go on"]).await;
            assert_eq!(ended.stdout, "Still here.\n", "{version} {} {round}: {}", case.file, ended.stderr);
            assert_eq!(ended.stderr.trim(), "", "{version} {} {round}", case.file);
            if round == 0 {
                went_right(case, &person, case.model);
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_screen_goes_on_and_says_who_answers() {
    for (version, case) in all() {
        for way in ["--continue", "/resume"] {
            let person = case.person(version, None).await;
            let terminal = if way == "/resume" {
                let terminal = person.open(&[]);
                terminal.wait_until("an empty prompt", is_idle).unwrap();
                terminal.type_text("/resume ").unwrap();
                let is_there =
                    |screen: &str| screen.marks("the first question") && screen.contains("enter choose");
                terminal.wait_until("the session in the list", is_there).unwrap();
                terminal.press(Key::Enter).unwrap();
                terminal
            } else {
                person.open(&[way])
            };
            let says = format!("{} answers with {}", case.title, case.model);
            let is_ready = |screen: &str| {
                // Later versions write it down, so there is nothing to tell.
                let is_told = version == "0.1.3" && case.provider.is_some();
                let says = screen.contains(&says) == is_told;
                screen.contains("Hello from then.") && says && is_idle(screen)
            };
            let screen = terminal.wait_until("the session, and who answers", is_ready).unwrap();
            for wrong in ["Not ", "as before", "not signed in"] {
                assert!(!screen.contains(wrong), "{version} {} {way}: {screen}", case.file);
            }
            case.model(&person).push(Reply::text("Still here."));
            say(&terminal, "go on");
            terminal.wait_until("the turn to end", |screen| is_over(screen, "Still here.")).unwrap();
            went_right(case, &person, case.model);
            assert_eq!(leave(terminal), 0);
        }
    }
}

/// Another model is chosen today. The one of then answers when its provider has it, and when it says that it hasn't,
/// nothing goes out before somebody knows. Without a list nobody can tell, and the one of today answers, as in 0.1.3.
#[tokio::test(flavor = "multi_thread")]
async fn the_model_of_then_answers_where_it_is_still_there() {
    let case = &CASES[3];
    let lists = |models: &[&str]| {
        let rows: Vec<Value> = models.iter().map(|model| json!({"id": model})).collect();
        Reply::json(json!({"data": rows}))
    };
    for (has, answers) in
        [(Some(&["test", "newer"][..]), Some("test")), (None, Some("newer")), (Some(&["newer"]), None)]
    {
        let person = case.person("0.1.3", Some("own:newer")).await;
        if let Some(models) = has {
            person.there.route("/v1/models", lists(models));
        }
        person.there.push(Reply::text("Still here."));
        let ended = person.run(&["-p", "--continue", "go on"]).await;
        if let Some(model) = answers {
            assert_eq!(ended.stdout, "Still here.\n", "{has:?}: {}", ended.stderr);
            went_right(case, &person, model);
            continue;
        }
        assert_ne!(ended.code, Some(0), "{}", ended.stdout);
        let why = "This session had the model test. own doesn't have it.";
        assert!(ended.stderr.contains(why), "{}", ended.stderr);
        let terminal = person.open(&["--continue"]);
        let says = |screen: &str| {
            let screen = screen.split_whitespace().collect::<Vec<_>>().join(" ");
            screen.contains("Not test as before, but newer: own doesn't have it")
        };
        terminal.wait_until("what is gone", says).unwrap();
        assert!(asked(&person.there).is_empty() && asked(&person.stage.model).is_empty());
    }
}

/// From 0.1.4 on the file says whose model it is, so that one answers, whatever is chosen for new sessions today.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_names_its_provider_keeps_its_model() {
    let case = &CASES[3];
    for version in VERSIONS.iter().filter(|version| **version != "0.1.3") {
        let person = case.person(version, Some("own:newer")).await;
        person.there.push(Reply::text("Still here."));
        let ended = person.run(&["-p", "--continue", "go on"]).await;
        assert_eq!(ended.stdout, "Still here.\n", "{version}: {}", ended.stderr);
        went_right(case, &person, case.model);
    }
}

/// What the command line names comes first, and then nobody has to be told who answers.
#[tokio::test(flavor = "multi_thread")]
async fn the_command_line_comes_first() {
    let case = &CASES[3];
    let person = case.person("0.1.3", None).await;
    person.there.push(Reply::text("Still here."));
    let ended = person.run(&["-p", "--continue", "--model", "own:other", "go on"]).await;
    assert_eq!(ended.stdout, "Still here.\n", "{}", ended.stderr);
    went_right(case, &person, "other");
}
