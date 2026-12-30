//! Errors after an edit, with a language server that runs as a real program.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_api::Confinement;
use blinkcode_tools::lsp::{Asked, Server, Servers};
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
        asked: match mode {
            "asked" => Asked::Always,
            "offers" => Asked::IfItOffers,
            _ => Asked::Never,
        },
        settings: json!({"a": 1}),
        env: Vec::new(),
    };
    let servers = Servers::new().with(vec![server]).with_wait(Duration::from_secs(5));
    let bench = Bench::with(|options| {
        options.language_servers = Some(Arc::new(servers));
        options.helpers = Arc::new(|_, _| Some(Confinement::None));
    });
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

/// One of the person's own says in its greeting what it can do.
#[tokio::test]
async fn a_server_that_offers_it_is_asked() {
    let bench = bench("offers");
    bench.write("a.t", "one\ntwo\n");
    let bad = bench.ok("Edit", edit("a.t", "two", "BAD two")).await;
    assert!(bad.contains("a.t:2: this is bad"), "{bad}");
}

/// TypeScript 7 says nothing by itself.
#[tokio::test]
async fn a_server_that_must_be_asked_is_asked() {
    let bench = bench("asked");
    bench.write("a.t", "BAD before\none\n");
    let bad = bench.ok("Edit", edit("a.t", "one", "BAD one")).await;
    assert!(bad.ends_with("New errors, says test-server:\na.t:2: this is bad"), "{bad}");
}

/// rust-analyzer first says that all is well, and then lets the compiler look.
#[tokio::test]
async fn a_server_that_is_still_busy_is_waited_for() {
    let bench = bench("busy");
    bench.write("a.t", "one\n");
    let bad = bench.ok("Edit", edit("a.t", "one", "BAD one")).await;
    assert!(bad.ends_with("a.t:1: this is bad"), "{bad}");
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

/// The servers people really have. Run them where they are installed:
/// `cargo nextest run -p blinkcode-tools --run-ignored only -E 'test(finds_a_type_error)'`
async fn finds(file: &str, content: &str, project: &[(&str, &str)], server: &str) {
    let servers = Servers::new().with_wait(Duration::from_secs(50));
    let bench = Bench::with(|options| {
        options.language_servers = Some(Arc::new(servers));
        options.helpers = Arc::new(|_, _| Some(Confinement::None));
    });
    for (name, content) in project {
        bench.write(name, content);
    }
    bench.write(file, content);
    let started = Instant::now();
    let said = bench.ok("Edit", edit(file, "1", "\"x\"")).await;
    assert!(said.contains(&format!("New errors, says {server}")), "after {:?}: {said}", started.elapsed());
}

#[tokio::test]
#[ignore = "needs TypeScript 7, or typescript-language-server"]
async fn typescript_finds_a_type_error() {
    finds("a.ts", "export const n: number = 1;\n", &[("tsconfig.json", "{}")], "tsc").await;
}

#[tokio::test]
#[ignore = "needs pyright"]
async fn pyright_finds_a_type_error() {
    finds("a.py", "n: int = 1\n", &[("pyproject.toml", "")], "pyright").await;
}

#[tokio::test]
#[ignore = "needs gopls"]
async fn gopls_finds_a_type_error() {
    finds("a.go", "package a\n\nvar N int = 1\n", &[("go.mod", "module a\n\ngo 1.21\n")], "gopls").await;
}

#[tokio::test]
#[ignore = "needs rust-analyzer"]
async fn rust_analyzer_finds_a_type_error() {
    let project = [("Cargo.toml", "[package]\nname = \"a\"\nedition = \"2024\"\n")];
    finds("src/lib.rs", "pub fn f() -> u32 {\n    1\n}\n", &project, "rust-analyzer").await;
}
