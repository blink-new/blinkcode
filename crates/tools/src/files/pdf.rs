//! The text of a PDF, page by page.

use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

use blinkcode_api::{ToolError, ToolOutput};
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask,
    font::GlyphRun,
    hayro_cmap::BfString,
    hayro_syntax::{LoadPdfError, Pdf, page::Page},
    interpret_page,
};

/// Without `pages` a longer document gives its first ones and says how to go on.
const PAGES: usize = 10;
const TEXT: usize = 60_000;
const STACK: usize = 32 * 1024 * 1024;
const LONGEST: Duration = Duration::from_secs(30);

/// A file made to do harm can nest without end or never finish. It gets a thread with room
/// and a limit of time, so that it can't take the program along.
pub fn read(name: &str, bytes: Vec<u8>, pages: Option<&str>) -> Result<ToolOutput, ToolError> {
    let (done, wait) = mpsc::sync_channel(1);
    let (thread_name, pages) = (name.to_owned(), pages.map(str::to_owned));
    let work = move || {
        // Nobody listens any more once the time is up.
        let _ = done.send(read_pages(&thread_name, bytes, pages.as_deref()));
    };
    std::thread::Builder::new()
        .name("pdf".into())
        .stack_size(STACK)
        .spawn(work)
        .map_err(|error| ToolError::Failed(format!("{name}: {error}")))?;
    wait.recv_timeout(LONGEST).unwrap_or_else(|_| {
        Err(ToolError::Failed(format!("{name} is a PDF that can't be read; try `pdftotext` in Bash.")))
    })
}

fn read_pages(name: &str, bytes: Vec<u8>, pages: Option<&str>) -> Result<ToolOutput, ToolError> {
    let pdf = Pdf::new(Arc::new(bytes)).map_err(|error| {
        ToolError::Failed(match error {
            LoadPdfError::Decryption(_) => {
                format!("{name} is a PDF with a password. Save a copy without it first.")
            }
            LoadPdfError::Invalid => format!("{name} is a PDF that can't be read; it may be damaged."),
        })
    })?;
    let count = pdf.pages().len();
    let (first, last) = range(name, pages, count)?;
    let mut text = format!("{name}: PDF, {count} pages\n");
    let mut without_text = Vec::new();
    let mut shown = first - 1;
    let cache = InterpreterCache::new();
    for number in first..=last {
        let page = page_text(&pdf.pages()[number - 1], &pdf, &cache);
        if page.trim().is_empty() {
            without_text.push(number.to_string());
        } else {
            text.push_str(&format!("\n--- page {number} ---\n{page}\n"));
        }
        shown = number;
        if text.len() > TEXT {
            text.truncate(crate::tool::floor(&text, TEXT));
            text.push_str("[… cut]\n");
            break;
        }
    }
    if !without_text.is_empty() {
        text.push_str(&format!(
            "\n[no text on page {}: a scan or a drawing. `pdftoppm -r 100 -png` makes a picture that Read can show.]\n",
            without_text.join(", ")
        ));
    }
    if shown < count {
        let next = shown + 1;
        text.push_str(&format!(
            "\n[pages {first}-{shown} of {count}; go on with pages=\"{next}-{}\"]\n",
            (shown + PAGES).min(count)
        ));
    }
    Ok(ToolOutput::text(text))
}

fn range(name: &str, pages: Option<&str>, count: usize) -> Result<(usize, usize), ToolError> {
    let Some(pages) = pages.map(str::trim).filter(|pages| !pages.is_empty()) else {
        return Ok((1, count.min(PAGES)));
    };
    let (first, last) = pages.split_once('-').unwrap_or((pages, pages));
    let first = first.trim().parse::<usize>().ok().filter(|first| (1..=count).contains(first));
    let last = if last.trim().is_empty() { Some(count) } else { last.trim().parse().ok() };
    match (first, last) {
        (Some(first), Some(last)) if last >= first => Ok((first, last.min(count))),
        _ => Err(ToolError::Failed(format!(
            "`pages` must be like \"3\" or \"1-5\"; {name} has {count} pages, not \"{pages}\"."
        ))),
    }
}

fn page_text<'a>(page: &Page<'a>, pdf: &'a Pdf, cache: &InterpreterCache<'a>) -> String {
    let (width, height) = page.render_dimensions();
    let area = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
    let turned = page.initial_transform(true).as_coeffs();
    let mut context =
        Context::new(Affine::new(turned), area, cache, pdf.xref(), InterpreterSettings::default());
    let mut words = Words::default();
    interpret_page(page, &mut context, &mut words);
    words.text()
}

/// Collects where each letter stands. Everything else on the page is let go.
#[derive(Default)]
struct Words {
    letters: Vec<Letter>,
}

struct Letter {
    text: String,
    x: f64,
    y: f64,
    height: f64,
}

impl Device<'_> for Words {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let place = props.transform * glyph.transform();
            let origin = place * Point::ORIGIN;
            // A font is drawn 1000 units high.
            let height = (place * Point::new(0.0, 1000.0)).distance(origin);
            let text = match glyph.as_unicode() {
                Some(BfString::Char(letter)) => letter.to_string(),
                Some(BfString::String(text)) => text,
                None => continue,
            };
            self.letters.push(Letter { text, x: origin.x, y: origin.y, height });
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'_>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

impl Words {
    /// Letters come in the order they were written, which is the reading order of nearly
    /// every document. A jump is a space, a new line or a new paragraph.
    fn text(self) -> String {
        let mut out = String::new();
        let mut before: Option<Letter> = None;
        for letter in self.letters {
            if let Some(before) = &before {
                let height = before.height.max(letter.height).max(1.0);
                let (right, down) = (letter.x - before.x, letter.y - before.y);
                let wide = before.text.chars().count() as f64 * before.height;
                if down.abs() > 1.8 * height {
                    out.push_str("\n\n");
                } else if down.abs() > 0.5 * height || right < -height {
                    out.push('\n');
                } else if right > 1.1 * wide && !out.ends_with(' ') && letter.text != " " {
                    out.push_str(if right > 4.0 * wide { "  " } else { " " });
                }
            }
            out.push_str(&letter.text);
            before = Some(letter);
        }
        let lines: Vec<&str> = out.lines().map(str::trim_end).collect();
        lines.join("\n").trim().to_owned()
    }
}
