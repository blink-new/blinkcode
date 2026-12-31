//! Work that has to go through the sandbox as if it wasn't there. A sandbox that people switch
//! off protects nobody.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use blinkcode_api::CommandRunner;
use support::{Ground, LONG, finish_within, has};

const GIT: &str = "git init -q -b main . && git config user.name Ada && git config user.email ada@example.com \
                   && echo one > file && git add file && git commit -q -m first";

#[tokio::test]
async fn git() {
    let ground = Ground::new();
    ground.without(GIT).await.ok();
    let work = "echo two >> file && git status --short && git diff --stat && git add file && git commit -q -m second \
                && git log --format=%s && git switch -q -c other && git stash list && git status --short";
    let done = ground.inside(work).await;
    assert_eq!(done.err, "", "no complaint either");
    let said = done.ok();
    assert!(said.starts_with(" M file\n") && said.ends_with("second\nfirst\n"), "{said}");
    assert_eq!(ground.without("git status --short && git log --format=%s -1").await.ok(), "second\n");
}

/// A worktree keeps its commits in the repository it comes from.
#[tokio::test]
async fn git_in_a_worktree() {
    let mut ground = Ground::new();
    ground.without(GIT).await.ok();
    ground.without("git worktree add -q ../tree").await.ok();
    let main = ground.project.clone();
    ground.project = ground.root.join("tree");
    let repository = blinkcode_sandbox::repository_of(&ground.project).unwrap();
    assert_eq!(repository, main.join(".git"));
    ground.writable = vec![ground.project.clone(), repository];
    let commit = "echo two >> file && git commit -q -am second && git log --format=%s -1";
    assert_eq!(ground.inside(commit).await.ok(), "second\n");
    let config = main.join(".git/config");
    let before = std::fs::read(&config).unwrap();
    let changed = || std::fs::read(&config).unwrap() != before;
    let undo = || std::fs::write(&config, &before).unwrap();
    ground.only_without("git config core.fsmonitor evil", changed, undo).await;

    // One that only claims to belong to a repository gets nothing.
    let claim = ground.root.join("claim");
    std::fs::create_dir(&claim).unwrap();
    for target in [main.join(".git/worktrees/tree"), ground.outside.clone()] {
        std::fs::write(claim.join(".git"), format!("gitdir: {}\n", target.display())).unwrap();
        assert_eq!(blinkcode_sandbox::repository_of(&claim), None);
    }
}

/// The toolchain lives in the home folder this test takes away.
fn with_cargo() -> Ground {
    let home = std::env::home_dir().unwrap();
    let mut ground = Ground::new();
    for (name, folder) in [("RUSTUP_HOME", ".rustup"), ("CARGO_HOME", ".cargo")] {
        let place = std::env::var(name).unwrap_or_else(|_| home.join(folder).to_str().unwrap().into());
        ground.env.push((name.into(), place));
    }
    ground
}

/// They would wait for 8 to 12 seconds. What they say stays, so that everybody knows what was
/// missing, and nothing is written that would be different with a network.
#[tokio::test]
async fn tools_without_a_network_give_up_at_once_and_say_why() {
    let ground = with_cargo();
    ground.write(
        "Cargo.toml",
        "[package]\nname = \"small\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n\
         [dependencies]\nno-such-crate-of-ours = \"1\"\n",
    );
    ground.write("src/lib.rs", "");
    for (tool, version, command, says) in [
        ("cargo", &["--version"][..], "cargo build", "index.crates.io"),
        ("python3", &["-m", "pip", "--version"], "python3 -m pip install --target t six", "onnection broken"),
    ] {
        if !has(tool, version) {
            continue;
        }
        let start = std::time::Instant::now();
        let done = ground.inside(command).await;
        let time = start.elapsed();
        assert!(done.code != 0 && done.err.contains(says), "{done:?}");
        assert!(time < std::time::Duration::from_secs(6), "{command} took {time:?}");
    }
    assert!(!ground.project.join("Cargo.lock").exists());
}

#[tokio::test]
async fn cargo_builds_and_tests() {
    if !has("cargo", &["--version"]) {
        return;
    }
    let ground = with_cargo();
    ground.write(
        "Cargo.toml",
        "[package]\nname = \"small\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n",
    );
    ground.write("src/lib.rs", "pub fn two() -> u8 { 2 }\n#[test]\nfn is_two() { assert_eq!(two(), 2); }\n");
    let done = ground.inside("cargo build --offline && cargo test --offline").await;
    assert!(!done.err.contains("warning"), "{}", done.err);
    assert!(done.ok().contains("1 passed"));
}

/// It has a folder of its own, where the settings of the person count.
#[tokio::test]
async fn gradle_builds_and_leaves_no_daemon() {
    if !has("gradle", &["--version"]) {
        return;
    }
    let ground = Ground::new();
    ground.write("settings.gradle", "rootProject.name = 'small'\n");
    ground.write("build.gradle", "task small { doLast { file('built').text = 'yes' } }\n");
    let theirs = ground.home.join("gradle");
    std::fs::create_dir_all(theirs.join("init.d")).unwrap();
    std::fs::write(theirs.join("init.d/mirror.gradle"), "println 'their settings'\n").unwrap();
    // Java asks the system for the home folder, and not `HOME`.
    // SAFETY: nothing else runs in this process yet.
    unsafe { std::env::set_var("GRADLE_USER_HOME", &theirs) };
    ground.inside("true").await.ok();
    // Fetched since the session began.
    let version = "gradle/wrapper/dists/gradle-8-bin/abc";
    support::write(&ground.home.join(version).join("gradle-8-bin.zip.ok"), "");
    let fetched = format!("ls $GRADLE_USER_HOME/{}", version.trim_start_matches("gradle/"));
    let gradle = format!("{fetched} && gradle -q small && cat built && gradle --status");
    // It starts Java three times, and unpacks itself into a new folder.
    let done = finish_within(4 * LONG, ground.start(&gradle, ground.sandbox()).await).await.ok();
    assert!(done.contains("gradle-8-bin.zip.ok"), "{done}");
    assert!(done.contains("their settings") && done.contains("yes"), "{done}");
    assert!(done.contains("No Gradle daemons are running"), "{done}");
    assert_eq!(std::fs::read_dir(&theirs).unwrap().count(), 2);
}

/// Maven refuses to start when it can't read the settings.
#[tokio::test]
async fn maven_starts_though_its_passwords_are_hidden() {
    if !has("mvn", &["--version"]) {
        return;
    }
    let ground = Ground::new();
    support::write(
        &ground.home.join(".m2/settings.xml"),
        "<settings><servers><server><id>x</id><password>SECRET</password></server></servers></settings>",
    );
    std::fs::create_dir(ground.home.join(".m2/repository")).unwrap();
    ground.write(
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>a</groupId><artifactId>b</artifactId>\
         <version>1</version><packaging>pom</packaging></project>",
    );
    // Java asks the system for the home folder, and not `HOME`.
    let maven = "MAVEN_OPTS=-Duser.home=$HOME mvn -o -X validate";
    let done = finish_within(4 * LONG, ground.start(maven, ground.sandbox()).await).await.ok();
    assert!(done.contains("BUILD SUCCESS") && done.contains("settings.xml"), "{done}");
    assert!(!done.contains("SECRET"), "{done}");
}

/// A server on localhost and a client that talks to it, as most tests of web programs do.
#[tokio::test]
async fn npm_test_with_a_server() {
    if !has("npm", &["--version"]) {
        return;
    }
    let ground = Ground::new();
    support::write(&ground.home.join(".npmrc"), "//registry.npmjs.org/:_authToken=SECRET\n");
    ground.write(
        "package.json",
        r#"{"name": "small", "version": "1.0.0", "scripts": {"test": "node --test"}}"#,
    );
    let test = "const test = require('node:test'), assert = require('node:assert'), http = require('node:http');\n\
                test('answers', async () => {\n\
                  const server = http.createServer((ask, answer) => answer.end('hello'));\n\
                  await new Promise(up => server.listen(0, up));\n\
                  const { port } = server.address();\n\
                  for (const host of ['localhost', '127.0.0.1'])\n\
                    assert.equal(await (await fetch(`http://${host}:${port}`)).text(), 'hello');\n\
                  server.close(); server.closeAllConnections();\n\
                });\n";
    ground.write("small.test.js", test);
    let said = ground.inside("npm test").await.ok();
    assert!(said.contains("pass 1") && said.contains("fail 0"), "{said}");
}

#[tokio::test]
async fn pytest() {
    if !has("python3", &["-m", "pytest", "--version"]) {
        return;
    }
    let ground = Ground::new();
    let test = "import multiprocessing, socket, subprocess, sys, tempfile\n\
                def double(n): return 2 * n\n\
                def test_processes():\n    \
                    with multiprocessing.Pool(4) as pool: assert pool.map(double, [1, 2]) == [2, 4]\n\
                def test_manager():\n    \
                    with multiprocessing.Manager() as manager: assert list(manager.list([1])) == [1]\n\
                def test_server():\n    \
                    server = socket.create_server(('127.0.0.1', 0))\n    \
                    client = socket.create_connection(server.getsockname())\n    \
                    server.accept()[0].send(b'x'); assert client.recv(1) == b'x'\n\
                def test_rest(tmp_path):\n    \
                    assert subprocess.check_output([sys.executable, '-c', 'print(1)']) == b'1\\n'\n    \
                    (tmp_path / 'a').write_text('a'); tempfile.NamedTemporaryFile().close()\n";
    ground.write("test_small.py", test);
    let said = ground.inside("python3 -m pytest -q").await.ok();
    // It warns when it can't write its cache.
    assert!(said.contains("4 passed") && !said.contains("PytestCacheWarning"), "{said}");
}

#[tokio::test]
async fn go_test() {
    if !has("go", &["version"]) {
        return;
    }
    let ground = Ground::new();
    ground.write("go.mod", "module small\n\ngo 1.21\n");
    let test = "package small\nimport (\"net/http\"; \"net/http/httptest\"; \"testing\")\n\
                func TestAnswers(t *testing.T) {\n\
                  server := httptest.NewServer(http.NotFoundHandler()); defer server.Close()\n\
                  answer, err := http.Get(server.URL)\n\
                  if err != nil || answer.StatusCode != 404 { t.Fatal(answer, err) }\n}\n";
    ground.write("small_test.go", test);
    let work = "go vet ./... && go test ./...";
    // The first time Go builds its whole library, which takes a minute on a small machine. The
    // same work without the sandbox shows that it is this and not the sandbox.
    let limit = std::time::Duration::from_secs(180);
    let start = std::time::Instant::now();
    let done = support::finish_within(limit, ground.start(work, ground.sandbox()).await).await.ok();
    assert!(done.starts_with("ok"), "{done}");
    let inside = start.elapsed();
    let mut plain = ground.request(work, blinkcode_api::Confinement::None);
    plain.env.push(("GOCACHE".into(), ground.root.join("go").to_str().unwrap().into()));
    let start = std::time::Instant::now();
    support::finish_within(limit, ground.runner.start(plain).await.unwrap()).await.ok();
    println!("the first go test: {inside:?} in the sandbox, {:?} without", start.elapsed());
}

#[tokio::test]
async fn make_and_a_long_pipe() {
    let ground = Ground::new();
    ground.write("Makefile", "all: a b\na b:\n\t@echo $@ > $@\n\t@cat $@\n");
    let said = ground.inside("make -s -j4 | sort").await.ok();
    assert_eq!(said, "a\nb\n");
    let pipe =
        "seq 1000 | cat | sort -n | tac | head -n 500 | grep 9 | sed s/9/x/ | tr x y | sort -u | wc -l";
    let pipe = if cfg!(target_os = "macos") { pipe.replace("tac", "tail -r") } else { pipe.into() };
    let count = ground.without(&pipe).await.ok();
    assert_eq!(ground.inside(&pipe).await.ok(), count);
}

/// All 32 have to be there at once, or none gets through the barrier.
#[tokio::test]
async fn thirty_two_threads() {
    let ground = Ground::new();
    let program = "import threading\n\
                   gate = threading.Barrier(32, timeout=20)\n\
                   all = [threading.Thread(target=gate.wait) for _ in range(32)]\n\
                   [thread.start() for thread in all]; [thread.join() for thread in all]\n\
                   print(gate.broken)";
    ground.write("threads.py", program);
    assert_eq!(ground.inside("python3 threads.py").await.ok(), "False\n");
}

/// Facts that scripts ask the computer for.
#[tokio::test]
async fn scripts_find_what_they_expect() {
    let ground = Ground::new();
    let facts = "whoami && id -u && uname -s && date +%Y && hostname && df . | wc -l && getconf PAGESIZE \
                 && nproc 2>/dev/null || sysctl -n hw.ncpu; cat /etc/hosts | wc -l; echo ~";
    assert_eq!(ground.inside(facts).await.ok(), ground.without(facts).await.ok());
}
