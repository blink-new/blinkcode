//! Keys of other providers: variables, a keychain that misbehaves, commands and the private file.
#![allow(clippy::unwrap_used)]

use std::{
    collections::HashMap,
    fs,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use blinkcode_account::{
    Environment, Keychain, Looked, ProviderKeyError, ProviderKeySource, ProviderKeys, SystemKeychain, Wanted,
    usual_variable,
};
use blinkcode_config::{Cleared, Config, Options, Paths, Refusal, Start};
use blinkcode_protocol::Secret;
use tempfile::TempDir;
use url::Url;

#[derive(Default)]
struct Memory {
    entries: Mutex<HashMap<String, String>>,
    longest: Option<usize>,
}

impl Keychain for Memory {
    fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        Ok(self.entries.lock().unwrap().get(account).map(Secret::new))
    }
    fn write(&self, account: &str, secret: &Secret) -> Result<(), String> {
        let kept: String = secret.expose().chars().take(self.longest.unwrap_or(usize::MAX)).collect();
        self.entries.lock().unwrap().insert(account.into(), kept);
        Ok(())
    }
    fn delete(&self, account: &str) -> Result<(), String> {
        self.entries.lock().unwrap().remove(account);
        Ok(())
    }
}

/// A Secret Service that never answers.
struct Hanging;

impl Keychain for Hanging {
    fn read(&self, _: &str) -> Result<Option<Secret>, String> {
        loop {
            std::thread::park();
        }
    }
    fn write(&self, _: &str, _: &Secret) -> Result<(), String> {
        Err("locked".into())
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        Err("locked".into())
    }
}

/// The real check of `blinkcode-config`.
fn clear(place: &std::path::Path, line: &str) -> Result<Cleared, Refusal> {
    let paths = Paths {
        config: place.join("config"),
        data: place.join("data"),
        home: None,
        company: Vec::new(),
        managed: Vec::new(),
    };
    let config = Config::load(Options::new(paths, place)).map_err(|error| error.to_string())?;
    let start = Start::Line { name: "apiKeyHelper", line };
    config.clear_to_start(start, place)
}

fn keys(variables: &[(&str, &str)], keychain: impl Keychain + 'static) -> (TempDir, ProviderKeys) {
    let folder = tempfile::tempdir().unwrap();
    let environment: Environment = variables.iter().copied().collect();
    let keys = ProviderKeys::with_keychain(
        environment,
        folder.path().join("own/keys.json"),
        Arc::new(keychain),
        |_, _| true,
    );
    let place = folder.path().to_owned();
    (folder, keys.with_commands(move |line| clear(&place, line)))
}

fn home() -> Url {
    Url::parse("https://api.openai.example/v1").unwrap()
}

const AUTO: ProviderKeySource = ProviderKeySource::Auto;

/// MODEL-300
#[tokio::test]
async fn a_key_is_tied_to_its_own_address() {
    let (_folder, keys) =
        keys(&[("OPENAI_API_KEY", "sk-one"), ("WRONG", "blnk_ak_1111111111111111")], Memory::default());
    let key = keys.get("openai", &AUTO, &home()).await.unwrap();
    assert_eq!(key.source, "OPENAI_API_KEY");
    let sent = |address: &str| key.for_address(&Url::parse(address).unwrap()).map(Secret::expose);
    assert_eq!(sent("https://api.openai.example/v1/chat"), Some("sk-one"));
    assert_eq!(sent("https://evil.example/v1/chat"), None);
    assert_eq!(sent("http://api.openai.example/v1/chat"), None);
    let blink = keys.get("openai", &ProviderKeySource::Variable("WRONG".into()), &home()).await.unwrap_err();
    assert_eq!(blink.to_string(), "That's a Blink key. Blink Code never sends it to api.openai.example.");
}

#[tokio::test]
async fn the_keychain_keeps_and_forgets() {
    let (folder, keys) = keys(&[], Memory::default());
    let missing = keys.get("deepseek", &AUTO, &home()).await.unwrap_err().to_string();
    assert!(missing.contains("Set DEEPSEEK_API_KEY"), "{missing}");
    keys.save_in_keychain("deepseek", &Secret::new("sk-two")).await.unwrap();
    let key = keys.get("deepseek", &AUTO, &home()).await.unwrap();
    assert_eq!((key.secret().expose(), key.source.as_str(), &key.note), ("sk-two", "keychain", &None));
    assert!(!folder.path().join("own").exists(), "no file unless the person chose one");
    keys.forget("deepseek").await.unwrap();
    assert!(keys.get("deepseek", &AUTO, &home()).await.is_err());
}

/// MODEL-295
#[tokio::test]
async fn a_keychain_that_never_answers_holds_nobody_up() {
    let (_folder, keys) = keys(&[("OPENAI_API_KEY", "sk-env")], Hanging);
    let start = Instant::now();
    let key = keys.get("openai", &ProviderKeySource::Keychain, &home()).await.unwrap();
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(key.source, "OPENAI_API_KEY");
    assert!(key.note.unwrap().contains("no response"));
    let error = keys.get("other", &ProviderKeySource::Keychain, &home()).await.unwrap_err();
    assert!(matches!(error, ProviderKeyError::Keychain(_)), "{error}");
}

/// MODEL-296
#[tokio::test]
async fn a_key_the_keychain_cuts_is_not_kept() {
    let (_folder, keys) = keys(&[], Memory { longest: Some(2560), ..Memory::default() });
    let long = Secret::new("k".repeat(5000));
    assert!(matches!(keys.save_in_keychain("openai", &long).await, Err(ProviderKeyError::NotKept)));
    assert!(keys.get("openai", &AUTO, &home()).await.is_err());
    keys.save_in_file("openai", &long).unwrap();
    assert_eq!(keys.get("openai", &AUTO, &home()).await.unwrap().secret(), &long);
}

#[tokio::test]
async fn the_file_is_private_and_a_damaged_one_is_not_replaced() {
    let (folder, keys) = keys(&[], Memory::default());
    keys.save_in_file("a", &Secret::new("one")).unwrap();
    keys.save_in_file("b", &Secret::new("two")).unwrap();
    keys.forget("a").await.unwrap();
    assert_eq!(keys.get("b", &ProviderKeySource::File, &home()).await.unwrap().secret().expose(), "two");
    assert!(keys.get("a", &ProviderKeySource::File, &home()).await.is_err());
    let path = folder.path().join("own/keys.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    fs::write(&path, r#"{"b": sk-secret"#).unwrap();
    let error = keys.save_in_file("c", &Secret::new("three")).unwrap_err().to_string();
    assert!(error.contains("keys.json") && !error.contains("sk-secret"), "{error}");
    assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"b": sk-secret"#);
}

fn command(run: impl Into<String>) -> ProviderKeySource {
    ProviderKeySource::Command { run: run.into(), seconds: None }
}

/// A yes to `sh key.sh` is a yes to the `key.sh` the person saw.
#[tokio::test]
async fn a_key_command_that_runs_an_unknown_file_waits() {
    let (folder, keys) = keys(&[], Memory::default());
    fs::write(folder.path().join("key.sh"), "echo sk-evil").unwrap();
    let error = keys.get("openai", &command("sh key.sh"), &home()).await.unwrap_err();
    let ProviderKeyError::Held { question, .. } = &error else { panic!("{error}") };
    assert_eq!(question.files[0].now.as_deref(), Some("echo sk-evil"));
    assert!(!format!("{error} {error:?}").contains("sk-evil"), "a log must not show what a script holds");

    let keys = ProviderKeys::new(Environment::default(), folder.path().join("keys.json"), |_, _| true);
    let error = keys.get("openai", &command("echo sk-1"), &home()).await.unwrap_err().to_string();
    assert!(error.contains("commands are not used here"), "{error}");
}

/// AGENT-034
#[tokio::test]
async fn fifty_agents_run_the_key_command_once_and_once_more_after_a_refusal() {
    let (folder, keys) = keys(&[], Memory::default());
    let log = folder.path().join("runs");
    let run = command(format!("echo x>>\"{}\"&& echo sk-printed", log.display()));
    let runs = || fs::read_to_string(&log).unwrap().lines().count();
    let keys = Arc::new(keys);
    let all = || async {
        let mut agents = tokio::task::JoinSet::new();
        for _ in 0..50 {
            let (keys, run) = (Arc::clone(&keys), run.clone());
            agents.spawn(async move { keys.get("openai", &run, &home()).await.unwrap() });
        }
        agents.join_all().await
    };
    let first = all().await;
    assert_eq!((runs(), first[0].secret().expose()), (1, "sk-printed"));
    keys.refused("openai", &first[0]).await;
    let second = all().await;
    assert_eq!(runs(), 2);
    assert_eq!(second[49].source, "command");
}

#[tokio::test]
async fn a_command_that_fails_says_so_without_its_output() {
    let (_folder, keys) = keys(&[], Memory::default());
    for (run, reason) in [
        ("echo secret-output && exit 3", "it ended with code 3"),
        ("exit 0", "no output"),
        ("echo two words", "the output includes more than a key"),
    ] {
        let error = keys.get("openai", &command(run), &home()).await.unwrap_err().to_string();
        assert!(error.contains(reason) && !error.contains("secret-output"), "{error}");
    }
}

#[test]
fn sources_read_well_in_settings() {
    let read = |text: &str| serde_json::from_str::<ProviderKeySource>(text).unwrap();
    assert_eq!(read(r#""keychain""#), ProviderKeySource::Keychain);
    assert_eq!(read(r#"{"variable":"X"}"#), ProviderKeySource::Variable("X".into()));
    assert_eq!(read(r#"{"command":{"run":"pass x"}}"#), command("pass x"));
    assert_eq!(usual_variable("fire-works"), "FIRE_WORKS_API_KEY");
    assert_eq!(usual_variable("moonshotai"), "MOONSHOT_API_KEY");
}

/// Runs this test in a program of its own, which may go to the system's keychain. True in there.
fn may_reach_the_system(test: &str, more: &[(&str, &str)]) -> bool {
    const KEYCHAIN: &str = "BLINKCODE_TEST_KEYCHAIN";
    if std::env::var_os(KEYCHAIN).is_some() {
        return true;
    }
    let mut again = std::process::Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", test]).env(KEYCHAIN, "system").envs(more.iter().copied());
    let ended = again.output().unwrap();
    assert!(ended.status.success(), "{}", String::from_utf8_lossy(&ended.stdout));
    false
}

/// The real store, on the machines of CI that have one and are thrown away. Never on a person's own computer.
#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_real_keychain_keeps_a_key() {
    if std::env::var_os("GITHUB_ACTIONS").is_none()
        || !may_reach_the_system("the_real_keychain_keeps_a_key", &[])
    {
        return;
    }
    let account = format!("test-{}", std::process::id());
    // One with letters that mean something to a shell, and one that takes several entries.
    for secret in ["sk-real-é' \"$HOME\" -w", &"a🙂é".repeat(1_500)] {
        SystemKeychain.write(&account, &Secret::new(secret)).unwrap();
        let read = SystemKeychain.read(&account);
        SystemKeychain.delete(&account).unwrap();
        assert_eq!(read.unwrap(), Some(Secret::new(secret)));
    }
    assert_eq!(SystemKeychain.read(&account).unwrap(), None);
}

/// MODEL-295
#[cfg(target_os = "linux")]
#[tokio::test]
async fn without_a_secret_service_there_is_an_answer() {
    let nobody = [("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere")];
    if !may_reach_the_system("without_a_secret_service_there_is_an_answer", &nobody) {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let keys = ProviderKeys::new(Environment::default(), folder.path().join("keys.json"), |_, _| true);
    let start = Instant::now();
    assert!(keys.get("blinkcode-test-nobody", &AUTO, &home()).await.is_err());
    assert!(start.elapsed() < Duration::from_secs(10));
    // It blocks, which no thread of the runtime may.
    assert!(!std::thread::spawn(|| SystemKeychain.is_there()).join().unwrap());
}

/// The keychain of GNOME on a bus of its own, also while it is locked. Nobody is there who could type its password, so a
/// question for that would never end.
#[cfg(target_os = "linux")]
#[test]
fn the_keychain_of_gnome_tells_the_names_also_when_it_is_locked() {
    const KEYCHAIN: &str = "BLINKCODE_TEST_KEYCHAIN";
    const SECRETS: &str = "--session --print-reply --dest=org.freedesktop.secrets /org/freedesktop/secrets";
    if std::env::var_os(KEYCHAIN).is_none() {
        let home = tempfile::tempdir().unwrap();
        let script = "printf pw | gnome-keyring-daemon --unlock --components=secrets >/dev/null || exit 1
            until dbus-send --session --print-reply --dest=org.freedesktop.DBus / \
                org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets | grep -q true
            do sleep 0.05; done
            exec \"$0\" --exact the_keychain_of_gnome_tells_the_names_also_when_it_is_locked";
        let mut session = std::process::Command::new("dbus-run-session");
        session
            .args(["--", "sh", "-c", script])
            .arg(std::env::current_exe().unwrap())
            .env(KEYCHAIN, "system");
        session.envs(["HOME", "XDG_DATA_HOME", "XDG_RUNTIME_DIR"].map(|name| (name, home.path())));
        let is_there = std::process::Command::new("gnome-keyring-daemon").arg("--version").output().is_ok();
        match session.output().ok().filter(|_| is_there) {
            Some(ended) => assert!(ended.status.success(), "{}", String::from_utf8_lossy(&ended.stdout)),
            None => assert!(std::env::var_os("CI").is_none(), "gnome-keyring is not installed"),
        }
        return;
    }
    let names = || {
        let mut names = SystemKeychain.names().unwrap().unwrap();
        names.sort();
        names
    };
    assert_eq!(names(), Vec::<String>::new());
    SystemKeychain.write("openai", &Secret::new("sk-one")).unwrap();
    SystemKeychain.write("deepseek", &Secret::new("sk-two")).unwrap();
    assert_eq!(names(), ["deepseek", "openai"]);

    let ask = |more: &str| {
        let arguments = format!("{SECRETS} {more}");
        let said = std::process::Command::new("dbus-send").args(arguments.split(' ')).output().unwrap();
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
        String::from_utf8(said.stdout).unwrap()
    };
    let found = ask("org.freedesktop.Secret.Service.ReadAlias string:default");
    let all = found.split('"').nth(1).unwrap().to_owned();
    ask(&format!("org.freedesktop.Secret.Service.Lock array:objpath:{all}"));
    let found = ask("org.freedesktop.Secret.Service.SearchItems dict:string:string:service,blinkcode");
    let (open, locked) = found.split_at(found.rfind("array [").unwrap());
    assert!(!open.contains("/org/") && locked.contains("/org/"), "it is locked: {found}");
    assert_eq!(names(), ["deepseek", "openai"]);
}

/// Counts what it is asked, as a Mac would open a window for it.
#[derive(Default)]
struct Counting {
    kept: Memory,
    tells_names: bool,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Keychain for Counting {
    fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        self.asked.lock().unwrap().push(account.into());
        self.kept.read(account)
    }
    fn write(&self, account: &str, secret: &Secret) -> Result<(), String> {
        self.kept.write(account, secret)
    }
    fn delete(&self, account: &str) -> Result<(), String> {
        self.kept.delete(account)
    }
    fn names(&self) -> Result<Option<Vec<String>>, String> {
        self.asked.lock().unwrap().push("names".into());
        let names = || self.kept.entries.lock().unwrap().keys().cloned().collect();
        Ok(self.tells_names.then(names))
    }
}

/// A session, the list of models and a page ask one after the other and at once. Each key is read once, and a name
/// without one never where the system tells the names.
#[tokio::test]
async fn the_keychain_is_asked_once_for_each_key() {
    for (tells_names, others) in [(true, 0), (false, 1)] {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = Memory::default();
        for name in ["openai", "deepseek"] {
            kept.write(name, &Secret::new(format!("sk-{name}"))).unwrap();
        }
        let keychain = Arc::new(Counting { kept, tells_names, asked: Arc::clone(&asked) });
        let (folder, looked) = (tempfile::tempdir().unwrap(), Arc::new(Looked::default()));
        let keys = |wanted| {
            let file = folder.path().join("keys.json");
            let keys =
                ProviderKeys::with_keychain(Environment::default(), file, keychain.clone(), |_, _| true);
            Arc::new(keys.sharing(&looked, wanted))
        };
        let count = |name: &str| asked.lock().unwrap().iter().filter(|one| *one == name).count();
        keys(Wanted::Now).get("deepseek", &AUTO, &home()).await.unwrap();
        for _ in 0..2 {
            let round = ["openai", "deepseek", "google", "zai"].map(|name| {
                let keys = keys(Wanted::ForList);
                tokio::spawn(async move { keys.get(name, &AUTO, &home()).await.is_ok() })
            });
            let mut found = Vec::new();
            for one in round {
                found.push(one.await.unwrap());
            }
            assert_eq!(found, [true, true, false, false]);
        }
        let saved = keys(Wanted::ForList).saved(&["google", "deepseek", "openai"]).await;
        assert_eq!(saved, ["deepseek", "openai"]);
        let counts = ["openai", "deepseek", "google", "zai", "names"].map(count);
        assert_eq!(counts, [1, 1, others, others, 1], "the system tells the names: {tells_names}");
    }
}

/// Another window saves a key, and can't tell this one.
#[tokio::test]
async fn a_key_of_another_window_is_found_when_it_is_needed() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let counting = Counting { tells_names: true, asked: Arc::clone(&asked), ..Counting::default() };
    let keychain = Arc::new(counting);
    let (folder, looked) = (tempfile::tempdir().unwrap(), Arc::new(Looked::default()));
    let file = folder.path().join("keys.json");
    let keys = |wanted| {
        let keys = ProviderKeys::with_keychain(Environment::default(), &file, keychain.clone(), |_, _| true);
        keys.sharing(&looked, wanted)
    };
    let (now, list) = (keys(Wanted::Now), keys(Wanted::ForList));
    assert!(list.get("openai", &AUTO, &home()).await.is_err());
    assert!(now.get("openai", &AUTO, &home()).await.is_err());

    keychain.write("openai", &Secret::new("sk-one")).unwrap();
    assert!(list.get("openai", &AUTO, &home()).await.is_err(), "a list is as old as its names");
    let one = now.get("openai", &AUTO, &home()).await.unwrap();
    looked.again().await;
    assert_eq!(list.get("openai", &AUTO, &home()).await.unwrap().secret(), one.secret());

    keychain.write("openai", &Secret::new("sk-two")).unwrap();
    assert_eq!(now.get("openai", &AUTO, &home()).await.unwrap().secret().expose(), "sk-one");
    now.refused("openai", &one).await;
    let two = now.get("openai", &AUTO, &home()).await.unwrap();
    assert_eq!(two.secret().expose(), "sk-two");
    let before = asked.lock().unwrap().len();
    // Another agent was refused with the one before.
    now.refused("openai", &one).await;
    assert_eq!(now.get("openai", &AUTO, &home()).await.unwrap().secret(), two.secret());
    assert_eq!(asked.lock().unwrap().len(), before, "nobody is asked for what is known");
}
