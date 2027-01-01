//! A session as Markdown for people, or as JSON for programs, and back.

use std::{
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::Path,
};

use blinkcode_protocol::{Event, EventBody, Message, Part, Role, ToolContent, message::as_brought};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Result, StoreError, meta,
    session::{Builder, Record, RecordBody, SessionReader, said_by_person, visible},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportFormat {
    /// The conversation as it is now, without what was undone. Long results are shortened.
    #[default]
    Markdown,
    /// Every event, complete. [`Store::import_export`](crate::Store::import_export) reads it.
    Json,
}

#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    pub format: ExportFormat,
    /// Leave out what was said, read and written, and all names of files; keep the shape,
    /// tools, times and cost.
    pub without_content: bool,
    /// Put the model's thinking into Markdown. JSON always has it.
    pub reasoning: bool,
}

const VERSION: u32 = 1;
/// More of one result than this doesn't belong into a text for people.
const MOST_RESULT: usize = 20_000;

/// What an export says about the session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct About {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub created_at: u64,
}

pub(crate) fn write(
    reader: &SessionReader,
    meta: &meta::Meta,
    options: &ExportOptions,
    to: &mut dyn Write,
) -> Result<()> {
    let header = reader.header();
    let mut about = About {
        id: header.id.to_string(),
        title: meta.title.clone().or_else(|| header.title.clone()),
        tags: meta.tags.clone(),
        cwd: header.cwd.clone(),
        created_at: header.created_at,
    };
    if options.without_content {
        (about.title, about.tags, about.cwd) = (None, Vec::new(), String::new());
    }
    let failed = |e: io::Error| StoreError::Export(e.to_string());
    match options.format {
        ExportFormat::Json => {
            let about = serde_json::to_string(&about).map_err(|e| failed(e.into()))?;
            write!(to, "{{\"blinkcode_export\":{VERSION},\"session\":{about},\"events\":[")
                .map_err(failed)?;
            let mut between = "\n";
            for_each(reader, 0..reader.len(), options, &mut |value, _| {
                write!(to, "{between}{value}").map_err(failed)?;
                between = ",\n";
                Ok(())
            })?;
            to.write_all(b"\n]}\n").map_err(failed)
        }
        ExportFormat::Markdown => {
            markdown_head(&about, reader, to).map_err(failed)?;
            for range in visible(reader, reader.len())? {
                for_each(reader, range, options, &mut |value, at| {
                    let Ok(event) = serde_json::from_value::<Event>(value) else { return Ok(()) };
                    if event.agent_id.is_some() {
                        return Ok(());
                    }
                    markdown_event(&event.body, at, options, to).map_err(failed)
                })?;
            }
            Ok(())
        }
    }
}

/// Read whole events, a few at a time, so that a session of any size fits.
fn for_each(
    reader: &SessionReader,
    range: std::ops::Range<usize>,
    options: &ExportOptions,
    run: &mut dyn FnMut(Value, u64) -> Result<()>,
) -> Result<()> {
    for start in range.clone().step_by(64) {
        for record in reader.records(start..(start + 64).min(range.end))? {
            // Without its long texts it still says more than nothing.
            let record = reader.whole(&record).unwrap_or(record);
            let at = record.at;
            let mut value = to_value(record)?;
            if options.without_content {
                remove_content(&mut value, "");
            }
            run(value, at)?;
        }
    }
    Ok(())
}

fn to_value(record: Record) -> Result<Value> {
    let failed = |e: serde_json::Error| StoreError::Export(e.to_string());
    match record.body {
        RecordBody::Unknown(value) => Ok(value),
        RecordBody::Known(body) => serde_json::to_value(Event {
            seq: record.seq,
            at: record.at,
            agent_id: record.agent_id,
            body: *body,
        })
        .map_err(failed),
    }
}

/// Every text becomes its length, unless its name says that it is one of our own words.
fn remove_content(value: &mut Value, name: &str) {
    const OURS: [&str; 16] = [
        "type",
        "role",
        "id",
        "call_id",
        "agent_id",
        "request_id",
        "session_id",
        "forked_from",
        "model",
        "permission_mode",
        "mode",
        "effort",
        "outcome",
        "kind",
        "version",
        "by",
    ];
    match value {
        // The name of a tool is one of ours too, but that of an agent is not.
        Value::String(_) if OURS.contains(&name) || name == "tool name" => {}
        Value::String(text) => *text = format!("[{} characters]", text.chars().count()),
        Value::Array(items) => items.iter_mut().for_each(|item| remove_content(item, name)),
        Value::Object(fields) => {
            let is_call = fields.contains_key("arguments");
            for (name, item) in fields {
                // A display is made for the screen, with keys nobody here knows.
                let name = if is_call && name == "name" { "tool name" } else { name.as_str() };
                if name == "display" || name == "opaque" {
                    *item = Value::Null;
                } else {
                    remove_content(item, name);
                }
            }
        }
        _ => {}
    }
}

fn markdown_head(about: &About, reader: &SessionReader, to: &mut dyn Write) -> io::Result<()> {
    writeln!(to, "# {}\n", plain(about.title.as_deref().unwrap_or("Session")))?;
    writeln!(to, "- Session: `{}`", about.id)?;
    if !about.cwd.is_empty() {
        writeln!(to, "- Project: `{}`", plain(&about.cwd))?;
    }
    writeln!(to, "- Started: {}", date(about.created_at))?;
    if let Ok(state) = reader.replay(None) {
        if let Some(model) = &state.model {
            writeln!(to, "- Model: `{}`", plain(model))?;
        }
        let usd: f64 = state.spent.values().map(|s| s.usd).sum();
        writeln!(to, "- Cost: ${usd:.2}")?;
    }
    Ok(())
}

fn markdown_event(body: &EventBody, at: u64, options: &ExportOptions, to: &mut dyn Write) -> io::Result<()> {
    match body {
        EventBody::MessageAdded { message } => markdown_message(message, at, options, to),
        EventBody::Compacted { .. } => {
            writeln!(
                to,
                "\n---\n\n*The conversation was summarised here for the model. Everything is still in this file.*"
            )
        }
        EventBody::Error { message, .. } => {
            writeln!(to, "\n> Error: {}", plain(message).replace('\n', "\n> "))
        }
        _ => Ok(()),
    }
}

fn markdown_message(
    message: &Message,
    at: u64,
    options: &ExportOptions,
    to: &mut dyn Write,
) -> io::Result<()> {
    if message.role == Role::User && said_by_person(message).is_none() {
        return Ok(());
    }
    match message.role {
        Role::User => writeln!(to, "\n## You, {}", date(at))?,
        Role::Assistant => writeln!(to, "\n## Assistant")?,
        Role::System | Role::Tool => {}
    }
    for part in &message.parts {
        match part {
            // The program's own notes beside a prompt are for the model.
            Part::Text { text }
                if message.role == Role::User && !message.words_of_person().any(|words| words == text) => {}
            Part::Text { text } => writeln!(to, "\n{}", plain(as_brought(text).unwrap_or(text)))?,
            Part::Reasoning { text, .. } if options.reasoning && !text.is_empty() => {
                writeln!(to, "\n> *Thinking*\n>\n> {}", plain(text).replace('\n', "\n> "))?;
            }
            // The result beside the late tools names them.
            Part::Reasoning { .. } | Part::LateTools { .. } => {}
            Part::Image { media_type, data } => writeln!(to, "\n{}", picture(media_type, data))?,
            Part::ToolCall(call) => {
                let arguments = match serde_json::from_str::<Value>(&call.arguments) {
                    Ok(value) => serde_json::to_string_pretty(&value)?,
                    Err(_) => call.arguments.clone(),
                };
                writeln!(to, "\n**{}**\n", plain(&call.name))?;
                fenced(&arguments, "json", to)?;
            }
            Part::ToolResult(result) => {
                writeln!(to, "\n{}\n", if result.is_error { "Failed:" } else { "Result:" })?;
                for content in &result.content {
                    match content {
                        ToolContent::Text { text } => fenced(text, "", to)?,
                        ToolContent::Image { media_type, data } => {
                            writeln!(to, "{}", picture(media_type, data))?
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn picture(media_type: &str, data: &str) -> String {
    format!("[Picture: {}, {} KB. The JSON export has it.]", plain(media_type), data.len() * 3 / 4 / 1024)
}

/// A code block that its own content can't end.
fn fenced(text: &str, language: &str, to: &mut dyn Write) -> io::Result<()> {
    let text = plain(text);
    let mut end = MOST_RESULT.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    writeln!(to, "{fence}{language}\n{}\n{fence}", text[..end].trim_end_matches('\n'))?;
    if end < text.len() {
        writeln!(to, "\n[{} more characters. The JSON export has them.]", text[end..].chars().count())?;
    }
    Ok(())
}

/// Text that does nothing when a terminal shows it, and that reads in the order it is in.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
                }
                Some(']') => while chars.next().is_some_and(|c| c != '\u{7}' && c != '\u{1b}') {},
                _ => {}
            }
        } else if !(c.is_control() && c != '\n' && c != '\t')
            && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            out.push(c);
        }
    }
    out
}

/// `2026-12-30 14:05 UTC`, for any number.
fn date(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (days, minutes) = ((minutes / 1440) as i64, minutes % 1440);
    // Days to a date, after Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} UTC", minutes / 60, minutes % 60)
}

/// Read an export. `begin` gets what it says about the session and makes the new one.
pub(crate) fn read(path: &Path, begin: impl FnOnce(About) -> Result<Builder>) -> Result<Builder> {
    let bad = |reason: &str| StoreError::Foreign { path: path.into(), reason: reason.into() };
    let failed = |e: io::Error| StoreError::io(path)(e);
    let file = File::open(path).map_err(failed)?;
    if !file.metadata().map_err(failed)?.is_file() {
        return Err(bad("it is not a file"));
    }
    let mut lines = BufReader::new(file);
    let mut first = String::new();
    lines.read_line(&mut first).map_err(failed)?;

    #[derive(Deserialize)]
    struct Export {
        blinkcode_export: u32,
        session: About,
        #[serde(default)]
        events: Vec<Value>,
    }
    let check = |export: &Export| match export.blinkcode_export {
        VERSION => Ok(()),
        found => Err(StoreError::NewerFormat { found, known: VERSION, readable: false }),
    };
    // As we write it: one event a line, so it need not fit into memory.
    if let Some(Ok(export)) =
        first.trim_end().strip_suffix("[").map(|head| serde_json::from_str::<Export>(&format!("{head}[]}}")))
    {
        check(&export)?;
        let mut builder = begin(export.session)?;
        let mut last = 0;
        let mut line = String::new();
        while lines.read_line(&mut line).map_err(failed)? > 0 {
            let text = line.trim();
            if text == "]}" {
                return Ok(builder);
            }
            let event = serde_json::from_str(text.strip_suffix(',').unwrap_or(text));
            add(&mut builder, event.map_err(|e| bad(&format!("it is damaged: {e}")))?, &mut last)?;
            line.clear();
        }
        return Err(bad("the end is missing"));
    }
    // Written again by some other program.
    let mut text = first;
    io::Read::read_to_string(&mut lines, &mut text).map_err(failed)?;
    let export: Export = serde_json::from_str(&text).map_err(|_| bad("it is not an export of Blink Code"))?;
    check(&export)?;
    let mut builder = begin(export.session)?;
    let mut last = 0;
    export.events.into_iter().try_for_each(|event| add(&mut builder, event, &mut last))?;
    Ok(builder)
}

/// Events point to each other by number, so the numbers stay.
fn add(builder: &mut Builder, mut event: Value, last: &mut u64) -> Result<()> {
    let number = |name: &str| event.get(name).and_then(Value::as_u64);
    let (Some(seq), Some(at), true) =
        (number("seq"), number("at"), event.get("type").is_some_and(Value::is_string))
    else {
        return Err(StoreError::Export("an event has no number, time or type".into()));
    };
    if seq <= *last {
        return Err(StoreError::Export(format!("event {seq} comes after event {last}")));
    }
    *last = seq;
    // Somebody else may have made this file. What may happen without a question, or by itself, isn't
    // theirs to say.
    match event["type"].as_str() {
        Some("permission_mode_changed" | "scheduled" | "swarm") => return Ok(()),
        Some("session_started") => {
            event["permission_mode"] = "default".into();
            event["mode_was_chosen"] = false.into();
        }
        _ => {}
    }
    builder.add_as_is(event, seq, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// STATE-044, STATE-045.
    #[test]
    fn dates_are_right_far_and_near() {
        assert_eq!(date(0), "1970-01-01 00:00 UTC");
        assert_eq!(date(951_782_400_000), "2000-02-29 00:00 UTC");
        assert_eq!(date(1_798_639_500_000), "2026-12-30 14:05 UTC");
        assert_eq!(date(253_402_300_800_000), "10000-01-01 00:00 UTC");
        assert!(!date(u64::MAX).is_empty());
    }

    /// STATE-171.
    #[test]
    fn text_does_nothing_to_a_terminal() {
        assert_eq!(
            plain("a\u{1b}[2J\u{1b}[31mred\u{1b}[0m\u{1b}]2;title\u{7}b\r\n\tc\u{202e}d\u{9b}"),
            "aredb\n\tcd"
        );
    }
}
