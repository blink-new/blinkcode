//! Errors after an edit, with a language server that runs as a real program.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_api::Confinement;
use blinkcode_tools::lsp::{Server, Servers};
use serde_json::json;
use support::Bench;

fn bench(mode: &str) -> Bench {
    let program = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/language_server.py");
    let server = Server {
        name: "test-server".into(),
        command: vec!["python3".into(), program.into(), mode.into()],
        endings: vec![("t".into(), "test".into())],
        markers: vec!["root.toml".into()],
        outermost: false,
        settings: json!({"a": 1}),
    };
    let servers = Servers::new(Confinement::None).with_server(server).with_wait(Duration::from_secs(5));
    let bench = Bench::with(|options| options.language_servers = Some(Arc::new(servers)));
    bench.write("root.toml", "");
    bench
}

fn edit(file: &str, old: &str, new: &str) -> serde_json::Value {
    json!({"file_path": file, "old_string": old, "new_string": new})
}

/// CC-285, CX-213, OC-137
#[tokio::test]
async fn only_new_errors_are_reported() {
    let bench = bench("quick");
    bench.write("a.t", "one\nBAD before\ntwo\n");
    let good = bench.ok("Edit", edit("a.t", "one", "zero\nWARN\nONE")).await;
    assert!(!good.contains("New errors"), "an old error or a warning is no news: {good}");
    let bad = bench.ok("Edit", edit("a.t", "two", "BAD two")).await;
    assert!(bad.ends_with("New errors, says test-server:\na.t:5: this is bad"), "{bad}");
    let again = bench.ok("Edit", edit("a.t", "zero", "0")).await;
    assert!(!again.contains("New errors"), "told twice: {again}");
    // Gone and back again is new again.
    bench.ok("Edit", edit("a.t", "BAD two", "two")).await;
    assert!(bench.ok("Edit", edit("a.t", "two", "BAD two")).await.contains("New errors"));
}

#[tokio::test]
async fn an_edit_that_breaks_another_file_says_so() {
    let bench = bench("quick");
    bench.write("lib.t", "def thing\n");
    let new = bench.ok("Write", json!({"file_path": "new.t", "content": "BAD\n"})).await;
    assert!(new.ends_with("new.t:1: this is bad"), "{new}");
    bench.ok("Edit", edit("lib.t", "def thing", "def thing ")).await;
    bench.write("user.t", "x\n");
    bench.ok("Edit", edit("user.t", "x", "use thing")).await;
    let broken = bench.ok("Edit", edit("lib.t", "def thing ", "def other")).await;
    assert!(broken.ends_with("user.t:1: unknown thing"), "{broken}");
}

#[tokio::test]
async fn a_slow_start_costs_the_first_errors_nothing() {
    let bench = bench("slow");
    bench.write("a.t", "BAD before\none\n");
    let bad = bench.ok("Edit", edit("a.t", "one", "BAD one")).await;
    assert!(bad.ends_with("New errors, says test-server:\na.t:2: this is bad"), "{bad}");
}

/// An edit never fails and never waits because of a server that is broken or not there.
#[tokio::test]
async fn an_edit_works_without_a_server() {
    let bench = bench("broken");
    bench.write("a.t", "one\n");
    bench.write("a.unknown", "one\n");
    let started = Instant::now();
    for file in ["a.t", "a.t", "a.unknown"] {
        let old = bench.read(file);
        assert!(
            bench.ok("Edit", edit(file, old.trim(), &format!("{}x", old.trim()))).await.starts_with("Edited")
        );
    }
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
}

/// The servers people really have. Run it where they are installed:
/// `cargo nextest run -p blinkcode-tools --run-ignored only -E 'test(real_servers)'`
#[tokio::test]
#[ignore = "needs rust-analyzer, typescript-language-server, pyright and gopls"]
async fn real_servers_find_a_type_error() {
    let servers = Servers::new(Confinement::None).with_wait(Duration::from_secs(60));
    let bench = Bench::with(|options| options.language_servers = Some(Arc::new(servers)));
    bench.write("Cargo.toml", "[package]\nname = \"a\"\nedition = \"2024\"\n");
    bench.write("src/lib.rs", "pub fn f() -> u32 {\n    1\n}\n");
    bench.write("tsconfig.json", "{\"compilerOptions\": {\"strict\": true}}");
    bench.write("a.ts", "export const n: number = 1;\n");
    bench.write("a.py", "n: int = 1\n");
    bench.write("go.mod", "module a\n\ngo 1.21\n");
    bench.write("a.go", "package a\n\nvar N int = 1\n");
    for (file, server) in
        [("a.ts", "typescript"), ("a.py", "pyright"), ("a.go", "gopls"), ("src/lib.rs", "rust-analyzer")]
    {
        let started = Instant::now();
        let said = bench.ok("Edit", edit(file, "1", "\"x\"")).await;
        assert!(
            said.contains("New errors") && said.contains(server),
            "{file} after {:?}: {said}",
            started.elapsed()
        );
    }
}
