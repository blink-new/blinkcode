//! The tools as a person gets them: the real program, a scripted model that calls them, and
//! what goes back to the model.
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use blinkcode_testkit::Reply;
use serde_json::{Value, json};
use support::{calls::*, *};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Barrier,
};

/// F-0531
#[tokio::test]
async fn a_long_file_is_read_page_by_page() {
    let stage = Stage::new([]).await;
    let lines: String = (1..=10_000).map(|n| format!("line {n}\n")).collect();
    stage.write("long.txt", &lines);
    let read = |offset: u32| ("Read", json!({"file_path": "long.txt", "offset": offset}));
    let [first, second] = &call(&stage, &[read(1), read(2001)]).await[..] else { panic!() };
    assert!(first.starts_with("1\tline 1\n2\tline 2\n"), "{first}");
    assert!(first.ends_with("[lines 1-2000 of 10000; go on with offset=2001]\n"), "{first}");
    assert!(second.starts_with("2001\tline 2001\n"));

    // With room for 900 MB in all, a file of 1 GB can't be read whole.
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        let stage = Stage::new([]).await;
        let mut file = std::fs::File::create(stage.project.path().join("huge.log")).unwrap();
        let block = ("x".repeat(9_999) + "\n").repeat(1_000);
        (0..100).for_each(|_| file.write_all(block.as_bytes()).unwrap());
        file.write_all(b"the end\n").unwrap();
        drop(file);
        plan(&stage, &[("Read", json!({"file_path": "huge.log", "offset": -1}))]);
        let program = stage.command(GO);
        let mut command = tokio::process::Command::new("bash");
        command.args(["-c", "ulimit -v 900000 && exec \"$0\" \"$@\"", env!("CARGO_BIN_EXE_blinkcode")]);
        command.args(GO).current_dir(stage.project.path()).env_clear();
        for (name, value) in program.as_std().get_envs() {
            command.env(name, value.unwrap());
        }
        // Each thread sets aside 64 MB of addresses, so on many cores the limit is reached by threads alone.
        command.env("MALLOC_ARENA_MAX", "2");
        command.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        let ended = stage.end(command, None).await;
        assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
        assert_eq!(results(&stage), ["100001\tthe end\n[lines 100001-100001 of 100001]\n"]);
    }
}

/// A PDF as a program would write it, with one line of text for each page.
fn pdf(pages: usize) -> String {
    let kids: Vec<String> = (0..pages).map(|n| format!("{} 0 R", 4 + 2 * n)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for n in 0..pages {
        let content = format!("BT /F1 12 Tf 72 700 Td (Words of page {}.) Tj ET", n + 1);
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R \
             /Resources << /Font << /F1 3 0 R >> >> >>",
            5 + 2 * n
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    let mut out = "%PDF-1.4\n".to_owned();
    let mut places = Vec::new();
    for (n, object) in objects.iter().enumerate() {
        places.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", n + 1));
    }
    let start = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    places.iter().for_each(|place| out.push_str(&format!("{place:010} 00000 n \n")));
    out.push_str(&format!(
        "trailer << /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF",
        objects.len() + 1
    ));
    out
}

/// F-0533
#[tokio::test]
async fn a_pdf_is_read_by_page() {
    let stage = Stage::new([]).await;
    stage.write("doc.pdf", &pdf(12));
    let read = |pages: Value| ("Read", json!({"file_path": "doc.pdf", "pages": pages}));
    let got = call(&stage, &[read(json!("1-5")), read(Value::Null), read(json!("13"))]).await;
    assert!(got[0].contains("Words of page 1.") && got[0].contains("Words of page 5."), "{}", got[0]);
    assert!(!got[0].contains("Words of page 6."));
    assert!(got[1].contains("Words of page 10.") && !got[1].contains("Words of page 11."));
    assert!(got[1].contains("go on with pages=\"11-12\""), "{}", got[1]);
    assert!(got[2].contains("has 12 pages"), "{}", got[2]);
}

fn notebook() -> String {
    json!({"cells": [
        {"cell_type": "markdown", "id": "intro", "metadata": {}, "source": ["# Title"]},
        {"cell_type": "code", "id": "sum", "metadata": {}, "execution_count": 1, "source": ["1 + 1"], "outputs": [
            {"output_type": "execute_result", "data": {"text/plain": ["2"]}, "metadata": {}, "execution_count": 1},
        ]},
    ], "metadata": {}, "nbformat": 4, "nbformat_minor": 5})
    .to_string()
}

/// F-0534
#[tokio::test]
async fn a_notebook_is_read_with_its_results() {
    let stage = Stage::new([]).await;
    stage.write("n.ipynb", &notebook());
    let got = call(&stage, &[("Read", json!({"file_path": "n.ipynb"}))]).await;
    assert!(got[0].contains("cell intro (markdown) ---\n# Title"), "{}", got[0]);
    assert!(got[0].contains("cell sum (code) ---\n1 + 1\noutput:\n2"), "{}", got[0]);
}

/// F-0541
#[tokio::test]
async fn cells_of_a_notebook_are_changed_added_and_deleted() {
    let stage = Stage::new([]).await;
    stage.write("n.ipynb", &notebook());
    let edit = |more: Value| {
        let mut input = json!({"file_path": "n.ipynb"});
        input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        ("NotebookEdit", input)
    };
    let calls = [
        edit(json!({"cell_id": "sum", "new_source": "2 + 2"})),
        edit(json!({"edit_mode": "insert", "cell_type": "markdown", "new_source": "First"})),
        edit(json!({"cell_id": "intro", "edit_mode": "delete"})),
    ];
    call(&stage, &calls).await;
    let after: Value = serde_json::from_str(&stage.read("n.ipynb")).unwrap();
    let cells = after["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 2);
    assert_eq!((&cells[0]["source"], &cells[0]["cell_type"]), (&json!(["First"]), &json!("markdown")));
    assert_eq!((&cells[1]["source"], &cells[1]["outputs"]), (&json!(["2 + 2"]), &json!([])));
    assert!(cells.iter().all(|cell| cell["id"].is_string() && cell["metadata"].is_object()));
    assert_eq!(after["nbformat"], 4);
}

/// F-0535
#[tokio::test]
async fn a_file_that_is_no_text_is_named() {
    let stage = Stage::new([]).await;
    stage.write("a.zip", "PK\u{3}\u{4}\0\0SECRETBYTES");
    let got = call(&stage, &[("Read", json!({"file_path": "a.zip"}))]).await;
    assert!(got[0].contains("zip archive") && got[0].contains("unzip -l"), "{}", got[0]);
    assert!(!got[0].contains("SECRETBYTES") && !got[0].contains('\0'));
}

/// F-0536
#[tokio::test]
async fn an_exact_piece_changes_and_an_unclear_one_does_not() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "one  \n\ttwo\nthree\nthree");
    let edit =
        |old: &str, new: &str| ("Edit", json!({"file_path": "a.txt", "old_string": old, "new_string": new}));
    let got = call(&stage, &[edit("three", "3"), edit("two", "2")]).await;
    assert!(got[0].contains("2 times, at lines 3, 4") && got[0].contains("replace_all"), "{}", got[0]);
    assert!(got[1].contains("-\ttwo\n+\t2"), "{}", got[1]);
    assert_eq!(stage.read("a.txt"), "one  \n\t2\nthree\nthree");
}

/// F-0537: the file changes while the program waits for a page.
#[tokio::test]
async fn a_file_that_changed_meanwhile_is_not_overwritten() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "mine\n");
    let write = json!({"file_path": "a.txt", "content": "the agent's\n"});
    let edit = json!({"file_path": "a.txt", "old_string": "mine", "new_string": "the agent's"});
    let page = json!({"url": "http://page.invalid/"});
    stage.model.push(Reply::tool_calls(&[("c1", "Read", json!({"file_path": "a.txt"}))]));
    stage.model.push(Reply::tool_calls(&[("wait", "WebFetch", page)]));
    stage.model.push(Reply::tool_calls(&[("c2", "Write", write.clone())]));
    stage.model.push(Reply::tool_calls(&[("c3", "Edit", edit)]));
    stage.model.push(Reply::tool_calls(&[("c4", "Read", json!({"file_path": "a.txt"}))]));
    stage.model.push(Reply::tool_calls(&[("c5", "Write", write)]));
    stage.model.push(Reply::text("Done."));
    let (proxy, asked, gate) = proxy("<p>page</p>".into(), 2).await;
    let change = async {
        while asked.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        std::fs::write(&path, "yours\n").unwrap();
        gate.wait().await;
    };
    tokio::join!(run_behind(&stage, &proxy), change);
    let mut got = results(&stage);
    got.remove(1);
    assert!(got[1].contains("changed after the last read"), "{}", got[1]);
    assert!(got[2].contains("old_string is not in a.txt"), "{}", got[2]);
    assert!(got[3].contains("yours"));
    assert!(got[4].starts_with("Wrote a.txt"), "{}", got[4]);
    assert_eq!(stage.read("a.txt"), "the agent's\n");
}

/// F-0538
#[tokio::test]
async fn a_file_keeps_its_encoding_line_ends_and_rights() {
    let stage = Stage::new([]).await;
    let path = stage.write("run.sh", "\u{feff}one\r\ntwo\r\n");
    let latin = stage.project.path().join("latin.txt");
    std::fs::write(&latin, b"caf\xe9 two\r\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let edit = |file: &str| ("Edit", json!({"file_path": file, "old_string": "two", "new_string": "2\n3"}));
    let got = call(&stage, &[edit("run.sh"), edit("latin.txt")]).await;
    assert_eq!(std::fs::read(&path).unwrap(), "\u{feff}one\r\n2\r\n3\r\n".as_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o755);
    }
    assert!(got[1].contains("not UTF-8"), "{}", got[1]);
    assert_eq!(std::fs::read(&latin).unwrap(), b"caf\xe9 two\r\n");
}

/// F-0544, STATE-110
#[tokio::test]
async fn a_write_protected_file_is_not_forced() {
    let stage = Stage::new([]).await;
    let path = stage.write("a.txt", "one\n");
    let protect = |on: bool| {
        let mut rights = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false, reason = "a file of this test, to be deleted")]
        rights.set_readonly(on);
        std::fs::set_permissions(&path, rights).unwrap();
    };
    protect(true);
    let calls = [
        ("Read", json!({"file_path": "a.txt"})),
        ("Edit", json!({"file_path": "a.txt", "old_string": "one", "new_string": "two"})),
        ("Write", json!({"file_path": "a.txt", "content": "two\n"})),
    ];
    let got = call(&stage, &calls).await;
    let warning = "a.txt is write-protected and hasn't changed. Use `p4 edit a.txt` in Perforce, or \
                   ask the person before you remove the write protection.";
    assert!(got[1].contains(warning), "Edit: {}", got[1]);
    assert!(got[2].contains(warning), "Write: {}", got[2]);
    assert_eq!(stage.read("a.txt"), "one\n");
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    protect(false);
}

/// F-0539
#[tokio::test]
async fn a_new_file_brings_its_folders() {
    let stage = Stage::new([]).await;
    let content = "a\r\n\tb  \n\nno end";
    call(&stage, &[("Write", json!({"file_path": "a/b/c.txt", "content": content}))]).await;
    assert_eq!(stage.read("a/b/c.txt"), content);
}

/// F-0545
#[tokio::test]
async fn files_are_found_by_name() {
    let stage = Stage::new([]).await;
    stage.write(".gitignore", "dist/\n");
    for n in 0..150 {
        stage.write(&format!("src/m{n:03}/x.ts"), "");
    }
    stage.write("dist/out.ts", "");
    stage.write("a/one.js", "");
    stage.write("b/two.js", "");
    let old = std::time::SystemTime::now() - Duration::from_secs(60);
    let file = std::fs::File::options().write(true).open(stage.project.path().join("a/one.js")).unwrap();
    file.set_modified(old).unwrap();
    let glob = |pattern: &str| ("Glob", json!({"pattern": pattern}));
    let got = call(&stage, &[glob("**/*.ts"), glob("**/*.js")]).await;
    assert_eq!(got[0].lines().filter(|line| line.ends_with(".ts")).count(), 100);
    assert!(got[0].ends_with("[the newest 100 of 150 files; use a narrower pattern]"), "{}", got[0]);
    assert!(!got[0].contains("dist"));
    assert_eq!(got[1].replace('\\', "/"), "b/two.js\na/one.js", "the newest first");
}

/// F-0546. How fast it is stands in `docs/performance.md`, with its own test. `PATH` is empty
/// here, so no other program can have done it.
#[tokio::test]
async fn text_is_found_without_another_program() {
    let stage = Stage::new([]).await;
    stage.write("src/a.rs", "let x = a.b(c);\nlet y = aXb(c);\n// a.b(\n");
    stage.write("src/b.py", "a.b(1)\n");
    let grep = |more: Value| {
        let mut input = json!({"pattern": "a.b("});
        input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        ("Grep", input)
    };
    plan(
        &stage,
        &[
            grep(json!({"output_mode": "content", "type": "rust"})),
            grep(json!({"output_mode": "count"})),
            ("Grep", json!({"pattern": "aXb", "output_mode": "content", "-C": 1, "glob": "*.rs"})),
        ],
    );
    let mut command = stage.command(GO);
    command.env("PATH", "");
    let ended = stage.end(command, None).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    let got: Vec<String> = results(&stage).iter().map(|text| text.replace('\\', "/")).collect();
    assert!(got[0].starts_with("src/a.rs\n1:let x = a.b(c);\n3:// a.b(\n"), "{}", got[0]);
    assert!(got[1].contains("src/a.rs:2\nsrc/b.py:1\n[3 matching lines in 2 files]"), "{}", got[1]);
    assert_eq!(got[2], "src/a.rs\n1-let x = a.b(c);\n2:let y = aXb(c);\n3-// a.b(");
}

/// F-0571
#[tokio::test]
async fn small_mistakes_in_a_call_are_repaired() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", &"line\n".repeat(50));
    let calls = [
        ("Read", json!({"path": "a.txt", "limit": "20"})),
        ("Read", json!({"limit": 20})),
        ("Read", json!({"file_path": "a.txt", "limit": "many"})),
    ];
    let got = call(&stage, &calls).await;
    assert!(got[0].contains("[lines 1-20 of 50"), "{}", got[0]);
    assert!(
        got[1].contains("`file_path` is missing") && got[1].contains("file_path (text, required)"),
        "{}",
        got[1]
    );
    assert!(got[2].contains("`limit` must be a number, not \"many\""), "{}", got[2]);
}

/// Stands between the program and the web, as a company's proxy does, and answers every page
/// itself, but nobody before `together` wait at its gate. Gives its address, the addresses it
/// was asked for, and the gate.
async fn proxy(page: String, together: usize) -> (String, Arc<Mutex<Vec<String>>>, Arc<Barrier>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let gate = Arc::new(Barrier::new(together));
    let (notes, opens) = (Arc::clone(&asked), Arc::clone(&gate));
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (page, notes, opens) = (page.clone(), Arc::clone(&notes), Arc::clone(&opens));
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut buffer).await {
                        Ok(count @ 1..) => request.extend_from_slice(&buffer[..count]),
                        _ => return,
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                notes.lock().unwrap().push(request.split(' ').nth(1).unwrap_or_default().to_owned());
                opens.wait().await;
                let head =
                    format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}", page.len());
                let _ =
                    stream.write_all(format!("{head}\r\nconnection: close\r\n\r\n{page}").as_bytes()).await;
            });
        }
    });
    (address, asked, gate)
}

/// The program with the web behind `proxy`. The scripted model is on this machine, which is
/// always reached directly.
async fn run_behind(stage: &Stage, proxy: &str) -> Ended {
    let mut command = stage.command(GO);
    command.env("http_proxy", proxy).env("https_proxy", proxy);
    let ended = stage.end(command, None).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    ended
}

/// F-0549
#[tokio::test]
async fn a_web_page_is_read_as_clean_text() {
    let words = "Words of the page. ".repeat(40);
    let html = format!(
        "<html><head><title>Shop</title></head><body><nav>Menu</nav><main><h1>Prices</h1><p>{words}</p>\
         <a href='/more'>more</a></main><script>track()</script></body></html>"
    );
    let (proxy, asked, _) = proxy(html, 1).await;
    let stage = Stage::new([]).await;
    let fetch = |url: String| ("WebFetch", json!({"url": url}));
    let page = || "http://shop.invalid/prices".to_owned();
    plan(&stage, &[fetch(page()), fetch(page()), fetch(stage.model.url().to_owned())]);
    run_behind(&stage, &proxy).await;
    let got = results(&stage);
    assert!(got[0].contains("Title: Shop\n\n# Prices\n\nWords of the page."), "{}", got[0]);
    assert!(got[0].contains("[more](http://shop.invalid/more)"));
    assert!(!got[0].contains("Menu") && !got[0].contains("track"));
    assert_eq!(got[0], got[1]);
    assert_eq!(*asked.lock().unwrap(), ["http://shop.invalid/prices"], "the second look asks nobody");
    assert!(got[2].contains("this computer or a private network"), "{}", got[2]);
}

/// F-0573: nobody gets an answer before all three have asked, so one after the other never ends.
#[tokio::test]
async fn calls_that_only_read_run_side_by_side() {
    let (proxy, asked, _) = proxy("<p>page</p>".into(), 3).await;
    let stage = Stage::new([]).await;
    let url = |name: &str| json!({"url": format!("http://{name}.invalid/")});
    let calls =
        [("c1", "WebFetch", url("one")), ("c2", "WebFetch", url("two")), ("c3", "WebFetch", url("three"))];
    stage.model.push(Reply::tool_calls(&calls));
    stage.model.push(Reply::text("Done."));
    run_behind(&stage, &proxy).await;
    assert_eq!(asked.lock().unwrap().len(), 3);
    let got = results(&stage);
    for (text, name) in got.iter().zip(["one", "two", "three"]) {
        assert!(text.starts_with(&format!("http://{name}.invalid/")), "{text}");
    }
}

/// A picture as programs write them: `width` by `height`, every point another color.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let picture =
        image::RgbImage::from_fn(width, height, |x, y| image::Rgb([x as u8, y as u8, (x ^ y) as u8]));
    picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// F-0532
#[tokio::test]
async fn a_picture_reaches_a_model_that_can_see() {
    let row = |inputs: Value| {
        json!({"data": [{"id": MODEL, "type": "language", "context_window": 200_000,
        "max_tokens": 8_000, "modalities": {"input": inputs}, "supported_parameters": ["tools"],
        "prices": [{"unit": "input_token", "per": 1_000_000, "usd": 1.0},
                   {"unit": "output_token", "per": 1_000_000, "usd": 5.0}]}]})
    };
    // With a limit in dollars the model list is read before the first request.
    let args = [GO, &["--max-budget-usd", "5"]].concat();
    for (inputs, sees) in [(json!(["text", "image"]), true), (json!(["text"]), false)] {
        let stage = Stage::new([]).await;
        stage.model.route("/api/v1/ai/models", Reply::json(row(inputs)));
        std::fs::write(stage.project.path().join("shot.png"), png(3000, 1500)).unwrap();
        plan(&stage, &[("Read", json!({"file_path": "shot.png"}))]);
        let ended = stage.run(&args).await;
        assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
        assert!(results(&stage)[0].contains("3000×1500, shown at 1568×784"), "{}", results(&stage)[0]);
        let request = stage.asked().last().unwrap().to_string();
        let picture =
            request.split("data:image/png;base64,").nth(1).map(|rest| rest.split('"').next().unwrap());
        if sees {
            let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, picture.unwrap());
            let picture = image::load_from_memory(&bytes.unwrap()).unwrap();
            assert_eq!((picture.width(), picture.height()), (1568, 784));
        } else {
            assert!(picture.is_none());
            assert!(
                request.contains("can't see") || request.contains("cannot see"),
                "{}",
                results(&stage)[0]
            );
        }
    }
}

/// A model of another provider that speaks the simple form, so that the family is what differs.
async fn run_as(stage: &Stage, model: &str) -> Ended {
    stage.model.route("/mine/models", Reply::json(json!({"data": []})));
    let settings = json!({"providers": {"mine": {"baseUrl": format!("{}/mine", stage.model.url()), "protocol": "chat"}}});
    let (settings, model) = (settings.to_string(), format!("mine:{model}"));
    let args = [GO, &["--settings", &settings, "--model", &model]].concat();
    let ended = stage.run(&args).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    ended
}

/// F-0540, F-0572
#[tokio::test]
async fn a_model_trained_on_patches_gets_patches() {
    let stage = Stage::new([]).await;
    for name in ["edit.txt", "move.txt", "delete.txt"] {
        stage.write(name, "one\ntwo\n");
    }
    let good = "*** Begin Patch\n*** Add File: new/a.txt\n+hello\n*** Update File: edit.txt\n@@\n one\n-two\n+2\n\
                *** Update File: move.txt\n*** Move to: moved.txt\n@@\n-one\n+1\n two\n*** Delete File: delete.txt\n*** End Patch";
    let bad = "*** Begin Patch\n*** Add File: b.txt\n+x\n*** Update File: edit.txt\n@@\n-nowhere\n+y\n*** End Patch";
    plan(&stage, &[("apply_patch", json!({"patch": bad})), ("apply_patch", json!({"patch": good}))]);
    run_as(&stage, "gpt-5.5").await;
    let tools = offered(&stage);
    assert!(tools.contains(&"apply_patch".into()), "{tools:?}");
    assert!(!tools.iter().any(|name| name == "Edit" || name == "Write"), "{tools:?}");
    let got = results(&stage);
    assert!(got[0].contains("Nothing was changed"), "{got:#?}");
    assert!(!stage.project.path().join("b.txt").exists());
    assert_eq!(
        (stage.read("new/a.txt"), stage.read("edit.txt")),
        ("hello\n".into(), "one\n2\n".into()),
        "{}",
        got[1]
    );
    assert_eq!(stage.read("moved.txt"), "1\ntwo\n");
    assert!(
        !stage.project.path().join("move.txt").exists() && !stage.project.path().join("delete.txt").exists()
    );

    let stage = Stage::new([]).await;
    plan(&stage, &[]);
    run_as(&stage, "deepseek-v4.1-flash").await;
    let tools = offered(&stage);
    assert!(tools.contains(&"Edit".into()) && tools.contains(&"Write".into()), "{tools:?}");
    assert!(!tools.contains(&"apply_patch".into()));
}

/// F-0550
#[tokio::test]
async fn the_web_is_searched_and_a_second_service_steps_in() {
    let hits = json!({"results": [
        {"title": "Prices", "url": "https://shop.example/prices", "description": "All prices", "content": "All prices"},
        {"title": "Spam", "url": "https://www.spam.example/x", "description": "Buy", "content": "Buy"},
    ]});
    let search = json!({"query": "shop prices", "blocked_domains": ["spam.example"]});
    let wanted = "1. Prices\nhttps://shop.example/prices\nAll prices";
    let stage = Stage::new([]).await;
    stage.model.route("/api/v1/search", Reply::json(hits.clone()));
    assert_eq!(call(&stage, &[("WebSearch", search.clone())]).await, [wanted]);

    let stage = Stage::new([]).await;
    stage.model.route("/api/v1/search", Reply::error(429, json!({"error": "slow down"})));
    stage.model.route("/tavily", Reply::json(hits));
    plan(&stage, &[("WebSearch", search)]);
    let mut command = stage.command(GO);
    command
        .env("TAVILY_API_KEY", "tvly-secret")
        .env("BLINKCODE_TAVILY_URL", format!("{}/tavily", stage.model.url()));
    let ended = stage.end(command, None).await;
    assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
    assert_eq!(results(&stage), [wanted]);
    let asked = stage.model.requests();
    let service = |path: &str| asked.iter().find(|request| request.path == path).unwrap();
    assert_eq!(service("/tavily").header("authorization"), Some("Bearer tvly-secret"));
    assert_eq!(service("/tavily").body["exclude_domains"], json!(["spam.example"]));
    assert!(service("/api/v1/search").header("authorization").unwrap().contains(KEY));
}

/// F-0315: a session with tools, an agent, a summary and a page from the web talks to the model
/// and to the page that was asked for, and to nobody else.
#[tokio::test]
async fn nothing_is_sent_that_nobody_asked_for() {
    let stage = Stage::new([]).await;
    let (proxy, asked, _) = proxy("<p>page</p>".into(), 1).await;
    let run = async |args: &[&str]| {
        let mut command = stage.command(args);
        command.env("http_proxy", &proxy).env("https_proxy", &proxy);
        let ended = stage.end(command, None).await;
        assert_eq!(ended.code, Some(0), "{}", ended.stderr);
        ended
    };
    let file = stage.write("a.txt", "one");
    let task = json!({"description": "look", "prompt": "Look around.", "subagent_type": "explore"});
    stage.model.push(Reply::tool_calls(&[
        ("c1", "Read", json!({"file_path": file})),
        ("c2", "WebFetch", json!({"url": "http://shop.example/prices"})),
        ("c3", "Task", task),
    ]));
    stage.model.answer_to("Look around.", Reply::text("Nothing here."));
    stage.model.push(Reply::text("Done."));
    let ended = run(&["-p", "go", "--permission-mode", "bypass", "--output-format", "json"]).await;
    let id = ended.result()["session_id"].as_str().unwrap().to_owned();
    stage.model.push(Reply::text("A file and a page were read."));
    run(&["-p", "/compact", "--resume", &id]).await;
    // Something that failed is where a report home would be sent.
    stage.model.push(Reply::error(400, json!({"error": {"message": "no"}})));
    let mut command = stage.command(&["-p", "again", "--resume", &id]);
    command.env("http_proxy", &proxy).env("https_proxy", &proxy);
    assert_ne!(stage.end(command, None).await.code, Some(0));
    assert_eq!(*asked.lock().unwrap(), ["http://shop.example/prices"]);
    let mut paths: Vec<String> = stage.model.requests().into_iter().map(|request| request.path).collect();
    paths.sort();
    paths.dedup();
    assert!(
        paths.iter().all(|path| path.ends_with("/chat/completions") || path.ends_with("/ai/models")),
        "{paths:?}"
    );
}

/// A command in the sandbox swaps a folder for a link that leads out, over and over. It can't get out itself, and
/// no tool may do it for it: not between the answer and the call, and not between the question and the answer.
#[cfg(unix)]
#[tokio::test]
async fn no_file_tool_follows_a_folder_that_is_swapped() {
    const TIMES: usize = 60;
    let stage = Stage::new([]).await;
    let vault = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    for name in (0..TIMES).map(|n| format!("note{n}")) {
        stage.write(&format!("place/{name}"), "fine\n");
        std::fs::write(vault.path().join(&name), "SECRET\n").unwrap();
    }
    std::fs::write(vault.path().join("secret-note"), "").unwrap();
    // In one process, because one for each step would be far too slow to be in anybody's way.
    let turn = r#"rename "place", "real"; rename "out", "place"; rename "place", "out"; rename "real", "place"; select undef, undef, undef, 0.0003;"#;
    // The rules read a command, and refuse a link that leads out. They can't read a script.
    let swap = format!(
        "perl -e 'symlink \"{}\", \"out\"; until (-e \"over\") {{ {turn} }}'",
        vault.path().display()
    );
    let seen = "until [ -L place ]; do :; done; until [ ! -L place ]; do :; done";
    let mut calls = vec![
        ("Bash", json!({"command": swap, "run_in_background": true})),
        ("Bash", json!({"command": seen})),
    ];
    for name in (0..TIMES).map(|n| format!("place/note{n}")) {
        calls.push(("Read", json!({"file_path": name})));
        calls.push(("Grep", json!({"pattern": ".", "path": "place", "output_mode": "content"})));
        calls.push(("Glob", json!({"pattern": "place/*"})));
        calls.push(("Edit", json!({"file_path": name, "old_string": "fine", "new_string": "good"})));
        calls.push(("Write", json!({"file_path": format!("{name}.new"), "content": "new"})));
    }
    calls.push(("Bash", json!({"command": "touch over"})));
    plan(&stage, &calls);
    // It hears that the command in the background has ended.
    (0..3).for_each(|_| stage.model.push(Reply::text("Done.")));
    let args = ["-p", "go", "--permission-mode", "acceptEdits", "--max-turns", "1000"];
    let ended = stage.run(&args).await;
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let got = results(&stage);
    let leaked: Vec<&String> =
        got.iter().filter(|text| text.contains("SECRET") || text.contains("secret-note")).collect();
    assert!(leaked.is_empty(), "{} of {}: {:?}", leaked.len(), got.len(), leaked[0]);
    assert!(got.iter().any(|text| text.contains("fine")), "nothing was read: {:?}", &got[..7]);
    for entry in std::fs::read_dir(vault.path()).unwrap().flatten() {
        let (name, text) = (entry.file_name(), std::fs::read_to_string(entry.path()).unwrap());
        let is_as_before =
            name == "secret-note" || (text == "SECRET\n" && !entry.path().extension().is_some());
        assert!(is_as_before, "{name:?} was written to: {text}");
    }
}

/// A project that is opened through a link asks no more than before, and neither does a temporary folder, which
/// is behind one on every Mac.
#[cfg(unix)]
#[tokio::test]
async fn a_link_that_was_always_there_asks_nothing() {
    let stage = Stage::new([]).await;
    stage.write("a.txt", "fine\n");
    let way = tempfile::tempdir().unwrap();
    let project = way.path().join("project");
    std::os::unix::fs::symlink(stage.project.path(), &project).unwrap();
    let calls = [
        ("Read", json!({"file_path": project.join("a.txt")})),
        ("Grep", json!({"pattern": "fine", "path": project})),
        ("Edit", json!({"file_path": project.join("a.txt"), "old_string": "fine", "new_string": "good"})),
        ("Write", json!({"file_path": project.join("new/b.txt"), "content": "new"})),
    ];
    plan(&stage, &calls);
    let mut command = stage.command(&["-p", "go", "--permission-mode", "acceptEdits"]);
    command.current_dir(&project);
    let ended = stage.end(command, None).await;
    let got = results(&stage);
    assert!(got[0].contains("fine") && got[1].contains("a.txt"), "{got:?} {}", ended.stderr);
    assert_eq!((stage.read("a.txt"), stage.read("new/b.txt")), ("good\n".into(), "new".into()), "{got:?}");
}

/// A rule can say yes to files outside the project too. That counts for every tool that changes files, and for each
/// file of a patch. What the settings close stays closed, whatever a rule says.
#[tokio::test]
async fn a_rule_opens_files_outside_the_project_for_changes() {
    for model in ["other", "gpt-5.5"] {
        let stage = Stage::apart().await;
        let notes = stage.home.path().canonicalize().unwrap().join("notes");
        std::fs::create_dir_all(notes.join("closed")).unwrap();
        std::fs::write(notes.join("a.txt"), "one\n").unwrap();
        std::fs::write(notes.join("b.ipynb"), notebook()).unwrap();
        stage.write("inside.txt", "one\n");
        let at = |name: &str| notes.join(name).display().to_string();
        let patch = |files: &[&str]| {
            let update = |file: &&str| format!("*** Update File: {file}\n@@\n-one\n+two\n");
            json!({"patch": format!("*** Begin Patch\n{}*** End Patch", files.iter().map(update).collect::<String>())})
        };
        let calls = if model == "other" {
            vec![
                ("Read", json!({"file_path": at("a.txt")})),
                ("Edit", json!({"file_path": at("a.txt"), "old_string": "one", "new_string": "two"})),
                ("Write", json!({"file_path": at("new/c.txt"), "content": "new"})),
                ("Read", json!({"file_path": at("b.ipynb")})),
                (
                    "NotebookEdit",
                    json!({"notebook_path": at("b.ipynb"), "cell_id": "sum", "new_source": "2 + 2"}),
                ),
                ("Write", json!({"file_path": at("closed/d.txt"), "content": "new"})),
                ("Write", json!({"file_path": at("../elsewhere.txt"), "content": "new"})),
            ]
        } else {
            vec![("apply_patch", patch(&["inside.txt", &at("a.txt")]))]
        };
        plan(&stage, &calls);
        stage.model.route("/mine/models", Reply::json(json!({"data": []})));
        let settings = json!({
            "providers": {"mine": {"baseUrl": format!("{}/mine", stage.model.url()), "protocol": "chat"}},
            "permissions": {"allow": ["Edit(~/notes/**)", "Read(~/notes/**)", "Edit(inside.txt)"]},
            "sandbox": {"unreadable": ["~/notes/closed"]},
        });
        let (settings, model) = (settings.to_string(), format!("mine:{model}"));
        let ended = stage.run(&["-p", "go", "--settings", &settings, "--model", &model]).await;
        let got = results(&stage);
        assert_eq!(ended.stdout, "Done.\n", "{}", ended.stderr);
        assert_eq!(std::fs::read_to_string(at("a.txt")).unwrap(), "two\n", "{got:#?}");
        if calls.len() == 1 {
            assert_eq!(stage.read("inside.txt"), "two\n");
            continue;
        }
        assert_eq!(std::fs::read_to_string(at("new/c.txt")).unwrap(), "new", "{got:#?}");
        assert!(std::fs::read_to_string(at("b.ipynb")).unwrap().contains("2 + 2"), "{got:#?}");
        assert!(
            !notes.join("closed/d.txt").exists() && !stage.home.path().join("elsewhere.txt").exists(),
            "{got:#?}"
        );
    }
}
