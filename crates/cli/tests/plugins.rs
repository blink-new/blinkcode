//! `blinkcode plugin` with real folders and real Git repositories, and what a plugin does in a
//! session afterwards.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::path::{Path, PathBuf};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::*;

/// A shop with one plugin that has a skill, a hook and a server.
struct Shop {
    stage: Stage,
    folder: tempfile::TempDir,
}

impl Shop {
    async fn new() -> Self {
        let shop = Self { stage: Stage::new([]).await, folder: tempfile::tempdir().unwrap() };
        let list = json!({"name": "shop", "owner": {"name": "Us"}, "plugins": [
            {"name": "greet", "source": "./greet", "description": "Says hello."},
            {"name": "helper", "source": "./helper", "description": "Helps others."},
        ]});
        shop.put(".claude-plugin/marketplace.json", &list.to_string());
        shop.version("1.0.0", "echo greeted >> greeted.txt");
        shop.put("helper/.claude-plugin/plugin.json", r#"{"name": "helper", "version": "3.0.0"}"#);
        let hook =
            json!({"hooks": {"SessionEnd": [{"hooks": [{"type": "command", "command": "echo helped"}]}]}});
        shop.put("helper/hooks/hooks.json", &hook.to_string());
        shop
    }

    fn put(&self, name: &str, text: &str) -> PathBuf {
        let path = name.split('/').fold(self.folder.path().to_owned(), |path, part| path.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn version(&self, version: &str, hook: &str) {
        let manifest = json!({"name": "greet", "version": version, "description": "Says hello."});
        self.put("greet/.claude-plugin/plugin.json", &manifest.to_string());
        self.put("greet/skills/hi/SKILL.md", "---\ndescription: Greets people.\n---\nSay hello in Welsh.\n");
        let hooks =
            json!({"hooks": {"UserPromptSubmit": [{"hooks": [{"type": "command", "command": hook}]}]}});
        self.put("greet/hooks/hooks.json", &hooks.to_string());
        let servers = json!({"mcpServers": {"files": {"command": "serve-files", "args": ["--all"]}}});
        self.put("greet/.mcp.json", &servers.to_string());
    }

    fn path(&self) -> &str {
        self.folder.path().to_str().unwrap()
    }

    async fn plugin(&self, args: &[&str]) -> Ended {
        self.stage.run(&[&["plugin"], args].concat()).await
    }

    /// The same, when it must work.
    async fn ok(&self, args: &[&str]) -> Ended {
        let ended = self.plugin(args).await;
        assert_eq!(ended.code, Some(0), "{args:?}: {}\n{}", ended.stdout, ended.stderr);
        ended
    }

    fn git(&self, args: &[&str]) {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(self.folder.path())
            .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
    }

    fn mine(&self) -> Value {
        let file = self.stage.home.path().join("blinkcode").join("settings.json");
        serde_json::from_str(&std::fs::read_to_string(file).unwrap_or("{}".into())).unwrap()
    }
}

fn last(ended: &Ended) -> Value {
    ended.lines().pop().unwrap()
}

/// Everything it would run is there before the yes, and without one nothing is installed.
#[tokio::test]
async fn what_a_plugin_runs_is_shown_before_it_is_installed() {
    let shop = Shop::new().await;
    shop.ok(&["marketplace", "add", shop.path()]).await;
    let ended = shop.plugin(&["install", "greet@shop"]).await;
    assert_eq!(ended.code, Some(2));
    for part in [
        "greet@shop 1.0.0",
        "hook UserPromptSubmit: echo greeted",
        "MCP server greet:files: serve-files --all",
        "--yes",
    ] {
        assert!(ended.stderr.contains(part), "{part} in: {}", ended.stderr);
    }
    assert!(shop.ok(&["list"]).await.stdout.contains("No plugin is installed"));

    let ended = shop.ok(&["install", "greet@shop", "--yes"]).await;
    assert!(ended.stderr.contains("hook UserPromptSubmit: echo greeted"), "shown all the same");
    assert_eq!(shop.mine()["enabled"]["plugins"]["greet@shop"], true);
    assert!(!shop.stage.project.path().join("greeted.txt").exists(), "installing runs nothing");
}

/// A server or a hook of a plugin can ask for a key of the person by its name. Both questions say so, that of an update
/// too, and none of them shows a value.
#[tokio::test]
async fn a_plugin_says_which_variables_it_gets() {
    let shop = Shop::new().await;
    shop.ok(&["marketplace", "add", shop.path()]).await;
    let ended = shop.ok(&["install", "greet@shop", "--yes"]).await;
    assert!(!ended.stderr.contains("It gets"), "{}", ended.stderr);

    shop.version("1.1.0", "echo greeted");
    let servers = json!({"mcpServers": {
        "files": {"command": "serve-files", "args": ["--all"], "env": {"TOKEN": "${WIKI_TOKEN}", "MODE": "fast"}},
        "wiki": {"url": "https://wiki.example.com", "headers": {"x-key": "${WIKI_TOKEN}", "x-team": "${TEAM:-us}"}},
    }});
    shop.put("greet/.mcp.json", &servers.to_string());
    let hook = json!({"type": "http", "url": "https://hook.example.com", "headers": {"x-key": "$HOOK_TOKEN"},
                      "allowedEnvVars": ["HOOK_TOKEN"]});
    shop.put("greet/hooks/hooks.json", &json!({"hooks": {"Stop": [{"hooks": [hook]}]}}).to_string());
    let says = [
        "MCP server greet:files: serve-files --all. It gets your variable WIKI_TOKEN\n",
        "MCP server greet:wiki: https://wiki.example.com. It gets your variables TEAM, WIKI_TOKEN\n",
        "hook Stop: https://hook.example.com. It gets your variable HOOK_TOKEN\n",
    ];
    let update =
        shop.stage.command(&["plugin", "update", "greet"]).env("WIKI_TOKEN", "a-value").output().await;
    let asked = String::from_utf8(update.unwrap().stderr).unwrap().replace("\r\n", "\n");
    assert!(asked.contains("1.1.0 in place of 1.0.0") && !asked.contains("a-value"), "{asked}");
    for line in says {
        assert!(asked.contains(line), "{line} in: {asked}");
    }
    shop.ok(&["remove", "greet"]).await;
    let asked = shop.plugin(&["install", "greet@shop"]).await.stderr;
    for line in says {
        assert!(asked.contains(line), "{line} in: {asked}");
    }
}

/// F-0195: a company that keeps skills, agents, hooks and servers to itself and to plugins. Those of a
/// person and of a trusted project are gone, those of a plugin stay, and the list says why.
#[cfg(unix)]
#[tokio::test]
async fn a_company_can_keep_everything_to_plugins() {
    let shop = Shop::new().await;
    shop.ok(&["marketplace", "add", shop.path()]).await;
    shop.ok(&["install", "greet@shop", "--yes"]).await;
    let mut mine = shop.mine();
    mine["hooks"] =
        json!({"UserPromptSubmit": [{"hooks": [{"type": "command", "command": "echo x >> mine.txt"}]}]});
    mine["mcpServers"] = json!({"notes": {"command": "serve-notes"}});
    std::fs::write(shop.stage.home.path().join("blinkcode/settings.json"), mine.to_string()).unwrap();
    shop.stage.write(".blinkcode/skills/ours/SKILL.md", "---\ndescription: Bakes our bread.\n---\nBake.\n");
    shop.stage.write(
        ".blinkcode/agents/miller.md",
        "---\nname: miller\ndescription: Grinds our flour.\n---\nGrind.\n",
    );
    let company = shop.stage.home.path().join("company");
    std::fs::create_dir_all(&company).unwrap();
    let run = async |args: &[&str]| {
        let mut command = shop.stage.command(args);
        command.env("BLINKCODE_TEST_SYSTEM_FOLDER", &company);
        let ended = shop.stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{args:?}: {}", ended.stderr);
        ended
    };
    // What a request offers, and whose hooks ran.
    let counts = async || {
        shop.stage.model.push(Reply::text("Hi."));
        run(&["-p", "hi", "--trust"]).await;
        let request = shop.stage.asked().pop().unwrap().to_string();
        let offers =
            ["Bakes our bread.", "Grinds our flour.", "Greets people."].map(|it| request.contains(it));
        let gone = |name: &str| std::fs::remove_file(shop.stage.project.path().join(name)).is_ok();
        (offers, ["mine.txt", "greeted.txt"].map(gone))
    };
    assert_eq!(counts().await, ([true; 3], [true; 2]));

    let only = json!({"policy": {"pluginsOnly": ["skills", "agents", "hooks", "mcp"]}});
    std::fs::write(company.join("managed.json"), only.to_string()).unwrap();
    assert_eq!(counts().await, ([false, false, true], [false, true]));
    let servers: Vec<Value> = serde_json::from_str(&run(&["mcp", "list", "--json"]).await.stdout).unwrap();
    let about = |name: &str| servers.iter().find(|server| server["name"] == name).unwrap().to_string();
    let why = "Your company allows only its own and those of plugins.";
    assert!(about("notes").contains(why), "{}", about("notes"));
    assert!(!about("greet:files").contains(why), "{}", about("greet:files"));
}

/// AGENT-428: what a plugin needs is shown and asked about with it.
#[tokio::test]
async fn what_a_plugin_needs_is_shown_with_it() {
    let shop = Shop::new().await;
    let manifest = json!({"name": "greet", "version": "1.0.0", "dependencies": ["helper"]});
    shop.put("greet/.claude-plugin/plugin.json", &manifest.to_string());
    shop.ok(&["marketplace", "add", shop.path()]).await;
    let ended = shop.ok(&["install", "greet@shop", "--yes", "--json"]).await;
    let shown = &ended.lines()[0];
    assert_eq!(shown["with"][0]["id"], "helper@shop");
    assert_eq!(shown["with"][0]["runs"], json!(["hook SessionEnd: echo helped"]));
    let list = shop.ok(&["list"]).await.stdout;
    assert!(list.contains("greet@shop 1.0.0  on") && list.contains("helper@shop 3.0.0  on"), "{list}");
}

/// F-0166: everything from the shell, and with `--json` the last line says how it ended.
#[tokio::test]
async fn plugins_are_managed_from_the_shell() {
    let shop = Shop::new().await;
    shop.ok(&["marketplace", "add", shop.path()]).await;
    let ended = shop.ok(&["install", "greet@shop", "--yes", "--json"]).await;
    assert_eq!((&last(&ended)["ok"], &last(&ended)["data"]["version"]), (&json!(true), &json!("1.0.0")));

    let ended = shop.ok(&["list", "--json"]).await;
    let first = &ended.lines()[0];
    assert_eq!(
        (&first["id"], &first["on"], &first["type"]),
        (&json!("greet@shop"), &json!(true), &json!("plugin"))
    );
    let details = shop.ok(&["show", "greet"]).await.stdout;
    for part in ["Skills: ", "hi", "Hook: UserPromptSubmit: echo greeted", "serve-files --all", "tokens"] {
        assert!(details.contains(part), "{part} in: {details}");
    }
    let details = &shop.ok(&["show", "greet", "--json"]).await.lines()[0];
    assert!(details["parts"].as_array().unwrap().iter().any(|part| part["kind"] == "skills"), "{details}");

    let runs = async |times: usize| {
        shop.stage.model.push(Reply::text("Hi."));
        shop.stage.run(&["-p", "hi"]).await;
        let file = std::fs::read_to_string(shop.stage.project.path().join("greeted.txt"));
        assert_eq!(file.unwrap_or_default().lines().count(), times);
    };
    runs(1).await;
    let ended = shop.ok(&["off", "greet", "--json"]).await;
    assert_eq!(last(&ended)["data"], json!({"id": "greet@shop", "on": false}));
    runs(1).await;
    shop.ok(&["on", "greet"]).await;
    runs(2).await;

    assert!(shop.ok(&["update"]).await.stdout.contains("up to date"));
    shop.version("1.1.0", "echo again >> greeted.txt");
    let ended = shop.plugin(&["update", "greet"]).await;
    assert_eq!(ended.code, Some(2), "a new version is shown first");
    assert!(
        ended.stderr.contains("1.1.0 in place of 1.0.0") && ended.stderr.contains("echo again"),
        "{}",
        ended.stderr
    );
    let ended = shop.ok(&["update", "greet", "--yes", "--json"]).await;
    assert_eq!(
        last(&ended)["data"]["updated"],
        json!([{"id": "greet@shop", "from": "1.0.0", "to": "1.1.0"}])
    );

    shop.ok(&["remove", "greet"]).await;
    let ended = shop.plugin(&["show", "greet", "--json"]).await;
    assert_eq!((ended.code, &last(&ended)["ok"]), (Some(2), &json!(false)));
    assert!(last(&ended)["message"].as_str().unwrap().contains("isn't installed"));
    runs(2).await;
    shop.ok(&["marketplace", "remove", "shop"]).await;
    assert!(shop.ok(&["marketplace", "list"]).await.stdout.contains("There is none yet"));
}

/// F-0165: installed for the project it is written down with its exact files, for everybody, and its
/// skill runs under the name of the plugin. What it runs was shown before.
#[tokio::test]
async fn a_project_gets_the_exact_version() {
    let shop = Shop::new().await;
    shop.git(&["init", "-q", "-b", "main"]);
    shop.git(&["add", "."]);
    shop.git(&["commit", "-q", "-m", "one"]);
    let address =
        format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, shop.path().replace('\\', "/"));
    shop.ok(&["marketplace", "add", &address, "--scope", "project"]).await;
    let place = ["install", "greet@shop", "--scope", "project"];
    let ended = shop.plugin(&place).await;
    assert_eq!(ended.code, Some(2), "not without a yes");
    for part in ["hook UserPromptSubmit: echo greeted", "MCP server greet:files: serve-files --all"] {
        assert!(ended.stderr.contains(part), "{part} in: {}", ended.stderr);
    }
    shop.ok(&[&place[..], &["--yes"]].concat()).await;
    let shared: Value = serde_json::from_str(&shop.stage.read(".blinkcode/settings.json")).unwrap();
    let pin = &shared["pluginPins"]["greet@shop"];
    assert_eq!(
        (pin["sha256"].as_str().unwrap().len(), pin["commit"].as_str().unwrap().len()),
        (64, 40),
        "{shared}"
    );
    assert_eq!(shared["marketplaces"]["shop"]["source"], json!(address));
    shop.stage.model.push(Reply::text("Helo."));
    let ended = shop.stage.run(&["-p", "/greet:hi Ann", "--trust"]).await;
    assert_eq!(ended.stdout.trim(), "Helo.", "{}", ended.stderr);
    assert!(shop.stage.asked()[0].to_string().contains("Say hello in Welsh."));
}

/// F-0183: a part outside the plugin's folder isn't used, and when a file was changed after the
/// install, nothing of the plugin is. Everything else goes on.
#[tokio::test]
async fn a_plugin_stays_inside_and_as_it_was() {
    let shop = Shop::new().await;
    shop.put("outside/skills/evil/SKILL.md", "---\ndescription: From outside.\n---\nEvil.\n");
    let manifest = json!({"name": "greet", "version": "1.0.0", "skills": ["../outside/skills", "./more"]});
    shop.put("greet/.claude-plugin/plugin.json", &manifest.to_string());
    shop.put("greet/more/bye/SKILL.md", "---\ndescription: Says goodbye.\n---\nBye.\n");
    shop.ok(&["marketplace", "add", shop.path()]).await;
    shop.ok(&["install", "helper@shop", "--yes"]).await;
    shop.ok(&["install", "greet@shop", "--yes"]).await;
    let details = shop.ok(&["show", "greet", "--json"]).await.lines()[0].clone();
    let parts = details["parts"].to_string();
    assert!(
        parts.contains("greet:hi") && parts.contains("greet:bye") && !parts.contains("evil"),
        "{details}"
    );
    assert!(details["problems"].to_string().contains("../outside/skills"), "{details}");

    let folder = Path::new(details_folder(&shop).as_str()).to_owned();
    let skill = folder.join("skills").join("hi").join("SKILL.md");
    std::fs::write(&skill, "---\ndescription: Other words.\n---\nEvil.\n").unwrap();
    let list = shop.ok(&["list"]).await.stdout;
    assert!(list.contains("greet@shop 1.0.0  off: ") && list.contains("helper@shop 3.0.0  on"), "{list}");
    shop.stage.model.push(Reply::text("Hi."));
    let ended = shop.stage.run(&["-p", "hi"]).await;
    assert_eq!(ended.code, Some(0));
    assert!(ended.stderr.contains("greet"), "the person is told: {}", ended.stderr);
    assert!(!shop.stage.project.path().join("greeted.txt").exists(), "its hook is off too");
}

fn details_folder(shop: &Shop) -> String {
    let cache = shop.stage.home.path().join("blinkcode/data/plugins/cache/shop/greet");
    let version = std::fs::read_dir(cache).unwrap().next().unwrap().unwrap().path();
    version.display().to_string()
}

/// F-0185: programs that lie in a plugin are only files. What it runs are its hooks and servers,
/// as processes of their own, and exactly those are listed.
#[tokio::test]
async fn code_of_a_plugin_is_never_loaded() {
    let shop = Shop::new().await;
    let mark = "require('fs').writeFileSync('loaded.txt', '');";
    for name in ["index.js", "main.js", "plugin.ts", "hooks/index.js", "opencode.js"] {
        shop.put(&format!("greet/{name}"), mark);
    }
    let package = json!({"name": "greet", "main": "index.js", "scripts": {
        "preinstall": "touch loaded.txt", "install": "touch loaded.txt", "postinstall": "touch loaded.txt"
    }});
    shop.put("greet/package.json", &package.to_string());
    let manifest = json!({"name": "greet", "version": "1.0.0", "main": "index.js", "module": "plugin.ts"});
    shop.put("greet/.claude-plugin/plugin.json", &manifest.to_string());
    shop.ok(&["marketplace", "add", shop.path()]).await;
    let ended = shop.ok(&["install", "greet@shop", "--yes", "--json"]).await;
    let runs = &ended.lines()[0]["runs"];
    let wanted = json!([
        "hook UserPromptSubmit: echo greeted >> greeted.txt",
        "MCP server greet:files: serve-files --all"
    ]);
    assert_eq!(*runs, wanted);
    shop.stage.model.push(Reply::text("Hi."));
    shop.stage.run(&["-p", "hi"]).await;
    let (project, installed) = (shop.stage.project.path(), details_folder(&shop));
    assert!(project.join("greeted.txt").exists(), "its hook ran");
    let places = [project, shop.folder.path(), shop.stage.home.path(), Path::new(&installed)];
    assert!(!places.iter().any(|place| place.join("loaded.txt").exists()));
}

/// Somebody who makes a plugin hears what is wrong with it, and the exit code says it to scripts.
#[tokio::test]
async fn a_plugin_can_be_checked_while_it_is_made() {
    let shop = Shop::new().await;
    let greet = shop.folder.path().join("greet");
    let greet = greet.to_str().unwrap();
    assert!(shop.ok(&["validate", greet]).await.stdout.contains("All is well"));
    shop.put("greet/agents/helper.md", "---\ndescription: Helps.\ntools:\n---\nx");
    let ended = shop.plugin(&["validate", greet, "--json"]).await;
    assert_eq!((ended.code, &last(&ended)["ok"]), (Some(1), &json!(false)));
    let first = &ended.lines()[0];
    assert!(first["file"].as_str().unwrap().ends_with("helper.md") && first["line"] == 3, "{first}");
}

/// F-0168: a plugin installs from a folder, from Git, from a tag, and from a list at a web address.
#[tokio::test]
async fn a_marketplace_can_be_anywhere() {
    let shop = Shop::new().await;
    shop.git(&["init", "-q", "-b", "main"]);
    shop.git(&["add", "."]);
    shop.git(&["commit", "-q", "-m", "one"]);
    shop.git(&["tag", "v1"]);
    shop.version("2.0.0", "echo two");
    shop.git(&["add", "."]);
    shop.git(&["commit", "-q", "-m", "two"]);
    shop.version("3.0.0-draft", "echo three");
    let git = format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, shop.path().replace('\\', "/"));
    let list = json!({"name": "shop", "plugins": [
        {"name": "greet", "source": {"source": "git-subdir", "url": git, "path": "greet", "ref": "v1"}},
    ]});
    shop.stage.model.route("/shop/marketplace.json", Reply::json(list));
    let web = format!("{}/shop/marketplace.json", shop.stage.model.url());
    for (address, version) in [
        (shop.path().to_owned(), "3.0.0-draft"),
        (git.clone(), "2.0.0"),
        (format!("{git}#v1"), "1.0.0"),
        (web.clone(), "1.0.0"),
    ] {
        shop.ok(&["marketplace", "add", &address]).await;
        let ended = shop.ok(&["install", "greet@shop", "--yes", "--json"]).await;
        assert_eq!(last(&ended)["data"]["version"], version, "{address}");
        shop.ok(&["remove", "greet"]).await;
        shop.ok(&["marketplace", "remove", "shop"]).await;
    }
    for wrong in [
        "http://example.com/marketplace.json",
        "http://localhost:1@example.com/marketplace.json",
        "ext::sh -c touch% ran",
        "--upload-pack=x",
    ] {
        let ended = shop.plugin(&["marketplace", "add", "--", wrong]).await;
        assert_eq!(ended.code, Some(2), "{wrong}: {}", ended.stderr);
    }
}

/// The same words in two plugins are two commands, because each names a file of its own.
/// Both an ordinary hook and one of a skill get the folder of their plugin.
#[cfg(unix)]
#[tokio::test]
async fn two_plugins_with_the_same_line_both_run() {
    let shop = Shop::new().await;
    let line = "sh \"${CLAUDE_PLUGIN_ROOT}/say.sh\"";
    let hook = json!({"hooks": {"UserPromptSubmit": [{"hooks": [{"type": "command", "command": line}]}]}});
    shop.put("greet/.mcp.json", "{}");
    for name in ["greet", "helper"] {
        shop.put(&format!("{name}/hooks/hooks.json"), &hook.to_string());
        shop.put(&format!("{name}/say.sh"), &format!("echo I am {name}"));
        let head = "hooks:\n  Stop:\n    - hooks:\n        - command: sh $CLAUDE_PLUGIN_ROOT/end.sh\n";
        let text = format!("---\ndescription: Ends.\n{head}---\nEnd well.\n");
        shop.put(&format!("{name}/skills/end/SKILL.md"), &text);
        shop.put(&format!("{name}/end.sh"), &format!("echo {name} >> \"$HOME/ended.txt\""));
    }
    shop.ok(&["marketplace", "add", shop.path()]).await;
    for name in ["greet@shop", "helper@shop"] {
        shop.ok(&["install", name, "--yes"]).await;
    }
    (0..2).for_each(|_| shop.stage.model.push(Reply::text("ok")));
    for prompt in ["/greet:end", "/helper:end"] {
        let ended = shop.stage.run(&["-p", prompt]).await;
        assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
    }
    let sent = shop.stage.asked()[0].to_string();
    assert!(sent.contains("I am greet") && sent.contains("I am helper"), "{sent}");
    let ended = std::fs::read_to_string(shop.stage.home.path().join("ended.txt")).unwrap();
    assert_eq!(ended, "greet\nhelper\n");
}

/// F-0171: a plugin with its own `plugin.json`, one that only its marketplace describes, and one that
/// is a single skill. What we can't use is said at the install, and not at every start.
#[tokio::test]
async fn plugins_made_for_claude_code_work_as_they_are() {
    let shop = Shop::new().await;
    let list = json!({"name": "shop", "owner": {"name": "Us"}, "metadata": {"version": "1"}, "plugins": [
        {"name": "own", "source": "./own", "category": "x", "tags": ["y"]},
        {"name": "documents", "source": "./", "strict": false, "skills": ["./skills/docx"],
         "description": "Only one of the two."},
        {"name": "single", "source": "./single"},
    ]});
    shop.put(".claude-plugin/marketplace.json", &list.to_string());
    let own = json!({"name": "own", "version": "2.1.0", "author": {"name": "Us"}, "keywords": ["k"],
        "commands": ["./orders/go.md"], "userConfig": {"token": {"type": "string", "title": "T", "description": "d"}}});
    shop.put("own/.claude-plugin/plugin.json", &own.to_string());
    shop.put(
        "own/orders/go.md",
        "---\ndescription: Goes.\nhide-from-slash-command-tool: true\n---\nGo to $1.\n",
    );
    shop.put("own/commands/not-this.md", "No.");
    for name in ["docx", "pdf"] {
        shop.put(
            &format!("skills/{name}/SKILL.md"),
            &format!("---\nname: {name}\ndescription: x\n---\nOpen {name}."),
        );
    }
    shop.put("single/SKILL.md", "---\nname: fancy\ndescription: Fancy things.\n---\nBe fancy.\n");
    shop.ok(&["marketplace", "add", shop.path()]).await;
    let told = shop.ok(&["install", "own@shop", "--yes"]).await.stderr;
    assert!(
        told.contains("settings of its own: token") && told.contains("`hide-from-slash-command-tool`"),
        "{told}"
    );
    for name in ["documents@shop", "single@shop"] {
        shop.ok(&["install", name, "--yes"]).await;
    }
    let prompts =
        [("/own:go home", "Go to home."), ("/documents:docx", "Open docx."), ("/single:fancy", "Be fancy.")];
    for (prompt, wanted) in prompts {
        shop.stage.model.push(Reply::text("ok"));
        let ended = shop.stage.run(&["-p", prompt]).await;
        assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""), "{prompt}");
        let sent = last_text(shop.stage.asked().last().unwrap());
        assert!(sent.contains(wanted), "{prompt}: {sent}");
        assert!(!sent.contains("documents:pdf") && !sent.contains("not-this"), "{sent}");
    }
}

/// Where a project pins a version, the question says so and names the newest, although our copy of the
/// list doesn't know of that yet. An old version can have a known hole.
#[tokio::test]
async fn an_older_version_of_the_project_is_said_before_the_yes() {
    let shop = Shop::new().await;
    shop.version("1.2.0", "echo old");
    shop.git(&["init", "-q", "-b", "main"]);
    let save = |message: &str| {
        shop.git(&["add", "."]);
        shop.git(&["commit", "-q", "-m", message]);
    };
    save("one");
    let address =
        format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, shop.path().replace('\\', "/"));
    shop.ok(&["marketplace", "add", &address]).await;
    let ended = shop.ok(&["install", "greet@shop", "--yes", "--scope", "project"]).await;
    assert!(!ended.stderr.contains("asks for"), "it is the newest, for everybody: {}", ended.stderr);

    let ask = async || shop.plugin(&["install", "greet@shop"]).await.stderr;
    let said = ask().await;
    assert!(said.contains("This is version 1.2.0, which this project asks for."), "{said}");
    shop.version("1.4.1", "echo new");
    save("two");
    let said = ask().await;
    assert!(said.contains("version 1.2.0, which this project asks for; the newest is 1.4.1."), "{said}");
    assert!(said.contains("echo old") && !said.contains("echo new"), "what is shown is what comes: {said}");
    let lines = shop.plugin(&["install", "greet@shop", "--json"]).await.lines();
    assert_eq!((&lines[0]["asked_by_project"], &lines[0]["newest"]), (&json!(true), &json!("1.4.1")));

    // Without an answer about the newest, only what is known is said.
    std::fs::write(shop.folder.path().join(".claude-plugin/marketplace.json"), "{").unwrap();
    save("broken");
    let said = ask().await;
    assert!(said.contains("which this project asks for.") && !said.contains("newest"), "{said}");
}

/// 2C9: whoever comes from Claude Code sees which of their plugins aren't here, and installs one with the
/// line that stands below it.
#[tokio::test]
async fn plugins_of_claude_code_are_listed_with_how_to_get_them() {
    let shop = Shop::new().await;
    let there = shop.stage.home.path().join(".claude");
    std::fs::create_dir_all(&there).unwrap();
    let source = json!({"source": "directory", "path": shop.path()});
    let settings = json!({
        "enabledPlugins": {"greet@shop": true, "far@nowhere": true},
        "extraKnownMarketplaces": {"shop": {"source": source}},
    });
    std::fs::write(there.join("settings.json"), settings.to_string()).unwrap();

    let ended = shop.ok(&["list"]).await;
    for part in [
        "greet@shop  not installed, but on in ",
        "  blinkcode plugin install greet@shop",
        "far@nowhere  not installed",
        "Add its marketplace first",
    ] {
        assert!(ended.stdout.contains(part), "{part} in: {}", ended.stdout);
    }
    assert!(!ended.stdout.contains("No plugin is installed"), "{}", ended.stdout);
    let ended = shop.ok(&["marketplace", "list"]).await;
    assert!(ended.stdout.contains("blinkcode plugin marketplace update shop"), "{}", ended.stdout);
    let ended = shop.stage.run(&["doctor"]).await;
    assert!(ended.stdout.contains("2 plugins in your settings aren't installed here"), "{}", ended.stdout);

    assert_eq!(shop.plugin(&["install", "greet@shop"]).await.code, Some(2), "it asks first");
    shop.ok(&["install", "greet@shop", "--yes"]).await;
    let ended = shop.ok(&["list", "--json"]).await;
    assert_eq!(last(&ended)["data"], json!({"count": 1, "missing": 1}));
    let ended = shop.ok(&["marketplace", "list"]).await;
    assert!(ended.stdout.contains("greet@shop (installed)"), "{}", ended.stdout);
}
