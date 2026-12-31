//! Everything the program itself writes down that holds a key is on the list of what no command
//! and no tool may read.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a test may panic")]

mod support;

#[path = "../../mcp/tests/support/office.rs"]
#[allow(dead_code, reason = "shared with the tests of the crate")]
mod office;
#[path = "../../mcp/tests/support/web.rs"]
#[allow(dead_code, reason = "shared with the tests of the crate")]
mod web;

use std::path::{Path, PathBuf};

use blinkcode_testkit::Reply;
use office::{Manners, Office};
use serde_json::json;
use support::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    process::Command,
};

const SHARED: &str = "blnk_ak_1111111111111111one1";
const PROVIDER: &str = "sk-of-another-provider-0123456789";
const HEADER: &str = "of-a-server-0123456789";
const TYPED: &str = "typed by the person 0123456789";
/// At the end of each token that the scripted sign-in server gives out.
const TOKEN: &str = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";

/// A new file with a key in it that isn't on the list fails this. So does a key that is no
/// longer written, because then this looks for nothing.
#[tokio::test(flavor = "multi_thread")]
async fn every_file_with_a_key_is_on_the_list() {
    if std::env::var_os("BLINKCODE_TEST_LIST").is_some() {
        blinkcode_sandbox::private_places().iter().for_each(|place| println!("PLACE {}", place.display()));
        return;
    }
    // Where the person has moved our folders, too.
    let layouts: [&[(&str, &str)]; 3] =
        [&[], &[("BLINKCODE_HOME", "own")], &[("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data")]];
    for layout in layouts {
        let stage = Stage::new([Reply::text("done")]).await;
        write_every_key(&stage, layout).await;
        let places = listed(&stage, layout).await;
        let mut found = Vec::new();
        for file in files(stage.home.path()) {
            let bytes = std::fs::read(&file).unwrap();
            let holds = |key: &&str| bytes.windows(key.len()).any(|part| part == key.as_bytes());
            let keys: Vec<_> = [SHARED, PROVIDER, HEADER, TYPED, TOKEN].into_iter().filter(holds).collect();
            let is_listed = places.iter().any(|place| file.starts_with(place));
            assert!(keys.is_empty() || is_listed, "{} holds {keys:?} and is not listed", file.display());
            found.extend(keys);
        }
        for key in [SHARED, PROVIDER, HEADER, TYPED] {
            assert!(found.contains(&key), "{key} was written nowhere with {layout:?}");
        }
        // Other systems have a keychain, which isn't ours to write to here.
        assert_eq!(found.contains(&TOKEN), cfg!(target_os = "linux"), "{layout:?}");
    }
}

fn command(stage: &Stage, layout: &[(&str, &str)], args: &[&str]) -> Command {
    let mut command = stage.command(args);
    command.env_remove("BLINKCODE_HOME").env_remove("BLINK_API_KEY");
    command.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere");
    // Nobody in a test asks the real OpenAI whether a key works.
    command.env("https_proxy", "http://127.0.0.1:9");
    command.envs(layout.iter().map(|(name, folder)| (name, stage.home.path().join(folder))));
    command
}

/// In every way there is to give the program one.
async fn write_every_key(stage: &Stage, layout: &[(&str, &str)]) {
    let key = json!({"data": {"plan": "pro", "is_free_tier": false, "usage_monthly": 1.2}});
    stage.model.route("/api/v1/ai/key", Reply::json(key));
    let credits = json!({"data": {"remaining": 21.8, "plan_credits": 74.5}});
    stage.model.route("/api/v1/ai/credits", Reply::json(credits));
    let summary = json!({"balance": {"workspace": {"id": "wsp_1", "name": "Acme"}}});
    stage.model.route("/api/usage/summary", Reply::json(summary));
    let run = async |args: &[&str], stdin: &str| {
        let ended = stage.end(command(stage, layout, args), Some(stdin)).await;
        assert_eq!(ended.code, Some(0), "{args:?}: {}{}", ended.stdout, ended.stderr);
    };
    run(&["login", "--with-key"], SHARED).await;
    run(&["login", "openai", "--with-key", "--in-file"], PROVIDER).await;
    let header = format!("Authorization: Bearer {HEADER}");
    run(&["mcp", "add", "--scope", "user", "docs", "https://example.invalid/mcp", "-H", &header], "").await;
    run(&["-p", TYPED], "").await;
    if cfg!(target_os = "linux") {
        let office = Office::new(Manners { padding: TOKEN.len(), ..Manners::default() }).await;
        run(&["mcp", "add", "--scope", "user", "web", &office.web.url("/mcp")], "").await;
        sign_in(command(stage, layout, &["mcp", "login", "web", "--no-browser"]), &office).await;
    }
}

async fn sign_in(mut command: Command, office: &Office) {
    let mut child = command.spawn().unwrap();
    let mut said = BufReader::new(child.stderr.take().unwrap()).lines();
    let page = loop {
        let line = said.next_line().await.unwrap().expect("it shows an address");
        if line.starts_with("http") {
            break line;
        }
    };
    let back = office.visit(&page);
    let port = back.port().unwrap();
    let get =
        format!("GET {} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n", &back[url::Position::BeforePath..]);
    TcpStream::connect(("127.0.0.1", port)).await.unwrap().write_all(get.as_bytes()).await.unwrap();
    while said.next_line().await.unwrap().is_some() {}
    assert!(ended(child).await.code == Some(0));
}

/// The list as a program with the same variables has it, by real paths.
async fn listed(stage: &Stage, layout: &[(&str, &str)]) -> Vec<PathBuf> {
    let mut asked = Command::new(std::env::current_exe().unwrap());
    asked.args(["--exact", "every_file_with_a_key_is_on_the_list", "--nocapture"]);
    asked.env_clear().env("HOME", stage.home.path()).env("BLINKCODE_TEST_LIST", "1");
    asked.envs(layout.iter().map(|(name, folder)| (name, stage.home.path().join(folder))));
    let said = String::from_utf8(asked.output().await.unwrap().stdout).unwrap();
    let places = said.lines().filter_map(|line| line.strip_prefix("PLACE "));
    places.filter_map(|place| Path::new(place).canonicalize().ok()).collect()
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder.canonicalize().unwrap()).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path()).filter(|path| !path.is_symlink());
    paths.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}
