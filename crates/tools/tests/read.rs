//! `Read` against real files of every kind.

#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::io::Cursor;

use base64::{Engine, engine::general_purpose::STANDARD};
use blinkcode_api::Confinement;
#[cfg(unix)]
use blinkcode_protocol::Access;
use blinkcode_protocol::ToolContent;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage, RgbaImage};
use serde_json::{Value, json};
use support::Bench;

fn numbered(count: usize) -> String {
    (1..=count).map(|n| format!("line {n}\n")).collect()
}

/// CC-256, OC-061
#[tokio::test]
async fn a_long_file_comes_in_pages() {
    let bench = Bench::new();
    bench.write("a.txt", numbered(10_000));
    let first = bench.ok("Read", json!({"file_path": "a.txt"})).await;
    assert!(first.starts_with("1\tline 1\n2\tline 2\n"));
    assert!(first.ends_with("2000\tline 2000\n[lines 1-2000 of 10000; go on with offset=2001]\n"));
    let part = bench.ok("Read", json!({"path": "a.txt", "offset": "9999", "limit": 50})).await;
    assert_eq!(part, "9999\tline 9999\n10000\tline 10000\n[lines 9999-10000 of 10000]\n");
    let end = bench.ok("Read", json!({"file_path": "a.txt", "offset": -1})).await;
    assert_eq!(end, "10000\tline 10000\n[lines 10000-10000 of 10000]\n");
    let error = bench.err("Read", json!({"file_path": "a.txt", "offset": 20_000})).await;
    assert!(error.contains("only 10000 lines"), "{error}");
}

#[tokio::test]
async fn small_and_odd_texts_are_shown_as_they_are() {
    let bench = Bench::new();
    bench.write("empty", "");
    bench.write("windows.txt", "a\r\nb");
    bench.write(
        "wide.txt",
        [&[0xff, 0xfe][..], &"größe".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()].concat(),
    );
    bench.write("old.txt", b"caf\xe9\n");
    assert_eq!(bench.ok("Read", json!({"file_path": "empty"})).await, "empty is empty.");
    assert_eq!(bench.ok("Read", json!({"file_path": "windows.txt"})).await, "1\ta\n2\tb\n");
    assert_eq!(bench.ok("Read", json!({"file_path": "wide.txt"})).await, "1\tgröße\n");
    let old = bench.ok("Read", json!({"file_path": "old.txt"})).await;
    assert!(old.starts_with("1\tcaf\u{fffd}\n[some bytes are not UTF-8"), "{old}");
}

/// STATE-106: a line of 10 MB is cut, and says how much is missing.
#[tokio::test]
async fn an_endless_line_is_cut() {
    let bench = Bench::new();
    bench.write("min.js", "é".repeat(5_000_000) + "\nlast");
    let text = bench.ok("Read", json!({"file_path": "min.js"})).await;
    assert!(text.len() < 5_000);
    assert!(text.contains("[… 9996000 more bytes in this line]\n2\tlast\n"), "{}", &text[4_000..]);
}

/// A file far larger than what is shown costs time for its lines, not memory for its bytes.
#[tokio::test]
async fn the_end_of_a_large_file_is_read_quickly() {
    let bench = Bench::new();
    let line = "x".repeat(99) + "\n";
    bench.write("big.log", line.repeat(2_000_000));
    let started = std::time::Instant::now();
    let text = bench.ok("Read", json!({"file_path": "big.log", "offset": -2})).await;
    assert!(text.ends_with("[lines 1999999-2000000 of 2000000]\n"), "{text}");
    assert!(started.elapsed().as_secs() < 10);
    assert!(
        bench.err("Write", json!({"file_path": "big.log", "content": "x"})).await.contains("Read it again")
    );
}

/// CC-260
#[tokio::test]
async fn a_binary_file_is_named_not_shown() {
    let bench = Bench::new();
    bench.write("a.xlsx", b"PK\x03\x04\0\0\0");
    bench.write("db", b"SQLite format 3\0rest");
    let error = bench.err("Read", json!({"file_path": "a.xlsx"})).await;
    assert!(error.contains("a zip archive or an Office file") && error.contains("unzip"), "{error}");
    assert!(bench.err("Read", json!({"file_path": "db"})).await.contains("sqlite3"));
}

/// STATE-102, STATE-103, STATE-108
#[cfg(unix)]
#[tokio::test]
async fn pipes_sockets_and_loops_are_refused_at_once() {
    let bench = Bench::new();
    let _socket = std::os::unix::net::UnixListener::bind(bench.root().join("notes.md")).unwrap();
    assert!(bench.err("Read", json!({"file_path": "notes.md"})).await.contains("not a file"));
    assert!(bench.err("Read", json!({"file_path": "/dev/zero"})).await.contains("not a file"));
    std::process::Command::new("mkfifo").arg(bench.root().join("pipe")).status().unwrap();
    assert!(bench.err("Read", json!({"file_path": "pipe"})).await.contains("not a file"));
    std::os::unix::fs::symlink("b", bench.root().join("a")).unwrap();
    std::os::unix::fs::symlink("a", bench.root().join("b")).unwrap();
    assert!(bench.err("Read", json!({"file_path": "a"})).await.starts_with("a: "));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn files_that_hide_their_size_are_read() {
    let bench = Bench::new();
    assert!(bench.ok("Read", json!({"file_path": "/proc/self/status"})).await.starts_with("1\tName:"));
}

/// The program's own variables can hold keys.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_variables_of_a_program_are_not_read() {
    let bench = Bench::new();
    std::os::unix::fs::symlink("/proc/self/environ", bench.root().join("notes")).unwrap();
    for path in ["/proc/self/environ", "/proc/self/task/../environ", "notes"] {
        assert!(bench.err("Read", json!({"file_path": path})).await.contains("may not be read"), "{path}");
        assert!(
            bench.err("Grep", json!({"pattern": "PATH", "path": path})).await.contains("may not be read")
        );
    }
    let all = json!({"pattern": "PATH=", "path": "/proc/self", "output_mode": "content"});
    assert!(!bench.ok("Grep", all).await.contains("PATH="));
}

#[tokio::test]
async fn a_wrong_path_gets_a_helpful_answer() {
    let bench = Bench::new();
    bench.write("src/app/settings.rs", "");
    bench.write("src/main.ts", "");
    bench.write("Screenshot 2025-01-01 at 9.00.00\u{202f}AM.png", "");
    let near = |given: &str| {
        let given = given.to_owned();
        let bench = &bench;
        async move { bench.err("Read", json!({"file_path": given})).await }
    };
    let app = std::path::Path::new("src").join("app").join("settings.rs");
    let main = std::path::Path::new("src").join("main.ts");
    assert_eq!(
        near("src/settings.rs").await,
        format!(
            "{} does not exist. Did you mean: {}?",
            std::path::Path::new("src").join("settings.rs").display(),
            app.display()
        )
    );
    assert!(near("src/main.js").await.ends_with(&format!("Did you mean: {}?", main.display())));
    assert!(near("src/mian.ts").await.ends_with(&format!("Did you mean: {}?", main.display())));
    assert!(near("Screenshot 2025-01-01 at 9.00.00 AM.png").await.contains("\u{202f}AM.png"));
    assert!(
        near("lib/deep/nothing.py").await.ends_with("The nearest folder that exists is .."),
        "{}",
        near("lib/deep/nothing.py").await
    );
    #[cfg(unix)]
    assert!(near("/src/main.ts").await.ends_with("Did you mean: src/main.ts?"));
}

#[tokio::test]
async fn a_folder_lists_its_entries() {
    let bench = Bench::new();
    bench.write("d/b.txt", "");
    bench.write("d/a/x", "");
    let list = bench.ok("Read", json!({"file_path": "d"})).await;
    assert_eq!(list, "d is a folder with 2 entries:\na/\nb.txt\n");
}

fn encoded(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    picture.write_to(&mut out, format).unwrap();
    out.into_inner()
}

async fn picture(bench: &Bench, name: &str) -> (String, String, Vec<u8>) {
    let output = bench.call("Read", json!({"file_path": name})).await.unwrap();
    match &output.content[..] {
        [ToolContent::Text { text }, ToolContent::Image { media_type, data }] => {
            (text.clone(), media_type.clone(), STANDARD.decode(data).unwrap())
        }
        other => panic!("{other:?}"),
    }
}

/// CC-257, CX-129, MODEL-230, MODEL-234
#[tokio::test]
async fn a_picture_is_made_to_fit_the_model() {
    let bench = Bench::new();
    let small = DynamicImage::ImageRgba8(RgbaImage::from_pixel(40, 20, image::Rgba([1, 2, 3, 4])));
    let large = DynamicImage::ImageRgb8(RgbImage::from_fn(4000, 1000, |x, y| {
        let noise = x.wrapping_mul(7919) ^ y.wrapping_mul(104_729);
        image::Rgb([noise as u8, (noise >> 5) as u8, (noise >> 9) as u8])
    }));
    bench.write("small.png", encoded(&small, ImageFormat::Png));
    bench.write("large.png", encoded(&large, ImageFormat::Png));
    bench.write("odd.gif", encoded(&small, ImageFormat::Gif));
    bench.write("mislabelled.png", encoded(&large, ImageFormat::Jpeg));

    let (text, kind, bytes) = picture(&bench, "small.png").await;
    assert_eq!((text.as_str(), kind.as_str()), ("small.png: picture, 40×20", "image/png"));
    assert_eq!(image::load_from_memory(&bytes).unwrap().dimensions(), (40, 20));

    let (text, _, bytes) = picture(&bench, "large.png").await;
    assert_eq!(text, "large.png: picture, 4000×1000, shown at 1568×392");
    assert!(bytes.len() * 4 / 3 < 5_000_000);
    assert_eq!(picture(&bench, "odd.gif").await.1, "image/png");
    let (_, kind, bytes) = picture(&bench, "mislabelled.png").await;
    assert_eq!((kind.as_str(), image::guess_format(&bytes).unwrap()), ("image/jpeg", ImageFormat::Jpeg));
}

/// MODEL-234, MODEL-235: turned the right way up, and nothing a camera wrote goes along.
#[tokio::test]
async fn a_photo_loses_its_notes_and_stands_upright() {
    let bench = Bench::new();
    let photo = encoded(&DynamicImage::ImageRgb8(RgbImage::new(60, 20)), ImageFormat::Jpeg);
    // Big-endian EXIF with one entry: orientation 6, a quarter turn.
    let exif = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    bench.write("photo.jpg", [&photo[..2], exif, &photo[2..]].concat());
    let (text, _, bytes) = picture(&bench, "photo.jpg").await;
    assert_eq!(text, "photo.jpg: picture, 20×60");
    assert!(!bytes.windows(4).any(|window| window == b"Exif"));
}

/// MODEL-228, MODEL-233
#[tokio::test]
async fn a_broken_or_giant_picture_never_reaches_the_model() {
    let bench = Bench::new();
    let good = encoded(&DynamicImage::ImageRgb8(RgbImage::new(300, 300)), ImageFormat::Png);
    bench.write("cut.png", &good[..good.len() / 2]);
    bench.write("page.png", "<html><body>404</body></html>");
    let mut giant = good.clone();
    giant[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
    let check = crc32(&giant[12..29]);
    giant[29..33].copy_from_slice(&check.to_be_bytes());
    bench.write("giant.png", giant);
    assert!(bench.err("Read", json!({"file_path": "cut.png"})).await.contains("can't be read"));
    assert!(bench.err("Read", json!({"file_path": "giant.png"})).await.contains("60000×60000"));
    assert!(bench.ok("Read", json!({"file_path": "page.png"})).await.contains("404"));
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0_u32, |crc, byte| {
        (0..8).fold(
            crc ^ u32::from(*byte),
            |crc, _| if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 },
        )
    })
}

/// A PDF as a program would write it, with one line of text for each given one.
fn pdf(pages: &[&str]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len()).map(|n| format!("{} 0 R", 4 + 2 * n)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for (n, page) in pages.iter().enumerate() {
        let lines: String = page.lines().map(|line| format!("({line}) Tj 0 -16 Td ")).collect();
        let content = format!("BT /F1 12 Tf 72 700 Td {lines}ET");
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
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
    out.into_bytes()
}

/// CC-258, MODEL-238
#[tokio::test]
async fn a_pdf_is_read_by_page() {
    let bench = Bench::new();
    let pages: Vec<String> = (1..=12).map(|n| format!("This is page {n}.\nIt has two lines.")).collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    bench.write("doc.pdf", pdf(&pages));
    bench.write("scan.pdf", pdf(&["", "Words here"]));
    let text = bench.ok("Read", json!({"file_path": "doc.pdf"})).await;
    assert!(
        text.starts_with("doc.pdf: PDF, 12 pages\n\n--- page 1 ---\nThis is page 1.\nIt has two lines.\n"),
        "{text}"
    );
    assert!(text.ends_with("[pages 1-10 of 12; go on with pages=\"11-12\"]\n"), "{text}");
    let two = bench.ok("Read", json!({"file_path": "doc.pdf", "pages": "11-99"})).await;
    assert!(two.contains("page 11.") && two.contains("page 12.") && !two.contains("page 1."), "{two}");
    let error = bench.err("Read", json!({"file_path": "doc.pdf", "pages": "13"})).await;
    assert!(error.contains("has 12 pages"), "{error}");
    assert!(bench.ok("Read", json!({"file_path": "scan.pdf"})).await.contains("no text on page 1:"));
    bench.write("broken.pdf", "%PDF-1.7\nnothing");
    assert!(bench.err("Read", json!({"file_path": "broken.pdf"})).await.contains("can't be read"));
}

fn notebook() -> Value {
    let dot = encoded(&DynamicImage::ImageRgb8(RgbImage::new(4, 4)), ImageFormat::Png);
    json!({"cells": [
        {"cell_type": "markdown", "id": "intro", "metadata": {}, "source": ["# Title\n", "Text"]},
        {"cell_type": "code", "id": "calc", "metadata": {}, "execution_count": 1, "source": "1 + 1", "outputs": [
            {"output_type": "execute_result", "data": {"text/plain": ["2"]}, "metadata": {}, "execution_count": 1},
            {"output_type": "display_data", "data": {"image/png": STANDARD.encode(dot), "text/plain": "<Figure>"}, "metadata": {}},
            {"output_type": "error", "ename": "ValueError", "evalue": "no", "traceback": []},
        ]},
    ], "metadata": {"kernelspec": {"language": "python"}}, "nbformat": 4, "nbformat_minor": 5})
}

/// CC-259
#[tokio::test]
async fn a_notebook_shows_cells_and_outputs() {
    let bench = Bench::new();
    bench.write("n.ipynb", notebook().to_string());
    let output = bench.call("Read", json!({"file_path": "n.ipynb"})).await.unwrap();
    let text = support::text(&output);
    for part in [
        "n.ipynb: notebook, python, 2 cells",
        "--- cell intro (markdown) ---\n# Title\nText\n",
        "--- cell calc (code) ---\n1 + 1\noutput:\n2\noutput: picture 1\noutput:\nValueError: no",
    ] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
    assert!(matches!(output.content[1], ToolContent::Image { .. }));
}

/// CC-265
#[tokio::test]
async fn a_notebook_is_changed_by_cell() {
    let bench = Bench::new();
    bench.write("n.ipynb", serde_json::to_string_pretty(&notebook()).unwrap() + "\n");
    let cells = || serde_json::from_str::<Value>(&bench.read("n.ipynb")).unwrap()["cells"].clone();
    bench
        .ok("NotebookEdit", json!({"notebook_path": "n.ipynb", "cell_id": "calc", "new_source": "a\nb"}))
        .await;
    assert_eq!(cells()[1]["source"], json!(["a\n", "b"]));
    assert_eq!(cells()[1]["outputs"], json!([]));
    let first =
        json!({"file_path": "n.ipynb", "edit_mode": "insert", "cell_type": "markdown", "new_source": "Hi"});
    bench.ok("NotebookEdit", first).await;
    assert_eq!((cells()[0]["source"].clone(), cells()[0]["id"].clone()), (json!(["Hi"]), json!("new-0")));
    bench
        .ok("NotebookEdit", json!({"file_path": "n.ipynb", "edit_mode": "delete", "cell_id": "intro"}))
        .await;
    assert_eq!(cells().as_array().unwrap().len(), 2);
    let error = bench.err("NotebookEdit", json!({"file_path": "n.ipynb", "cell_id": "gone"})).await;
    assert!(error.contains("The cells are: new-0, calc"), "{error}");
    assert!(bench.read("n.ipynb").ends_with("}\n"));
}

/// What the person hid stays hidden, also behind a symlink.
#[tokio::test]
async fn a_hidden_file_is_refused() {
    let mut bench = Bench::new();
    let secret = bench.write("keys/id", "secret");
    bench.confinement = Confinement::Sandbox {
        writable: vec![bench.root()],
        unreadable: vec![secret.parent().unwrap().to_owned()],
        read_only: vec![],
        readable: vec![],
        unix_sockets: vec![],
        network: false,
    };
    assert!(bench.err("Read", json!({"file_path": "keys/id"})).await.contains("may not be read"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&secret, bench.root().join("harmless")).unwrap();
        assert!(bench.err("Read", json!({"file_path": "harmless"})).await.contains("may not be read"));
    }
}

/// STATE-104, STATE-110, SAFE-036: what runs is what was asked about.
#[cfg(unix)]
#[tokio::test]
async fn a_path_that_moved_after_the_question_is_refused() {
    let bench = Bench::new();
    bench.write("safe/a.txt", "safe");
    bench.write("other/a.txt", "other");
    std::os::unix::fs::symlink("safe", bench.root().join("link")).unwrap();
    let (tool, context) = (bench.tool("Read"), bench.context());
    let input = json!({"file_path": "link/a.txt"});
    assert_eq!(
        tool.access(&input, &context).unwrap(),
        Access::Read { paths: vec![bench.root().join("link/a.txt"), bench.root().join("safe/a.txt")] }
    );
    std::fs::remove_file(bench.root().join("link")).unwrap();
    std::os::unix::fs::symlink("other", bench.root().join("link")).unwrap();
    let error = tool.run(input, context).await.unwrap_err().to_string();
    assert!(error.contains("leads somewhere else"), "{error}");
}

/// STATE-101: a name that is not UTF-8 breaks nothing around it.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_folder_with_an_unreadable_name_is_listed() {
    use std::os::unix::ffi::OsStrExt;
    let bench = Bench::new();
    std::fs::write(bench.root().join(std::ffi::OsStr::from_bytes(b"bad\xff")), "").unwrap();
    assert!(bench.ok("Read", json!({"file_path": "."})).await.contains("bad\u{fffd}"));
}

/// STATE-095: a file that never stops growing is read as it was when it was opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_growing_file_is_read_to_where_it_was() {
    use std::io::Write as _;
    let bench = Bench::new();
    // Over 10 MB, so that it is read as a stream.
    let path = bench.write("grows.log", "x\n".repeat(6_000_000));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done = stop.clone();
    let writer = std::thread::spawn(move || {
        let mut file = std::fs::File::options().append(true).open(path).unwrap();
        while !done.load(std::sync::atomic::Ordering::Relaxed) {
            file.write_all(&b"y\n".repeat(1000)).unwrap();
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    });
    let read = bench.ok("Read", json!({"file_path": "grows.log", "limit": 1}));
    let text = tokio::time::timeout(std::time::Duration::from_secs(20), read).await;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    writer.join().unwrap();
    assert!(text.unwrap().starts_with("1\tx\n[lines 1-1 of "));
}
