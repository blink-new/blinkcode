//! `Grep` and `Glob` over real folders.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::time::{Duration, Instant, SystemTime};

use blinkcode_api::Confinement;
use serde_json::json;
use support::Bench;

fn project() -> Bench {
    let bench = Bench::new();
    bench.write(".gitignore", "target/\n*.log\n");
    bench.write("src/main.rs", "fn main() {\n    run();\n}\n\nfn run() {}\n");
    bench.write("src/lib.ts", "export function run() {}\n");
    bench.write(".github/ci.yml", "run: test\n");
    bench.write("target/out.rs", "fn run() {}\n");
    bench.write("debug.log", "run\n");
    bench.write(".git/config", "run\n");
    bench.write("data.bin", b"run\0run");
    let old = SystemTime::now() - Duration::from_secs(3600);
    let file = std::fs::File::options().write(true).open(bench.root().join("src/main.rs")).unwrap();
    file.set_modified(old).unwrap();
    bench
}

fn lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text.lines().map(|line| line.replace('\\', "/")).collect();
    lines.sort();
    lines
}

/// CC-267, OC-066
#[tokio::test]
async fn grep_names_files_without_the_ignored_ones() {
    let bench = project();
    let text = bench.ok("Grep", json!({"pattern": "run"})).await;
    assert_eq!(lines(&text), [".github/ci.yml", "src/lib.ts", "src/main.rs"]);
    assert!(text.ends_with("main.rs"), "the oldest comes last: {text}");
    assert_eq!(
        lines(&bench.ok("Grep", json!({"regex": "RUN", "ignore_case": true, "type": "ts"})).await),
        ["src/lib.ts"]
    );
    assert_eq!(
        lines(&bench.ok("Grep", json!({"pattern": "run", "include": "*.rs, *.yml"})).await),
        [".github/ci.yml", "src/main.rs"]
    );
    // Named files and folders are searched whatever the ignore files say.
    assert_eq!(
        lines(&bench.ok("Grep", json!({"pattern": "run", "path": "target"})).await),
        ["target/out.rs"]
    );
    assert_eq!(bench.ok("Grep", json!({"pattern": "nowhere"})).await, "No match in 5 files.");
    assert!(
        bench.ok("Grep", json!({"pattern": "run", "glob": "*.py"})).await.starts_with("No file was searched")
    );
    assert!(bench.err("Grep", json!({"pattern": "x", "path": "sorc"})).await.contains("does not exist"));
}

#[tokio::test]
async fn grep_shows_lines_with_what_is_around_them() {
    let bench = project();
    let content = |more: serde_json::Value| {
        let mut input = json!({"pattern": "run", "output_mode": "content", "path": "src/main.rs"});
        input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        input
    };
    assert_eq!(bench.ok("Grep", content(json!({}))).await, "2:    run();\n5:fn run() {}");
    assert_eq!(bench.ok("Grep", content(json!({"-n": false}))).await, "    run();\nfn run() {}");
    assert_eq!(
        bench.ok("Grep", content(json!({"-B": "1"}))).await,
        "1-fn main() {\n2:    run();\n--\n4-\n5:fn run() {}"
    );
    assert_eq!(
        bench.ok("Grep", content(json!({"head_limit": 1}))).await,
        "2:    run();\n[more; go on with offset=1]"
    );
    assert_eq!(bench.ok("Grep", content(json!({"offset": 1}))).await, "5:fn run() {}");
    let all = bench.ok("Grep", json!({"pattern": "fn run", "output_mode": "content"})).await;
    assert_eq!(all.replace('\\', "/"), "src/main.rs\n5:fn run() {}");
    let count = bench.ok("Grep", json!({"pattern": "run", "output_mode": "count"})).await;
    assert!(count.replace('\\', "/").contains("src/main.rs:2\n[4 matching lines in 3 files]"), "{count}");
}

#[tokio::test]
async fn grep_understands_what_can_only_mean_one_thing() {
    let bench = project();
    let plain = bench.ok("Grep", json!({"pattern": "main("})).await;
    assert!(plain.contains("main.rs\n[`pattern` is not a valid regex"), "{plain}");
    let spans = bench.ok("Grep", json!({"pattern": "\\{\\n    run", "output_mode": "content"})).await;
    assert!(spans.ends_with("1:fn main() {\n2:    run();"), "{spans}");
    let dot = bench.ok("Grep", json!({"pattern": "fn main.*fn run", "multiline": true})).await;
    assert!(dot.ends_with("main.rs"), "{dot}");
    assert!(bench.err("Grep", json!({"pattern": "(?<!x)run"})).await.contains("look-around"));
}

/// A line of minified code is cut around what was looked for.
#[tokio::test]
async fn grep_cuts_a_long_line_around_the_match() {
    let bench = Bench::new();
    bench.write("min.js", format!("{}NEEDLE{}\n", "é".repeat(2_000_000), "y".repeat(2_000_000)));
    let text = bench.ok("Grep", json!({"pattern": "NEEDLE", "output_mode": "content"})).await;
    assert!(text.len() < 600 && text.contains("éNEEDLEy") && text.ends_with("y…"), "{text}");
}

/// CC-266, OC-065
#[tokio::test]
async fn glob_finds_the_newest_first() {
    let bench = project();
    let glob = |pattern: &str| json!({"pattern": pattern});
    let text = bench.ok("Glob", glob("*.{rs,ts}")).await;
    assert_eq!(text.replace('\\', "/"), "src/lib.ts\nsrc/main.rs");
    assert_eq!(bench.ok("Glob", glob("src/**/*.rs")).await.replace('\\', "/"), "src/main.rs");
    assert_eq!(bench.ok("Glob", glob("./src/main.rs")).await.replace('\\', "/"), "src/main.rs");
    let absolute = bench.root().join("src/*.ts");
    assert_eq!(bench.ok("Glob", glob(absolute.to_str().unwrap())).await.replace('\\', "/"), "src/lib.ts");
    assert_eq!(bench.ok("Glob", glob("*.md")).await, "No file fits.");
    assert_eq!(bench.ok("Glob", glob("sr*")).await, "No file, but these folders:\nsrc");
    let ignored = bench.ok("Glob", glob("*.log")).await;
    assert_eq!(ignored, "No file fits. 1 ignored files do, such as:\ndebug.log");
    assert!(bench.err("Glob", glob("src/[")).await.contains("not a file pattern"));
}

/// Folders the person keeps unreadable don't show up in any search.
#[tokio::test]
async fn hidden_folders_are_not_searched() {
    let mut bench = project();
    let secret = bench.write("secrets/key.rs", "run\n").parent().unwrap().to_owned();
    bench.confinement = Confinement::Sandbox {
        writable: vec![],
        unreadable: vec![secret],
        read_only: vec![],
        readable: vec![],
        without_variables: Vec::new(),
        unix_sockets: vec![],
        network: false,
        only_hosts: None,
        alone: false,
        local_ports: vec![],
    };
    assert!(!bench.ok("Grep", json!({"pattern": "run"})).await.contains("secrets"));
    assert!(!bench.ok("Glob", json!({"pattern": "*.rs"})).await.contains("secrets"));
    assert!(
        bench
            .err("Grep", json!({"pattern": "run", "path": "secrets"}))
            .await
            .contains("Read access denied for")
    );
}

/// The program says for each file whether a search may show its name, or what is in it.
#[tokio::test]
async fn a_search_passes_over_single_files() {
    let bench = Bench::with(|options| {
        options.passes_over = std::sync::Arc::new(|_, shows_text| {
            Box::new(move |path| path.ends_with("deep/refused.rs") || shows_text && path.ends_with(".env"))
        });
    });
    for file in ["src/main.rs", "src/deep/refused.rs", "src/deep/other.rs", "src/.env"] {
        bench.write(file, "run\n");
    }
    let found = bench.ok("Grep", json!({"pattern": "run"})).await.replace('\\', "/");
    let mut found: Vec<&str> = found.lines().collect();
    found.sort_unstable();
    assert_eq!(found, ["src/deep/other.rs", "src/main.rs"]);
    let named =
        bench.ok("Grep", json!({"pattern": "run", "path": "src/.env", "output_mode": "content"})).await;
    assert!(named.contains("run"), "the call names it, so that was asked about: {named}");
    let names = bench.ok("Glob", json!({"pattern": "**/*"})).await;
    assert!(names.contains(".env") && !names.contains("refused.rs"), "{names}");
}

/// Rules name real paths, and a project can be reached through a link.
#[cfg(unix)]
#[tokio::test]
async fn what_is_left_out_stays_out_behind_a_link() {
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&asked);
    let mut bench = Bench::with(move |options| {
        options.passes_over = std::sync::Arc::new(move |_, _| {
            let seen = std::sync::Arc::clone(&seen);
            Box::new(move |path| {
                seen.lock().unwrap().push(path.to_owned());
                path.ends_with("src/refused.rs")
            })
        });
    });
    for file in ["src/main.rs", "src/refused.rs", "src/closed/key.rs"] {
        bench.write(file, "run\n");
    }
    let real = bench.root().canonicalize().unwrap().join("src");
    std::os::unix::fs::symlink(&real, bench.root().join("way")).unwrap();
    bench.confinement = bench.confined();
    let Confinement::Sandbox { unreadable, .. } = &mut bench.confinement else { unreachable!() };
    unreadable.push(real.join("closed"));
    for place in ["src", "way"] {
        for (name, input) in [
            ("Grep", json!({"pattern": "run", "path": place})),
            ("Glob", json!({"pattern": "**/*.rs", "path": place})),
        ] {
            let found = bench.ok(name, input).await;
            assert!(found.contains("main.rs"), "{name} in {place}: {found}");
            assert!(!found.contains("refused") && !found.contains("key"), "{name} in {place}: {found}");
        }
    }
    let asked = asked.lock().unwrap();
    assert!(asked.iter().all(|path| path.starts_with(&real)), "only real paths: {asked:?}");
}

/// STATE-100, STATE-102, SAFE-115
#[cfg(unix)]
#[tokio::test]
async fn odd_names_and_pipes_do_no_harm() {
    let bench = Bench::new();
    bench.write("a\nb.txt", "run\n");
    bench.write("$(touch pwned)", "run\n");
    std::process::Command::new("mkfifo").arg(bench.root().join("pipe")).status().unwrap();
    std::os::unix::fs::symlink(bench.root(), bench.root().join("loop")).unwrap();
    let text = bench.ok("Grep", json!({"pattern": "run"})).await;
    assert_eq!(lines(&text), ["$(touch pwned)", "a\\nb.txt"].map(|line| line.replace('\\', "/")));
    assert!(!bench.root().join("pwned").exists());
}

/// Thousands of files with thousands of matches: limited, sorted, quick and always the same.
#[tokio::test]
async fn a_large_project_is_searched_quickly() {
    let bench = Bench::new();
    for folder in 0..100 {
        for file in 0..100 {
            bench.write(&format!("d{folder:03}/f{file:03}.txt"), "match\n".repeat(20));
        }
    }
    let started = Instant::now();
    let content = json!({"pattern": "match", "output_mode": "content"});
    let first = bench.ok("Grep", content.clone()).await;
    assert!(first.replace('\\', "/").starts_with("d000/f000.txt\n1:match\n"));
    assert!(first.ends_with("[more; go on with offset=200]"));
    assert_eq!(first, bench.ok("Grep", content).await);
    let files = bench.ok("Grep", json!({"pattern": "match"})).await;
    assert!(files.ends_with("[100 of 10000 files; go on with offset=100]"), "{files}");
    let glob = bench.ok("Glob", json!({"pattern": "**/*.txt"})).await;
    assert!(glob.ends_with("[the newest 100 of 10000 files; use a narrower pattern]"));
    assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
}

#[tokio::test]
async fn an_interrupt_stops_a_search() {
    let bench = project();
    bench.cancel.cancel();
    assert!(bench.err("Grep", json!({"pattern": "run"})).await.starts_with("interrupted"));
}
