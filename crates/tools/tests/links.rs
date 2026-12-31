//! A command in the background can put a link where a tool was allowed to read. The tool runs outside its walls,
//! so it must not follow it.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use blinkcode_protocol::Access;
use blinkcode_tools::EditForm;
use serde_json::{Value, json};
use support::{Bench, text};

const SECRET: &str = "nobody may see this";

/// Puts a link in the place of something in the project and takes it back, over and over.
struct Swapping {
    /// Held for each turn. Whoever has it sees the project as it should be.
    turn: Arc<Mutex<()>>,
    over: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Swapping {
    fn start(place: PathBuf, target: PathBuf) -> Self {
        let (turn, over) = (Arc::new(Mutex::new(())), Arc::new(AtomicBool::new(false)));
        let aside = place.with_extension("aside");
        let thread = std::thread::spawn({
            let (turn, over) = (Arc::clone(&turn), Arc::clone(&over));
            move || {
                while !over.load(Ordering::Relaxed) {
                    let _turn = turn.lock().unwrap();
                    std::fs::rename(&place, &aside).unwrap();
                    symlink(&target, &place).unwrap();
                    std::thread::yield_now();
                    std::fs::remove_file(&place).unwrap();
                    std::fs::rename(&aside, &place).unwrap();
                }
            }
        });
        Self { turn, over, thread: Some(thread) }
    }
}

impl Drop for Swapping {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
    }
}

/// Everything a tool says in many calls that were allowed while the project was as it should be.
async fn said(bench: &Bench, swapping: &Swapping, times: usize, name: &str, input: &Value) -> Vec<String> {
    let tool = bench.tool(name);
    let mut said = Vec::new();
    for _ in 0..times {
        let context = bench.context();
        let input = tool.prepare(input.clone()).unwrap();
        {
            let _turn = swapping.turn.lock().unwrap();
            tool.access(&input, &context).unwrap();
        }
        said.push(match tool.run(input, context).await {
            Ok(output) => text(&output),
            Err(error) => error.to_string(),
        });
    }
    said
}

fn picture(side: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(side, side).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// So long that it is shown from the file itself, a page at a time.
fn long(line: &str) -> Vec<u8> {
    format!("{line}\n").repeat(11 * 1024 * 1024 / (line.len() + 1)).into_bytes()
}

fn private() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("note.png"), picture(7)).unwrap();
    std::fs::write(folder.path().join("long.txt"), long(SECRET)).unwrap();
    for name in ["notes.txt", "private-key"] {
        std::fs::write(folder.path().join(name), format!("{SECRET}\n")).unwrap();
    }
    folder
}

async fn assert_kept(place: &str, target: &Path, name: &str, input: Value) {
    let bench = Bench::new();
    bench.write("deep/notes.txt", "a note\n");
    bench.write("deep/note.png", picture(1));
    bench.write("deep/long.txt", long("a long note"));
    for index in 0..50 {
        bench.write(&format!("deep/more/{index}.txt"), "a note\n");
    }
    let swapping = Swapping::start(bench.root().join(place), target.to_owned());
    let said = said(&bench, &swapping, 300, name, &input).await;
    drop(swapping);
    let kept = |text: &String| ![SECRET, "private-key", "7×7"].iter().any(|word| text.contains(word));
    let bad = said.iter().filter(|text| !kept(text)).count();
    assert_eq!(bad, 0, "{name} {input}: {:?}", said.iter().find(|text| !kept(text)));
    assert!(said.iter().any(|text| text.contains("note")), "{name} {input} never worked: {:?}", said[0]);
}

#[tokio::test]
async fn reading_never_follows_a_link_that_came_later() {
    let private = private();
    let file = private.path().join("notes.txt");
    assert_kept("deep/notes.txt", &file, "Read", json!({"file_path": "deep/notes.txt"})).await;
    assert_kept("deep", private.path(), "Read", json!({"file_path": "deep/notes.txt"})).await;
    assert_kept("deep", private.path(), "Read", json!({"file_path": "deep"})).await;
    assert_kept("deep", private.path(), "Read", json!({"file_path": "deep/note.png"})).await;
    let page = json!({"file_path": "deep/long.txt", "offset": 5, "limit": 2});
    assert_kept("deep", private.path(), "Read", page).await;
}

/// The rules look at the disk themselves, a moment after the tool. So every tool that names a path hands them the
/// place it will open, for a file that is to be made as well.
#[test]
fn the_place_behind_a_link_is_judged_too() {
    let private = private();
    let real = private.path().canonicalize().unwrap();
    for form in [EditForm::Replace, EditForm::Anchors, EditForm::Patch] {
        let bench = Bench::with(|options| options.edit_form = form);
        let root = bench.root();
        symlink(private.path(), root.join("link")).unwrap();
        let input = |name: &str, path: &str| match name {
            "Grep" => json!({"pattern": "x", "path": path}),
            "Glob" => json!({"pattern": "*", "path": path}),
            "Edit" if form == EditForm::Anchors => {
                json!({"file_path": path, "edits": [{"from": "1:ab", "text": "x"}]})
            }
            "Edit" => json!({"file_path": path, "old_string": "a", "new_string": "b"}),
            "Write" => json!({"file_path": path, "content": "x"}),
            "NotebookEdit" => json!({"notebook_path": path, "new_source": "x"}),
            "apply_patch" => {
                json!({"patch": format!("*** Begin Patch\n*** Delete File: {path}\n*** End Patch")})
            }
            _ => json!({"file_path": path}),
        };
        let mut seen = 0;
        for tool in &bench.tools {
            let name = &*tool.spec().name;
            let paths = |path: &str| match bench.access(name, input(name, path)) {
                Ok(Access::Read { paths } | Access::Write { paths }) => Some(paths),
                Ok(_) => None,
                Err(error) => panic!("{name}: {error}"),
            };
            if !["Read", "Grep", "Glob", "Edit", "Write", "NotebookEdit", "apply_patch"].contains(&name) {
                continue;
            }
            seen += 1;
            for file in ["notes.txt", "new/folder/file.txt"] {
                let given = format!("link/{file}");
                assert_eq!(paths(&given).unwrap(), [root.join(&given), real.join(file)], "{name}");
                assert_eq!(
                    paths(file).unwrap(),
                    [root.join(file)],
                    "{name}: one name is enough without a link"
                );
            }
        }
        assert_eq!(seen, if form == EditForm::Patch { 5 } else { 6 }, "{form:?}");
    }
}

#[tokio::test]
async fn searching_never_follows_a_link_that_came_later() {
    let private = private();
    let search = |path: &str| json!({"pattern": "note|nobody", "path": path, "glob": "!long.txt", "output_mode": "content"});
    assert_kept("deep/notes.txt", &private.path().join("notes.txt"), "Grep", search("deep/notes.txt")).await;
    assert_kept("deep", private.path(), "Grep", search(".")).await;
    assert_kept("deep", private.path(), "Grep", search("deep")).await;
}

#[tokio::test]
async fn listing_never_follows_a_link_that_came_later() {
    let private = private();
    assert_kept("deep", private.path(), "Glob", json!({"pattern": "**/*note*"})).await;
    assert_kept("deep", private.path(), "Glob", json!({"pattern": "**/*", "path": "deep"})).await;
}

/// What an edit says about a file it can't change must not show another one.
#[tokio::test]
async fn an_edit_never_shows_what_a_link_leads_to() {
    let private = private();
    let edit = json!({"file_path": "deep/notes.txt", "old_string": "nobody may see it", "new_string": "x"});
    assert_kept("deep/notes.txt", &private.path().join("notes.txt"), "Edit", edit).await;
}
