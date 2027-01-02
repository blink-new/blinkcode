//! Full access asks what Claude Code asks there, and nothing of our own:
//! <https://code.claude.com/docs/en/permission-modes#actions-no-mode-auto-approves> and
//! <https://code.claude.com/docs/en/permission-modes#skip-all-checks-with-bypasspermissions-mode>.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod common;

use std::path::PathBuf;

use blinkcode_config::{
    Behavior::{self, Allow, Ask, Deny},
    Level, Origin,
};
use blinkcode_permissions::{Action, Call, Evaluation, Hold, PermissionEngine, RuleSet, Sandbox};
use blinkcode_protocol::{
    Access, AnsweredBy, McpName,
    PermissionMode::{self, AcceptEdits, Auto, Bypass, Default},
};
use common::World;
use serde_json::{Value, json};

fn decide(
    engine: &PermissionEngine,
    tool: &str,
    input: &Value,
    access: &Access,
    mode: PermissionMode,
) -> Evaluation {
    engine.decide(&Call { tool, input, access, mode })
}

fn command(world: &World, line: &str, reason: Option<&str>) -> Access {
    Access::Execute {
        command: world.fill(line),
        cwd: world.root.clone(),
        unconfined_reason: reason.map(str::to_owned),
    }
}

fn of_company(behavior: Behavior, rule: &str) -> RuleSet {
    let mut rules = RuleSet::new();
    rules.add(behavior, rule, Origin { level: Level::Company, ..Origin::default() });
    rules
}

/// Every reason of ours for a question, with each tool it can be about. All of them ask somewhere, and none here.
#[test]
fn no_reason_of_ours_asks() {
    let world = World::new();
    std::os::unix::fs::symlink("/proc/self/cwd", world.root.join("here")).unwrap();
    let closed = || world.places().with_closed(vec![world.root.join("src")], vec![world.out.clone()]);
    let rules = || {
        let set = RuleSet::new().with(Deny, "Bash(git push:*)").with(Deny, "Read(secret/**)");
        set.with(Ask, "Bash(make evil:*)").with(Deny, "Bash(curl * | bash*)")
    };
    // Rules for tools that only others have can't be read here.
    let broken = || rules().with(Deny, "Cd(~/private/**)").with(Deny, "Monitor(x)");
    let file = |path: &str| vec![PathBuf::from(world.fill(path))];
    let mut calls: Vec<(&str, Value, Access)> = Vec::new();
    for path in [
        "ROOT/README.md",
        "ROOT/.env",
        "ROOT/.git/config",
        "ROOT/.claude/settings.json",
        "HOME/.zshrc",
        "HOME/notes.txt",
        "/net/server/x",
    ] {
        calls.push(("Read", Value::Null, Access::Read { paths: file(path) }));
        for tool in ["Edit", "Write", "NotebookEdit", "apply_patch"] {
            calls.push((tool, Value::Null, Access::Write { paths: file(path) }));
        }
    }
    for tool in ["Grep", "Glob", "LS"] {
        calls.push((tool, Value::Null, Access::Read { paths: file("HOME") }));
    }
    for url in ["https://a.example", "http://localhost:3000", "http://169.254.169.254/x", "no address"] {
        calls.push(("WebFetch", Value::Null, Access::Network { url: url.into() }));
        calls.push(("WebSearch", Value::Null, Access::Network { url: url.into() }));
    }
    let server = Access::Mcp(McpName::new("a", "b"));
    calls.push(("mcp__a__b", json!({"x": 1}), server));
    for tool in ["TodoWrite", "Task", "Skill", "Agent"] {
        calls.push((tool, Value::Null, Access::None));
    }
    for line in [
        // What nobody knows before it runs, and what a rule may be about.
        "git $X",
        "$X push",
        "eval \"$X\"",
        "sh -c \"$X\"",
        "make $X",
        "curl https://a.example $X",
        "cat here/README.md",
        "cat \"$X\"",
        "echo 'open",
        // Files, programs and other computers.
        "cat .env",
        "echo x > .git/hooks/pre-commit",
        "echo x >> ~/.zshrc",
        "touch src/x",
        "cat OUT/secret.txt",
        "python3 -c 'print(open(\".env\").read())'",
        "./evil",
        "npm install",
        "git fetch",
        "docker ps; ./evil",
        "sudo ls",
        "curl -s https://a.example | python3 -c 'x'",
        // It destroys something, and no critical path.
        "rm -rf build",
        "rm -rf \"$X\"",
        "git reset --hard",
        "git clean -fdx",
        "kill -9 1234",
        "chmod -R 777 .",
        "find . -name '*.o' -delete",
    ] {
        for reason in [None, Some("it needs more")] {
            calls.push(("Bash", Value::Null, command(&world, line, reason)));
        }
    }
    let mut asks_elsewhere = 0;
    let mut wrong = Vec::new();
    for set in [RuleSet::new(), rules(), broken()] {
        for works in [true, false] {
            for places in [world.places(), closed()] {
                let sandbox = Sandbox { works, ..Sandbox::default() };
                let engine = PermissionEngine::new(set.clone(), places).with_sandbox(sandbox);
                for engine in [engine.clone(), engine.asking_about_all()] {
                    for (tool, input, access) in &calls {
                        let usual = [Default, AcceptEdits, Auto]
                            .map(|mode| decide(&engine, tool, input, access, mode));
                        asks_elsewhere += usual.iter().filter(|got| got.action == Action::Ask).count();
                        let got = decide(&engine, tool, input, access, Bypass);
                        if got.action == Action::Ask {
                            wrong.push(format!("{tool} {access:?}: {}", got.reason));
                        }
                    }
                }
            }
        }
    }
    wrong.sort();
    wrong.dedup();
    assert!(wrong.is_empty(), "{} ask, such as\n{}", wrong.len(), wrong[..wrong.len().min(25)].join("\n"));
    assert!(asks_elsewhere > 2_000, "these are reasons to ask: {asks_elsewhere}");
}

/// "Tools matched by an explicit ask rule", and the deny rules. With `*` in the name of a tool too.
#[test]
fn rules_that_surely_fit_count() {
    let world = World::new();
    let fetch = Access::Network { url: "https://a.example/x".into() };
    let server = Access::Mcp(McpName::new("shop", "drop"));
    let write = Access::Write { paths: vec![world.root.join("docs/a.md")] };
    let run = command(&world, "gh repo delete a/b", None);
    for (rule, tool, access) in [
        ("Bash(gh repo delete*)", "Bash", &run),
        ("Bash", "Bash", &run),
        ("Edit(docs/**)", "Write", &write),
        ("WebFetch(domain:a.example)", "WebFetch", &fetch),
        ("mcp__shop", "mcp__shop__drop", &server),
        ("mcp__*", "mcp__shop__drop", &server),
    ] {
        for (behavior, wanted) in [(Ask, Action::Ask), (Deny, Action::Deny)] {
            for sandbox in [true, false] {
                let rules = RuleSet::new().with(behavior, rule);
                let got = decide(&world.engine(rules, sandbox), tool, &Value::Null, access, Bypass);
                assert_eq!(got.action, wanted, "{behavior:?} {rule}: {}", got.reason);
                assert!(got.reason.contains(rule), "{rule}: {}", got.reason);
            }
        }
    }
}

/// <https://code.claude.com/docs/en/permission-modes#critical-paths>: no rule approves one, and only a person does.
#[test]
fn a_critical_path_takes_a_person() {
    let world = World::new();
    let allowed = ["Bash", "Bash(rm:*)", "Bash(rmdir:*)"];
    let allowed = allowed.iter().fold(RuleSet::new(), |set, rule| set.with(Allow, rule));
    for sandbox in [true, false] {
        let engine = world.engine(allowed.clone(), sandbox);
        for line in [
            "rm -rf /",
            "rm -rf /*",
            "rm -rf /etc",
            "rmdir /data",
            "rm -rf ~",
            "rm -rf ~/",
            "rm ~/*",
            "rm -rf HOME",
            "rm -rf .",
            "rm -rf ROOT",
            "rm -rf ..",
            "rm -rf \"$DIR\"/*",
            "rm -rf \"$DIR/\"",
            "rm -rf \"$TMPDIR/mnt\"",
            "D=$(pwd); rm -rf \"$D\"",
            "rm -rf \"$(pwd)\"",
            "rm -rf \"$(cmd)\"",
            "rm -rf ~/$(cmd)",
            "(rm -rf ~)",
            "echo \"$(rm -rf ~)\"",
            "bash -c 'rm -rf ~'",
            "sudo rm -rf /usr",
            // What we ask about besides.
            "find ~ -delete",
            "dd if=/dev/zero of=/dev/sda",
            "mkfs.ext4 /dev/sda1",
            "echo x > /dev/sda",
        ] {
            let got = world.run(&engine, Bypass, &world.fill(line));
            let wanted = (Action::Ask, AnsweredBy::Person);
            assert_eq!((got.action, got.answered_by), wanted, "{line}: {}", got.reason);
            assert!(got.destructive && got.offer.is_none(), "{line}");
        }
        for line in [
            "rm -rf build",
            "rm -rf /tmp/x",
            "rm -rf \"${DIR:?}\"/*",
            "rm -rf \"$DIR/build\"",
            "rm -rf ~/projects/old",
            "rm x",
            "rmdir build",
            "rm -rf /usr/local/share/x",
            "ls /",
            "dd if=/dev/zero of=disk.img",
        ] {
            let got = world.run(&engine, Bypass, line);
            assert_eq!(got.action, Action::Allow, "{line}: {}", got.reason);
        }
        // The switch takes away the question, and only in this mode.
        let skipping = engine.clone().skipping_critical_paths();
        assert_eq!(world.run(&skipping, Bypass, "rm -rf ~").action, Action::Allow);
        assert_eq!(world.run(&skipping, AcceptEdits, "rm -rf ~").action, Action::Ask);
    }
}

/// What `xargs` reads and what `find` comes to are targets of a removal as well. With a name or another test in front of
/// it nobody is asked, and neither about files of a list that can only be in the project.
#[test]
fn a_removal_through_a_pipe_or_find_takes_a_person() {
    let world = World::new();
    let allowed = ["Bash", "Bash(rm:*)", "Bash(xargs:*)", "Bash(find:*)"];
    let allowed = allowed.iter().fold(RuleSet::new(), |set, rule| set.with(Allow, rule));
    let asks = [
        "echo $HOME | xargs rm -rf",
        r"printf '%s\n' ~/* | xargs rm -rf",
        "ls -d ~/work/* | xargs rm -rf",
        "xargs rm -rf < list.txt",
        "xargs -a list.txt rm -rf",
        "echo x | env A=1 xargs -n1 rm -fr",
        "echo x | xargs sudo rm -rf",
        "ls ~ | xargs -I{} rm -rf ~/{}",
        "find ~ -mindepth 1 -maxdepth 1 -exec rm -rf {} +",
        "find \"$HOME\" -mindepth 1 -print0 | xargs -0 rm -rf",
        "find . -mindepth 1 -exec rm -rf {} +",
        "find . -type f -exec rm -f {} +",
        r"find -type f -execdir /bin/rm {} \;",
        "find . -mindepth 1 -maxdepth 1 ! -name .git -exec rm -rf {} +",
        "find . ! \\( -name a -o -name b \\) -exec rm -rf {} +",
        "find . -name a -prune -o -exec rm -rf {} +",
        "find . \\( -name a -o -type f \\) -exec rm -rf {} +",
        "find . -name '*' -exec rm -rf {} +",
        "find build ~ -exec rm -rf {} +",
        r#"find "$(pwd)" -exec rm -rf {} \;"#,
        "find ~ ! -name a | xargs rm -rf",
        r"find ~ -name .zshrc -printf '%h\n' | xargs rm -rf",
        r"find ~ -name a -exec dirname {} \; | xargs rm -rf",
        "find ~ -print -name a | xargs rm -rf",
        "find ~ -name a -print -o -print | xargs rm -rf",
        "find ~ -path \"$HOME/*\" -exec rm -rf {} +",
        "find ~ -path ~/'*' -exec rm -rf {} +",
        "find . -path './*' -exec rm -rf {} +",
        "find . -path '*/*' -exec rm -rf {} +",
        "find . -name '?*' -exec rm -rf {} +",
        "find . -name '[!.]*' -exec rm -rf {} +",
        "find . -name '*.*' -exec rm -rf {} +",
        "find . -regex '.*' -exec rm -rf {} +",
        r#"echo $HOME | xargs -n1 sh -c 'rm -rf "$0"'"#,
        r#"echo $HOME | xargs -n1 bash -c 'rm -rf "$@"' _"#,
        r#"echo $HOME | xargs sh -c 'for d in "$@"; do rm -rf "$d"; done' _"#,
        r#"find ~ -mindepth 1 -maxdepth 1 -exec sh -c 'rm -rf "$1"' _ {} \;"#,
        r#"find . -mindepth 1 -exec sh -c 'for d; do rm -rf "$d"; done' _ {} +"#,
        "find / -maxdepth 4 -path \"$HOME\" -exec rm -rf {} ;",
        "find / -maxdepth 4 -path \"$HOME\" | xargs rm -rf",
        "find ~/* -prune -exec rm -rf {} +",
        "find ~ -mtime +1 -exec rm -rf {} +",
        "find ~ -mtime +1 -delete",
        "find ~/* -type f -delete",
        "find . ! -name .git -delete",
        "find . -type f -delete",
        "find . -delete -name a",
        "ls | xargs rm -rf",
        "ls -A | xargs rm -rf",
        "ls -d */ | xargs rm -rf",
        "ls -A | grep -v .git | xargs rm -rf",
        "ls | grep . | xargs rm -rf",
        "ls -t | tail -n +3 | xargs -I{} rm -rf {}",
        "find . | xargs rm -rf",
        "find . -type f | sort | xargs rm -f",
        "find . -maxdepth 1 -mindepth 1 | grep -v .git | xargs rm -rf",
        "find ~/docs | sed 's/docs//' | xargs rm -rf",
        "find ~/docs / | xargs rm -rf",
        "rm -rf */",
        "busybox rm -rf ~",
        "toybox rm -rf .",
        "ls -A | busybox xargs rm -rf",
        r#"ls -A | xargs -n1 sh -c 'rm -rf "$0"'"#,
        r#"find . -type f | xargs sh -c 'rm -f "$@"' _"#,
        r#"find ~ -mtime +1 -exec sh -c 'rm -rf "$1"' _ {} \;"#,
        "find / -path \"$HOME\" -delete",
        "find / -path \"$HOME\" -prune -exec rm -rf {} +",
        // The code is known before the name that is filled in.
        r#"echo $HOME | xargs -I{} sh -c 'rm -rf "{}"'"#,
        r#"echo $HOME | xargs -I{} sh -c "rm -rf '{}'""#,
        r#"echo $HOME | xargs -I{} sh -c 'rm -rf {}'"#,
        r#"echo $HOME | xargs -I {} bash -c 'echo x; rm -rf {}/'"#,
        r#"echo $HOME | xargs -I% sh -c 'rm -rf %'"#,
        r#"ls -A | xargs -I{} sh -c 'rm -rf "{}"'"#,
        r#"find . -mindepth 1 | xargs -I{} sh -c 'rm -rf "{}"'"#,
        r#"find ~ -mindepth 1 -maxdepth 1 -exec sh -c 'rm -rf "{}"' \;"#,
        r#"find . -type f -exec bash -c 'rm -f "{}"' \;"#,
        r#"echo $HOME | xargs -I{} sh -c 'sh -c "rm -rf {}"'"#,
        r#"echo $HOME | xargs -I{} sh -c 'sudo rm -rf {}'"#,
        r#"echo $HOME | xargs -I{} sh -c 'for d in {}; do rm -rf "$d"; done'"#,
        r#"echo $HOME | xargs -I{} sh -c 'd={}; rm -rf "$d"'"#,
        "git ls-files -co | xargs -I{} sh -c 'rm -rf {}'",
        // Each of these lists can hold every file of the project.
        "git ls-files | xargs rm -fR",
        "git ls-files -co ':!x' | xargs rm -rf",
        "git ls-files -co ':(exclude)x' | xargs rm -rf",
        "rg --files | xargs rm",
        "rg --files -g '*' | xargs rm -rf",
        "rg --files -g '**/*' | xargs rm -rf",
        "fd -HX rm -rf",
        "fd -xrm",
        "fd . ~ --exec=rm",
        "git ls-files -co | xargs rm -rf",
        "git ls-files -oc | xargs rm -rf",
        "git ls-files -c -o | xargs rm -rf",
        "git ls-files --cached --others --exclude-standard | xargs rm -rf",
        "git ls-files -coz | xargs -0 rm",
        "git ls-files -co . | xargs rm -rf",
        "git ls-files -co '*' | xargs rm -rf",
        "git ls-files -co :/ | xargs rm -rf",
        "git -C . ls-files -co | xargs rm -rf",
        "git ls-files -co | sort | xargs rm -rf",
        "git ls-files -co | grep -v x | xargs rm -rf",
        "git ls-files | xargs rm -rf",
        "rg --files | xargs rm -rf",
        "rg --files --hidden . | xargs rm -rf",
        "rg --files -g '!*.md' | xargs rm -rf",
        "fd | xargs rm -rf",
        "fd . | xargs rm -rf",
        "fd -H -t f | xargs rm -rf",
        "fd . -X rm -rf",
        "fd -H . ~ -X rm -rf",
        "fd . -x rm -rf {}",
        "grep -rl '' . | xargs rm -rf",
        "rg -l '' | xargs rm -rf",
        "rm -rf $(git ls-files -co)",
        "rm -rf $(ls -A)",
        "rm -rf $(git ls-files)",
        "for f in $(git ls-files -co); do rm -rf \"$f\"; done",
        "git ls-files -co | while read f; do rm -rf \"$f\"; done",
        "git ls-tree -r --name-only HEAD | xargs rm -rf",
    ];
    let runs = [
        "find . -name node_modules -type d -prune -exec rm -rf {} +",
        r"find . \( -name '*.pyc' -o -name __pycache__ \) -exec rm -rf {} +",
        "find . -path ./.git -prune -o -name '*.pyc' -exec rm -rf {} +",
        "find ~/Developer -name node_modules -prune -exec rm -rf '{}' +",
        "find ~/Developer -name node_modules | xargs rm -rf",
        "find . -name .DS_Store -print0 | xargs -0 rm -rf",
        "find ~/a -name b -print -o -name c -print | xargs rm -rf",
        "find ~ -path '*/node_modules/.cache/*' -exec rm -rf {} +",
        "find . -path './build/*' -exec rm -rf {} +",
        "find ~ -name '*.pyc' -exec rm {} +",
        "find . ! -path . -name '*.pyc' -exec rm {} +",
        r#"sh -c 'rm -rf "$1"' _ build"#,
        r#"find . -name node_modules -prune -exec sh -c 'rm -rf "$1"' _ {} \;"#,
        r#"find ~/a -name b | xargs -n1 sh -c 'rm -rf "$0"'"#,
        r#"git ls-files -o | xargs -n1 sh -c 'rm -rf "$0"'"#,
        r#"ls ~/a | xargs -n1 sh -c 'rm -rf "$0/node_modules"'"#,
        r#"ls ~/a | xargs -n1 sh -c 'echo "$0"'"#,
        r#"git ls-files -o | xargs -n1 sh -c 'rm -f "$0"'"#,
        r#"find . -name node_modules -exec sh -c 'rm -rf "$1"' _ {} \;"#,
        "ls ~/a | xargs -I{} sh -c 'echo {}'",
        r"find . -maxdepth 2 -exec rm -rf {}/node_modules \;",
        "find . -type f -empty -exec rm {} +",
        "find build -mindepth 1 -exec rm -rf {} +",
        "find ~/docs -exec rm -rf {} +",
        "find \"$DIR\" -type f -exec rm {} +",
        "find . -type d -empty -exec rmdir {} +",
        "git ls-files -o | xargs rm -rf",
        "rg -l x | xargs rm -rf",
        "ls build | xargs -I{} rm -rf build/{}",
        "ls ~/a | xargs -I{} rm -rf {}/node_modules",
        "grep -rl x . | xargs rm -f",
        "docker ps -aq | xargs docker rm -f",
        "ls ~/a | xargs chmod -R u+w",
        "find . -empty -type d -delete",
        "find . -name '*.pyc' -delete",
        "find /tmp -mtime +2 -delete",
        "find build -type f -mtime +2 -delete",
        "find \"$DIR\" -type f -mtime +2 -delete",
        "find ~/docs | xargs rm -rf",
        "find ~/docs -type f | head -20 | xargs rm -f",
        "find . -name '*.log' | head -20 | xargs rm -rf",
        "find . | grep __pycache__ | xargs rm -rf",
        "ls | grep tmp | xargs rm -rf",
        "ls *.tmp | xargs rm -rf",
        "ls -d build/*/ | xargs rm -rf",
        "cd build && ls -t | tail -n +3 | xargs rm -rf",
        "ls | xargs rm -f",
        "rm -rf build/*/",
        "busybox rm -rf build",
        "find / -path /proc -prune -o -name '*.pyc' -exec rm {} +",
        r#"find ~/docs | xargs -n1 sh -c 'rm -rf "$0"'"#,
        r#"find . -name node_modules -prune -exec sh -c 'rm -rf "{}"' \;"#,
        r#"ls ~/a | xargs -I{} sh -c 'echo {}'"#,
        r#"ls ~/a | xargs -I{} sh -c 'rm -rf {}/node_modules'"#,
        r#"git ls-files -o | xargs -I{} sh -c 'rm -rf "{}"'"#,
        r#"find . -name '*.log' -exec sh -c 'gzip {} && rm {}' \;"#,
        r#"ls build | xargs -I{} sh -c 'rm -rf build/{}'"#,
        r#"find . -type f -exec sh -c 'wc -l {}' \;"#,
        // Git brings back what it has, and a plain `rm` leaves the folders of submodules.
        "git ls-files | xargs rm",
        "git ls-files -z | xargs -0 rm -f",
        "git ls-files -o --exclude-standard | xargs rm -rf",
        "rg --files -g '**/*.pyc' | xargs rm -rf",
        "fd -HX wc -l",
        "fd -HIe pyc -X rm",
        "git ls-files -d | xargs git rm",
        "git ls-files -m | xargs rm -f",
        "git ls-files -ci --exclude-standard | xargs rm -rf",
        "git ls-files -co '*.pyc' | xargs rm -rf",
        "git ls-files -co build | xargs rm -rf",
        "git ls-files -co | grep pyc | xargs rm -rf",
        "git ls-files '*.pyc' | xargs rm -f",
        "git ls-files | xargs wc -l",
        "cd build && git ls-files -co | xargs rm -rf",
        "rg --files -g '*.pyc' | xargs rm -f",
        "rg --files build | xargs rm -f",
        "rg --files -t py | xargs rm -f",
        "rg -l TODO | xargs rm -f",
        "fd -e pyc | xargs rm -f",
        "fd node_modules | xargs rm -rf",
        "fd . build | xargs rm -rf",
        "fd -H '^\\.DS_Store$' -X rm",
        "fd -e pyc -X rm",
    ];
    for sandbox in [true, false] {
        let engine = world.engine(allowed.clone(), sandbox);
        for line in asks {
            let got = world.run(&engine, Bypass, line);
            let wanted = (Action::Ask, AnsweredBy::Person);
            assert_eq!((got.action, got.answered_by), wanted, "{line}: {}", got.reason);
            assert!(got.destructive && got.offer.is_none(), "{line}");
            assert_ne!(world.run(&engine, AcceptEdits, line).action, Action::Allow, "{line}");
        }
        for line in runs {
            let got = world.run(&engine, Bypass, line);
            assert_eq!(got.action, Action::Allow, "{line}: {}", got.reason);
        }
        for line in ["echo $HOME | xargs rm -rf", "find ~ -mindepth 1 -maxdepth 1 -exec rm -rf {} +"] {
            let out = command(&world, line, Some("it is outside the project"));
            assert_eq!(decide(&engine, "Bash", &Value::Null, &out, Bypass).action, Action::Ask, "{line}");
        }
        let got = world.run(&engine, Bypass, "ls | xargs rm -rf $X");
        assert!(got.reason.contains("`(what `xargs` reads)` can"), "the worst is named: {}", got.reason);
        let skipping = engine.skipping_critical_paths();
        for line in asks {
            assert_eq!(world.run(&skipping, Bypass, line).action, Action::Allow, "{line}");
        }
    }
}

/// What a company wants asked or closed isn't the person's to take away.
#[test]
fn the_company_is_asked_about_as_everywhere() {
    let world = World::new();
    let run = |engine: &PermissionEngine, line: &str| world.run(engine, Bypass, line).action;
    for sandbox in [true, false] {
        let engine = world.engine(of_company(Ask, "Bash(git push:*)"), sandbox);
        assert_eq!(run(&engine, "git push"), Action::Ask);
        assert_eq!(run(&engine, "git $X"), Action::Ask, "it may be the one");
        let engine = world.engine(of_company(Deny, "Bash(git push:*)"), sandbox);
        assert_eq!(run(&engine, "git push"), Action::Deny);
        assert_eq!(run(&engine, "git $X"), Action::Ask, "it may be the one");
        assert_eq!(run(&engine, "echo 'open"), Action::Ask, "nobody can read it");
        assert_eq!(run(&engine, "ls"), Action::Allow);
        let unread = world.engine(RuleSet::new(), sandbox).without_company_rules();
        assert_eq!(run(&unread, "ls"), Action::Ask, "its rules can't be read");
    }
    let places = world.places().with_closed(vec![world.root.join("src")], vec![]);
    let places = places.closed_by_company(vec![world.root.join("src")], vec![]);
    let engine = PermissionEngine::new(RuleSet::new(), places);
    assert_eq!(run(&engine, "touch src/x"), Action::Deny, "a yes wouldn't open it");
    assert_eq!(run(&engine, "make"), Action::Ask, "nobody knows what it changes");
}

/// A line that is too long to be read is mostly a file that the agent writes, and that asks nothing. What a rule or a
/// critical path is about is found in it all the same.
#[test]
fn a_line_that_cannot_be_read_asks_only_for_what_stands_in_it() {
    let world = World::new();
    let rules = ["Bash(git push --force:*)", "Bash(curl * | bash*)", "Bash(mkfs*)"];
    let rules = rules.iter().fold(RuleSet::new(), |set, rule| set.with(Deny, rule));
    let engine = world.engine(rules.with(Ask, "Bash(gh repo delete*)"), true);
    let page: String =
        (0..900).map(|at| format!("let x{at} = f({at}) | g[{at}]; // git log, mkfile\n")).collect();
    let long = |more: &str| format!("cat > a.rs <<'EOF'\n{page}\nEOF\n{more}");
    for (more, wanted) in [
        ("", Action::Allow),
        ("git status", Action::Allow),
        ("git push origin x", Action::Allow),
        ("git push --force origin x", Action::Ask),
        (r"\git push --force origin x", Action::Ask),
        ("ls && gh repo delete a/b", Action::Ask),
        ("mkfs.ext4 x.img", Action::Ask),
        ("rm -rf ~", Action::Ask),
    ] {
        let got = world.run(&engine, Bypass, &long(more));
        assert_eq!(got.action, wanted, "{more}: {}", got.reason);
        assert_eq!(world.run(&engine, AcceptEdits, &long(more)).action, Action::Ask, "{more}");
    }
    // Brackets hold nothing, and the same piece again says nothing new.
    let open = |pieces: &[String]| format!("( {}", pieces.join("; "));
    let behind = |last: &str| {
        let echoes = (0..150).map(|n| format!("echo {n}")).chain(vec!["git log".into(); 300]);
        open(&echoes.chain([last.to_owned()]).collect::<Vec<_>>())
    };
    for (line, wanted) in [
        ("(".repeat(9000), Action::Allow),
        (open(&vec!["git log".into(); 700]), Action::Allow),
        (behind("echo last"), Action::Allow),
        (behind("rm -r x"), Action::Ask),
        (behind("git push --force"), Action::Ask),
        ("(".repeat(5000) + "git push --force", Action::Ask),
    ] {
        let end = &line[line.len().saturating_sub(30)..];
        assert_eq!(world.run(&engine, Bypass, &line).action, wanted, "… {end}");
        assert_eq!(world.run(&engine, AcceptEdits, &line).action, Action::Ask, "… {end}");
    }
    // So many different ones that nobody looks at each.
    let many: String = (0..2_000).map(|at| format!("git log x{at}; ")).collect();
    assert_eq!(world.run(&engine, Bypass, &many).action, Action::Ask);
}

/// Nobody is asked there, so nobody hears that a push stayed in the sandbox because of what stands beside it. The whole
/// line leaves as soon as one part has to. What only the sandbox saves from a slip doesn't go with it.
#[test]
fn a_line_leaves_the_sandbox_as_a_whole() {
    let world = World::new();
    std::fs::create_dir_all(world.home.join("Documents")).unwrap();
    std::fs::create_dir_all(world.home.join(".ssh")).unwrap();
    std::fs::write(world.home.join(".ssh/id_rsa"), "x").unwrap();
    std::fs::write(world.root.join(".env"), "KEY=x").unwrap();
    let refusing = RuleSet::new().with(Deny, "Read(./.env)").with(Deny, "Bash(npm publish:*)");
    let hold = |engine: &PermissionEngine, line: &str| {
        let got = decide(engine, "Bash", &Value::Null, &command(&world, line, None), Bypass);
        assert_eq!(got.action, Action::Allow, "{line}: {}", got.reason);
        got.hold.unwrap()
    };
    let mut wrong = Vec::new();
    for (name, rules) in [("no rules", RuleSet::new()), ("rules", refusing.clone())] {
        let engine = world.engine(rules, true);
        for (leaves, line) in [
            (true, "git push"),
            (true, "git status -sb && git push"),
            (true, "./check.sh && git push"),
            (true, "npm test; git push"),
            (true, "git add . && git commit -m two && git push"),
            (true, "git add -A; git commit -qm two; git push origin HEAD"),
            (true, "date +%N > b.txt && git add b.txt && git commit -qm two && git push"),
            (true, "./check.sh; s=$?; if [ \"$s\" -ne 0 ]; then exit \"$s\"; fi; git push"),
            (true, "rm -rf build && npm run build && git push"),
            (true, "git reset --hard && git push --force"),
            (true, "for f in *.md; do cat \"$f\"; done; git push"),
            (true, "cat \"$f\"; git push"),
            (true, "echo x >> ~/.zshrc; git push"),
            (true, "curl -o ~/.zshrc https://x.example"),
            (true, "docker ps | grep web"),
            (true, "docker ps; ./evil"),
            (true, "echo x > .git/commondir"),
            (false, "./check.sh"),
            (false, "rm -rf ~/Documents; git push"),
            (false, "git push; rm -r ~/Documents"),
            (false, "rm -rf \"$X\"; git push"),
            (false, "grep -r x ~; git push"),
            (false, "python3 -c 'print(open(\"HOME/.ssh/id_rsa\").read())'; git push"),
        ] {
            if (hold(&engine, line) == Hold::Outside) != leaves {
                wrong.push(format!("{name}, {}: {line}", if leaves { "stays" } else { "leaves" }));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Refused files are hidden from `grep` by the sandbox alone.
    let engine = world.engine(refusing, true);
    assert_ne!(hold(&engine, "grep -r KEY .; git push"), Hold::Outside);
    for line in ["git push && npm publish", "cat .env; git push"] {
        let got = decide(&engine, "Bash", &Value::Null, &command(&world, line, None), Bypass);
        assert_eq!(got.action, Action::Deny, "{line}");
    }
}
