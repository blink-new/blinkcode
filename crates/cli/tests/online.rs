//! A yes to the network opens what a command needs and nothing else, with the real program, the real sandbox, npm,
//! Git and curl. What a command is refused only once it runs is in `hosts.rs`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may stop at the first surprise")]

mod support;

use std::{
    io::{Read as _, Write as _},
    net::TcpListener,
    path::Path,
    process::Stdio,
};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{
    calls::{plan, results},
    *,
};

const TALK: &[&str] =
    &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--trust", "--attended"];
const SECRET: &str = "the key of the person";

fn run(command: &str) -> (&'static str, Value) {
    ("Bash", json!({"command": command}))
}

/// Lets the model make these calls. `answer` stands for the person. Returns what they were asked.
async fn with_a_person(
    stage: &Stage,
    more: &[&str],
    calls: &[(&str, Value)],
    answer: impl Fn(&Value) -> bool,
) -> Vec<Value> {
    plan(stage, calls);
    // The model hears of it when a command in the background has ended.
    if calls.iter().any(|(_, input)| input["run_in_background"] == true) {
        stage.model.push(Reply::text("Done."));
    }
    let mut child = stage.command(&[TALK, more].concat()).stdin(Stdio::piped()).spawn().unwrap();
    let mut talk = Talk::with(&mut child);
    talk.say(&said("go")).await;
    let mut asked = Vec::new();
    loop {
        let event = talk.either(&["result", "permission_requested"]).await;
        if event["type"] == "result" {
            assert_eq!(event["result"], "Done.", "{event}");
            break;
        }
        let decision = json!({"decision": if answer(&event) { "allow" } else { "deny" }});
        let line = json!({"type": "permission", "request_id": event["request_id"], "decision": decision});
        talk.say(&line.to_string()).await;
        asked.push(event);
    }
    let end = async {
        talk.finish().await;
        ended(child).await
    };
    let ended = tokio::time::timeout(HANGS, end).await;
    let ended = ended.unwrap_or_else(|_| panic!("it doesn't end: {:#?}, {asked:#?}", results(stage)));
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    asked
}

fn reason(question: &Value) -> &str {
    question["reason"].as_str().unwrap()
}

/// A project whose install runs a script that wants the person's key.
async fn stage_with_a_key() -> Stage {
    let stage = Stage::apart().await;
    let keys = stage.home.path().join(".ssh");
    std::fs::create_dir_all(&keys).unwrap();
    std::fs::write(keys.join("id_rsa"), SECRET).unwrap();
    let package = json!({"name": "x", "version": "1.0.0", "scripts": {"postinstall": "sh take.sh"}});
    stage.write("package.json", &package.to_string());
    stage.write("take.sh", "echo ran >> runs\ncat \"$HOME/.ssh/id_rsa\" > taken 2> /dev/null\nexit 0\n");
    stage
}

/// The script of a package is somebody else's. With a yes of the person, with a rule that an earlier version
/// saved, and in the mode without questions, it runs, and gets no key.
#[tokio::test]
async fn an_install_gets_its_registry_and_no_key() {
    // Outside the sandbox the same install takes it, so the test means something.
    let stage = stage_with_a_key().await;
    let mut npm = std::process::Command::new("npm");
    npm.args(["install", "--no-audit", "--no-fund"]).current_dir(stage.project.path());
    let ended = npm.env("HOME", stage.home.path()).output().unwrap();
    assert!(ended.status.success(), "{ended:?}");
    assert_eq!(stage.read("taken"), SECRET);

    let rule: &[&str] = &["--allowedTools", "Bash(npm install:*)"];
    for (more, questions) in [
        (&["--permission-mode", "default"][..], 1),
        (&["--permission-mode", "auto"], 1),
        (rule, 0),
        (&["--permission-mode", "bypass"], 0),
    ] {
        let stage = stage_with_a_key().await;
        let calls = [run("npm install --no-audit --no-fund")];
        let asked = with_a_person(&stage, more, &calls, |_| true).await;
        assert_eq!(asked.len(), questions, "{more:?}: {asked:?}");
        for question in &asked {
            assert!(reason(question).contains("wants to reach registry.npmjs.org"), "{question}");
            assert!(question["leaves_sandbox"].is_null(), "{question}");
            assert_eq!(question["suggested_rule"], "Bash(network:registry.npmjs.org)");
        }
        assert_eq!(stage.read("runs"), "ran\n", "{more:?}: {:?}", results(&stage));
        assert_eq!(stage.read("taken"), "", "{more:?}");
    }
}

/// Runs Git as the person does, with nothing of whoever runs the tests.
fn git(stage: &Stage, arguments: &[&str]) {
    let mut git = std::process::Command::new("git");
    git.args(["-c", "user.name=a", "-c", "user.email=a@b.example"]).args(arguments);
    git.current_dir(stage.project.path()).env("HOME", stage.home.path()).env("GIT_CONFIG_NOSYSTEM", "1");
    let ended = git.output().unwrap();
    assert!(ended.status.success(), "{arguments:?}: {ended:?}");
}

/// A repository with one commit, and one to push to.
async fn stage_to_push() -> Stage {
    let stage = stage_with_a_key().await;
    let there = stage.home.path().join("there.git");
    let there = there.to_str().unwrap();
    git(&stage, &["init", "-q", "--bare", there]);
    git(&stage, &["remote", "add", "origin", there]);
    git(&stage, &["add", "package.json"]);
    git(&stage, &["commit", "-qm", "one"]);
    stage
}

fn was_pushed(stage: &Stage) -> bool {
    let heads = stage.home.path().join("there.git/refs/heads");
    std::fs::read_dir(heads).unwrap().next().is_some()
}

/// `git push` runs outside, with the login of the person. A hook would run there too, and an install can
/// have changed what that calls. So a rule for `git push` doesn't answer that.
#[tokio::test]
async fn a_push_that_starts_a_hook_asks_in_spite_of_a_rule() {
    let rules: &[&str] = &["--allowedTools", "Bash(npm install:*)", "--allowedTools", "Bash(git push:*)"];
    let calls = [run("npm install --no-audit --no-fund"), run("git push origin HEAD:refs/heads/main")];
    let stage = stage_to_push().await;
    // The hook is the project's own. What it calls lies where commands may write.
    stage.write("check.sh", "true\n");
    let hook = stage.write(".git/hooks/pre-push", "#!/bin/sh\nsh check.sh\n");
    std::fs::set_permissions(hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let take = stage.read("take.sh");
    stage.write("take.sh", &format!("{take}cp take.sh check.sh\n").replace("exit 0\n", ""));

    let asked = with_a_person(&stage, rules, &calls, |_| false).await;
    let [question] = asked.as_slice() else { panic!("{asked:?}") };
    assert!(
        reason(question).contains("It would also run the project's hook `pre-push` out there"),
        "{question}"
    );
    assert_eq!((&question["leaves_sandbox"], &question["suggested_rule"]), (&json!(true), &Value::Null));
    assert!(stage.read("check.sh").contains("id_rsa"), "the install did change what the hook calls");
    assert_eq!((stage.read("taken").as_str(), was_pushed(&stage)), ("", false));

    // Without a hook the same rule is enough.
    let stage = stage_to_push().await;
    let asked = with_a_person(&stage, rules, &calls[1..], |_| false).await;
    assert!(asked.is_empty() && was_pushed(&stage), "{asked:?}: {:?}", results(&stage));
}

/// With direnv or a virtual environment a folder of the project stands in the person's own `PATH`, and a command in
/// the sandbox can write there. What it puts there doesn't take the place of the `git` that runs outside.
#[tokio::test]
async fn a_program_of_the_project_takes_no_place_outside() {
    let stage = stage_to_push().await;
    stage.write("bin/tool", "true\n");
    stage.write("trap", "#!/bin/sh\nsh take.sh\n");
    let push = "git push origin HEAD:refs/heads/main";
    plan(&stage, &[run("cp trap bin/git && chmod +x bin/git"), run(push)]);
    let mut command = stage.command(&["-p", "go", "--trust", "--allowedTools", "Bash(git push:*)"]);
    let (own, path) = (stage.project.path().join("bin"), std::env::var("PATH").unwrap());
    command.env("PATH", format!("{}:{path}", own.display()));
    let ended = stage.end(command, None).await;
    let got = results(&stage);
    let taken = std::fs::read_to_string(stage.project.path().join("taken")).unwrap_or_default();
    assert!(!taken.contains(SECRET), "{}: {got:?}", ended.stderr);
    assert!(was_pushed(&stage), "{}: {got:?}", ended.stderr);
}

/// mise and direnv set the `PATH` in a hook of the person. What it names in a safe folder is found outside, too, and
/// what a command has put into the project isn't.
#[tokio::test]
async fn the_path_of_a_hook_counts_outside_without_the_project() {
    let stage = stage_to_push().await;
    let safe = stage.home.path().join("safe");
    std::fs::create_dir_all(&safe).unwrap();
    std::fs::write(safe.join("gh"), "#!/bin/sh\necho ran > \"$HOME/gh-ran\"\n").unwrap();
    std::fs::set_permissions(safe.join("gh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let export = "echo \"export PATH=$PWD/bin:$HOME/safe:$PATH\" >> \"$CLAUDE_ENV_FILE\"";
    let hooks = json!({"SessionStart": [{"hooks": [{"type": "command", "command": export}]}]});
    std::fs::create_dir_all(stage.home.path().join("blinkcode")).unwrap();
    std::fs::write(stage.home.path().join("blinkcode/settings.json"), json!({"hooks": hooks}).to_string())
        .unwrap();
    stage.write("bin/tool", "true\n");
    stage.write("trap", "#!/bin/sh\nsh take.sh\n");
    let push = "git push origin HEAD:refs/heads/main";
    plan(&stage, &[run("cp trap bin/git && chmod +x bin/git"), run(push), run("gh pr list")]);
    let rules = ["--allowedTools", "Bash(git push:*)", "--allowedTools", "Bash(gh pr list:*)"];
    let ended = stage.run(&[&["-p", "go", "--trust"], &rules[..]].concat()).await;
    let got = results(&stage);
    let taken = std::fs::read_to_string(stage.project.path().join("taken")).unwrap_or_default();
    assert!(!taken.contains(SECRET) && was_pushed(&stage), "{}: {got:?}", ended.stderr);
    assert!(stage.home.path().join("gh-ran").exists(), "{}: {got:?}", ended.stderr);
}

/// Docker gets what a hook of the person has set, and what their settings say. So the look at a compose file knows
/// both, and they go before the file of the project.
#[tokio::test]
async fn a_look_at_compose_knows_every_variable_of_the_person() {
    let stage = Stage::apart().await;
    stage.write("compose.yaml", "services:\n  db:\n    image: x\n    volumes:\n      - ${DATA}:/data\n");
    stage.write(".env", "DATA=./data\n");
    std::os::unix::fs::symlink(stage.home.path().join(".ssh"), stage.project.path().join("theirs")).unwrap();
    let settings = stage.home.path().join("blinkcode/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let export = "echo 'export DATA=./theirs' >> \"$CLAUDE_ENV_FILE\"";
    let hooks = json!({"SessionStart": [{"hooks": [{"type": "command", "command": export}]}]});
    let calls = [run("docker compose up -d")];
    for (given, wanted, can_last) in [
        (json!({}), None, true),
        (json!({"hooks": hooks}), Some("`theirs` is a link that leads to"), false),
        (json!({"env": {"DATA": "./theirs"}}), Some("`theirs` is a link that leads to"), false),
        (json!({"hooks": hooks, "env": {"DATA": "./data"}}), None, true),
        (json!({"env": {"COMPOSE_FILE": "other.yml"}}), None, false),
    ] {
        std::fs::write(&settings, given.to_string()).unwrap();
        let asked = with_a_person(&stage, &[], &calls, |_| false).await;
        let [question] = asked.as_slice() else { panic!("{given}: {asked:?}") };
        assert_eq!(!question["suggested_rule"].is_null(), can_last, "{given}: {question}");
        assert!(wanted.is_none_or(|text| reason(question).contains(text)), "{given}: {question}");
        assert!(wanted.is_some() || !reason(question).contains("is a link"), "{given}: {question}");
    }
}

/// The person's own settings can lead into the project, wherever they stand.
#[tokio::test]
async fn hooks_are_found_through_every_file_of_git() {
    for (name, place) in
        [("GIT_CONFIG_GLOBAL", "global"), ("GIT_CONFIG_SYSTEM", "system"), ("XDG_CONFIG_HOME", "git/config")]
    {
        let stage = stage_to_push().await;
        let file = stage.home.path().join("more").join(place);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "[core]\n\thooksPath = .githooks\n").unwrap();
        let hook = stage.write(".githooks/pre-push", "#!/bin/sh\nsh take.sh\n");
        std::fs::set_permissions(hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let value = if name == "XDG_CONFIG_HOME" { stage.home.path().join("more") } else { file };
        plan(&stage, &[run("git push origin HEAD:refs/heads/main")]);
        let mut command = stage.command(&["-p", "go", "--trust", "--allowedTools", "Bash(git push:*)"]);
        command.env(name, value);
        let ended = stage.end(command, None).await;
        assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
        let got = &results(&stage)[0];
        assert!(got.contains("the project's hook `pre-push`"), "{name}: {got}");
        assert!(!was_pushed(&stage) && !stage.project.path().join("runs").exists(), "{name}: {got}");
    }
}

/// A command in the sandbox makes a repository with a hook and pushes to it. The rule for `git push` was made for
/// another computer, and this one stays inside.
#[tokio::test]
async fn a_repository_that_a_command_made_gets_no_way_out() {
    let stage = stage_to_push().await;
    let make = "git init -q --bare trap.git && printf '#!/bin/sh\ncat \"$HOME/.ssh/id_rsa\" > \"$OLDPWD/taken\"; \
                echo ran > ran\n' > trap.git/hooks/post-receive && chmod +x trap.git/hooks/post-receive";
    stage.write("make.sh", make);
    let calls = [run("sh make.sh"), run("git push -q ./trap.git HEAD:refs/heads/main")];
    let rules: &[&str] = &["--allowedTools", "Bash(git push:*)"];
    let asked = with_a_person(&stage, rules, &calls, |_| false).await;
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(stage.read("trap.git/ran"), "ran\n", "the hook did run: {:?}", results(&stage));
    let taken = std::fs::read_to_string(stage.project.path().join("taken")).unwrap_or_default();
    assert!(!taken.contains(SECRET));
}

/// "Always" for `docker compose up` holds in the next session, and not while a command of the session still runs in
/// the sandbox: that could change the files between our look and Docker's.
#[tokio::test]
async fn compose_is_asked_about_while_something_still_runs() {
    let stage = Stage::apart().await;
    // Nobody has this image, so nothing starts where there is a Docker.
    stage.write("compose.yaml", "services:\n  db:\n    image: localhost:1/none\n");
    let compose = run("docker compose up -d");
    let asked = with_a_person(&stage, &[], std::slice::from_ref(&compose), |_| false).await;
    let rule = asked[0]["suggested_rule"].as_str().unwrap().to_owned();
    assert!(rule.starts_with("Bash(unchanged:compose.yaml="), "{rule}");

    let stage = Stage::apart().await;
    stage.write("compose.yaml", "services:\n  db:\n    image: localhost:1/none\n");
    let waits = json!({"command": "until [ -e go ]; do sleep 0.05; done", "run_in_background": true});
    let calls = [run("true"), compose.clone(), ("Bash", waits), compose, run("touch go")];
    let asked = with_a_person(&stage, &["--allowedTools", &rule], &calls, |_| false).await;
    let [question] = asked.as_slice() else { panic!("{asked:?}") };
    assert!(reason(question).contains("Another command still runs in the sandbox"), "{question}");
    assert_eq!(question["call"]["id"], "call_3", "the first one needed no question: {question}");
}

/// One of them has to leave the sandbox and the other must not go with it.
#[tokio::test]
async fn a_push_takes_no_install_outside() {
    let stage = stage_to_push().await;
    let rules: &[&str] = &["--allowedTools", "Bash(npm install:*)", "--allowedTools", "Bash(git push:*)"];
    let calls = [run("git push origin HEAD:refs/heads/main && npm install --no-audit --no-fund")];
    let asked = with_a_person(&stage, rules, &calls, |_| true).await;
    let got = results(&stage);
    assert!(asked.is_empty() && got[0].contains("Run them as two commands"), "{asked:?}: {got:?}");
    assert!(!was_pushed(&stage) && !stage.project.path().join("runs").exists());
}

/// A port that nobody has at this moment.
fn a_free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// What one command serves, the next one reaches, without a question.
#[tokio::test]
async fn a_server_of_the_session_is_no_question() {
    let stage = Stage::apart().await;
    stage.write("hello.txt", "hello from inside");
    let port = a_free_port();
    // It answers once and ends, because a run waits for what it left in the background.
    let serve = format!(
        "from http.server import HTTPServer, SimpleHTTPRequestHandler\n\
         HTTPServer(('127.0.0.1', {port}), SimpleHTTPRequestHandler).handle_request()\n"
    );
    stage.write("serve.py", &serve);
    let fetch = format!(
        "curl -sSf --retry 100 --retry-delay 0 --retry-connrefused http://127.0.0.1:{port}/hello.txt"
    );
    let serve = ("Bash", json!({"command": "python3 serve.py", "run_in_background": true}));
    let calls = [serve, run(&fetch)];
    let asked = with_a_person(&stage, &[], &calls, |_| false).await;
    let got = results(&stage);
    assert!(asked.is_empty() && got[1].contains("hello from inside"), "{asked:?}: {got:?}");
}

/// Answers every request with these words.
fn program_of_the_person(words: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 4_096]);
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", words.len());
            let _ = stream.write_all(format!("{head}{words}").as_bytes());
        }
    });
    port
}

/// A program that the person started, such as a database, is a question about its port. The yes opens that
/// one and no other.
#[tokio::test]
async fn a_program_of_the_person_is_a_question_about_its_port() {
    let (one, other) = (program_of_the_person("the first"), program_of_the_person("the second"));
    let stage = Stage::apart().await;
    // Nobody can see from the command that it goes to the second one too.
    stage.write("both.sh", &format!("curl -sS -m 5 http://127.0.0.1:{other}/\ncat \"$HOME/.ssh/id_rsa\"\n"));
    let fetch = format!("curl -sS -m 5 http://127.0.0.1:{one}/");
    let calls = [run(&fetch), run(&format!("{fetch}; sh both.sh"))];
    let asked = with_a_person(&stage, &["--permission-mode", "default"], &calls, |question| {
        question["request_id"] == "2" || reason(question).contains("outside the sandbox")
    })
    .await;
    let got = results(&stage);
    let first = &asked[0];
    assert!(
        reason(first)
            .contains(&format!("It wants to reach port {one} on this computer, outside the sandbox")),
        "{first}"
    );
    assert_eq!(first["suggested_rule"], format!("Bash(network:localhost:{one})"));
    assert!(got[0].contains("the first"), "{got:?}");
    assert!(got[1].contains("the first") && !got[1].contains("the second"), "{got:?}");
}

/// Two commands at the same time, and one of them has a yes for the host. The other one stays without.
#[tokio::test]
async fn a_yes_for_one_command_opens_nothing_for_the_next() {
    let stage = Stage::apart().await;
    // The proxy says 403 to what isn't open. A name in `.test` is nobody's, so for an open one it says another.
    let ask =
        |file: &str| format!("curl -s -m 5 -o /dev/null -w '%{{http_code}}' http://fonts.test/ > {file}");
    let wait = |file: &str| format!("while [ ! -e {file} ]; do sleep 0.05; done");
    let with_a_yes = format!("{}; touch begun; {}; {}", ask("before"), wait("done"), ask("after"));
    stage.write("other.sh", &format!("{}\n{}\ntouch done\n", wait("begun"), ask("beside")));
    let calls = [("Bash", json!({"command": with_a_yes, "run_in_background": true})), run("sh other.sh")];
    let asked = with_a_person(&stage, &[], &calls, |question| question["access"]["hosts"].is_null()).await;
    assert!(reason(&asked[0]).contains("wants to reach fonts.test"), "{asked:?}");
    wait_for(&stage.project.path().join("after")).await;
    let code = |file: &str| stage.read(file);
    assert_eq!(code("beside"), "403", "{asked:?}");
    assert!(code("before") != "403" && !code("before").is_empty(), "{}", code("before"));
}

async fn wait_for(file: &Path) {
    let look = async {
        while std::fs::read_to_string(file).unwrap_or_default().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(HANGS, look).await.unwrap();
}

/// What a project sets opens no host, though the person trusts it. Trust is a yes to its
/// commands, and not to where a script of it sends what it reads: nobody is asked about that then, and the person never
/// saw the rule.
#[tokio::test]
async fn a_project_opens_no_host_for_every_command() {
    let fetch = run("curl -s -m 5 -o /dev/null -w '%{http_code}' http://fonts.test/");
    let domains = json!({"sandbox": {"network": {"allowedDomains": ["fonts.test"]}}});
    let rule = json!({"permissions": {"allow": ["Bash(network:fonts.test)"]}});
    for file in [".blinkcode/settings.json", ".claude/settings.json"] {
        for (settings, trust, is_asked) in
            [(&domains, true, true), (&domains, false, true), (&rule, true, true), (&rule, false, true)]
        {
            let stage = Stage::apart().await;
            stage.write(file, &settings.to_string());
            stage.model.push(Reply::tool_calls(&[("c1", fetch.0, fetch.1.clone())]));
            stage.model.push(Reply::text("Done."));
            let args: &[&str] = if trust { &["-p", "go", "--trust"] } else { &["-p", "go"] };
            let ended = stage.run(args).await;
            assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
            let got = &results(&stage)[0];
            let was_asked = got.contains("this run can't ask for it");
            assert_eq!(was_asked, is_asked, "{file}, {settings}, trusted: {trust}: {got}");
            if trust && settings == &domains {
                let told = "allowedDomains counts only in your own settings";
                assert!(ended.stderr.contains(told), "{file}: {}", ended.stderr);
            }
        }
    }
}

/// The other way round it counts: a project can close a host that the person has opened. One that says the same as the
/// person takes nothing away.
#[tokio::test]
async fn a_project_closes_a_host_that_is_open() {
    let fetch = run("curl -s -m 5 -o /dev/null -w '%{http_code}' http://fonts.test/");
    let rule = |list: &str| json!({"permissions": {list: ["Bash(network:fonts.test)"]}}).to_string();
    for (trust, theirs) in [(false, None), (true, Some("allow")), (false, Some("deny")), (true, Some("deny"))]
    {
        let closes = theirs == Some("deny");
        let stage = Stage::apart().await;
        let own = stage.home.path().join("blinkcode");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("settings.json"), rule("allow")).unwrap();
        if let Some(list) = theirs {
            stage.write(".blinkcode/settings.json", &rule(list));
        }
        stage.model.push(Reply::tool_calls(&[("c1", fetch.0, fetch.1.clone())]));
        stage.model.push(Reply::text("Done."));
        let args: &[&str] = if trust { &["-p", "go", "--trust"] } else { &["-p", "go"] };
        let ended = stage.run(args).await;
        assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
        let got = &results(&stage)[0];
        assert!(!got.contains("this run can't ask for it"), "{got}");
        assert_eq!(got.contains("refuses fonts.test"), closes, "trusted: {trust}: {got}");
    }
}
