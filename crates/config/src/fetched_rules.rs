//! The company's rules from an address, and how long they hold without a network.
//!
//! `policy.rulesFrom` in a file of the company names the address. This crate has no network: the
//! program asks [`rules_to_fetch`], fetches, and hands the answer to [`keep_rules`]. What is kept is
//! read with every other file, so no way to load the settings gets around it.

use std::{collections::BTreeMap, io, path::PathBuf, time::Duration};

use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};

use crate::{
    Level, Origin, Paths, PolicyError, Severity,
    check::Check,
    config::company_texts,
    files::{self, Unread},
    jsonc,
};

/// Its name in the data folder.
pub(crate) const FILE: &str = "company-rules.json";
/// Younger rules aren't fetched again.
pub const FRESH: Duration = Duration::from_secs(60 * 60);
/// So long nobody tries again when it failed, as long as there are rules to work with.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// Without `policy.offlineHours`: a weekend.
const USUAL_HOURS: u64 = 72;
/// Clocks are corrected by a little all the time.
const CORRECTION: Duration = Duration::from_secs(10 * 60);
pub const LARGEST_RULES: usize = 1 << 20;

/// All that is kept, by address.
type Book = BTreeMap<String, Kept>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// Empty when they never came.
    #[serde(default)]
    content: String,
    #[serde(default)]
    etag: Option<String>,
    /// Milliseconds since 1970, as all times here.
    #[serde(default)]
    fetched_at: i64,
    /// The latest time this computer ever showed. An earlier one is a clock that was set back.
    #[serde(default)]
    seen_at: i64,
    #[serde(default)]
    failed: Option<Failed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Failed {
    at: i64,
    why: String,
}

/// An address to ask now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesToFetch {
    pub url: String,
    /// For `If-None-Match`.
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulesAnswer {
    /// Nothing changed there.
    Same,
    New {
        content: String,
        etag: Option<String>,
    },
    /// Why nothing came, in words for the person.
    Failed(String),
}

/// The addresses that have to be asked before the settings are read: none while the rules are
/// fresh. `None` when no company names one, and then only its files were looked at.
pub fn rules_to_fetch(paths: &Paths) -> Option<Vec<RulesToFetch>> {
    // A mistake in the company's files is told when the settings are read.
    let texts = company_texts(paths).map(|found| found.texts).unwrap_or_default();
    let addresses: Vec<String> = texts
        .iter()
        .filter_map(|(_, text, _)| {
            let root = jsonc::parse(text).root?;
            let url = root.at(&["policy", "rulesFrom"])?.to_value().as_str()?.to_owned();
            is_safe(&url).then_some(url)
        })
        .collect();
    if addresses.is_empty() {
        return None;
    }
    let now = now();
    let mut due = Vec::new();
    let done = change(paths, |book| {
        for url in addresses {
            let kept = book.entry(url.clone()).or_default();
            // Not at every start, or each would write a file.
            if now > kept.seen_at + 60_000 {
                kept.seen_at = now;
            }
            let has_failed_now = kept.failed.as_ref().is_some_and(|failed| is_within(now, failed.at, AGAIN));
            if !is_within(now, kept.fetched_at, FRESH) && (kept.content.is_empty() || !has_failed_now) {
                due.push(RulesToFetch { url, etag: kept.etag.clone() });
            }
        }
    });
    Some(if done.is_err() { Vec::new() } else { due })
}

/// Keeps what an address answered. Rules that can't be followed don't take the place of those that
/// can: a hotel's sign-in page answers too.
pub fn keep_rules(paths: &Paths, url: &str, answer: RulesAnswer) -> io::Result<()> {
    let now = now();
    let answer = match answer {
        RulesAnswer::New { content, etag } => match mistake_in(&content) {
            None => RulesAnswer::New { content, etag },
            Some(why) => RulesAnswer::Failed(format!("what came are no rules: {why}")),
        },
        answer => answer,
    };
    change(paths, |book| {
        let kept = book.entry(url.to_owned()).or_default();
        match answer {
            RulesAnswer::Same if kept.content.is_empty() => {
                kept.failed = Some(Failed { at: now, why: "it answered without rules".into() });
            }
            RulesAnswer::Same => {
                (kept.fetched_at, kept.seen_at, kept.failed) = (now, now, None);
            }
            RulesAnswer::New { content, etag } => {
                *kept = Kept { content, etag, fetched_at: now, seen_at: now, failed: None };
            }
            RulesAnswer::Failed(why) => kept.failed = Some(Failed { at: now, why }),
        }
    })
}

/// Rules that hold now, and what the person should know about them.
#[derive(Debug)]
pub(crate) struct Held {
    pub content: String,
    pub notice: Option<String>,
}

/// The rules of an address, unless they are too old or never came.
pub(crate) fn held(paths: &Paths, url: &str, offline_hours: Option<u64>) -> Result<Held, PolicyError> {
    let refuse = |message: String| PolicyError { file: PathBuf::from(shown(url)), message };
    if !is_safe(url) {
        return Err(refuse("`policy.rulesFrom` has to be an address with https".into()));
    }
    let book = read(paths).map_err(|error| refuse(error.to_string()))?;
    let kept = book.get(url).cloned().unwrap_or_default();
    let why = kept.failed.as_ref().map(|failed| format!(" ({})", failed.why)).unwrap_or_default();
    if kept.content.is_empty() {
        return Err(refuse(format!("the rules couldn't be fetched{why}")));
    }
    let now = now();
    if now + millis(CORRECTION) < kept.seen_at {
        return Err(refuse(format!(
            "the clock of this computer is behind the time it showed before, {}, so nobody can tell how old the rules are. Set the clock, or connect to the network",
            clock(kept.seen_at)
        )));
    }
    let hours = offline_hours.unwrap_or(USUAL_HOURS);
    let end =
        kept.fetched_at.saturating_add(i64::try_from(hours).unwrap_or(i64::MAX).saturating_mul(3_600_000));
    if now >= end {
        return Err(refuse(format!(
            "the rules couldn't be fetched since {}{why}, and without that they hold {hours} hours",
            clock(kept.fetched_at)
        )));
    }
    let is_old = !is_within(now, kept.fetched_at, FRESH);
    let notice = is_old.then(|| {
        format!(
            "Your company's rules can't be fetched now{why}. You can work with those of {} until {}.",
            clock(kept.fetched_at),
            clock(end)
        )
    });
    Ok(Held { content: kept.content, notice })
}

/// The address without what may be a key in it.
pub(crate) fn shown(url: &str) -> String {
    let clean = url.split(['?', '#']).next().unwrap_or_default();
    match clean.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_once('/').map_or((rest, None), |(host, path)| (host, Some(path)));
            let host = host.rsplit('@').next().unwrap_or(host);
            format!("{scheme}://{host}{}", path.map(|path| format!("/{path}")).unwrap_or_default())
        }
        None => clean.to_owned(),
    }
}

/// Nobody on the way may change rules. Only on this computer itself is there no way.
fn is_safe(url: &str) -> bool {
    if url.chars().any(|letter| letter.is_whitespace() || letter.is_control() || letter == '\\') {
        return false;
    }
    if let Some(rest) = url.strip_prefix("https://") {
        return !rest.is_empty() && !rest.starts_with('/');
    }
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let port = host.strip_prefix("127.0.0.1").or_else(|| host.strip_prefix("[::1]"));
    port.is_some_and(|port| {
        port.is_empty()
            || port.strip_prefix(':').is_some_and(|port| port.chars().all(|digit| digit.is_ascii_digit()))
    })
}

fn mistake_in(content: &str) -> Option<String> {
    let parsed = jsonc::parse(content);
    if let Some(fault) = parsed.faults.first().or(parsed.doubles.first()) {
        return Some(format!("line {}: {}", fault.line, fault.message.trim_end_matches('.')));
    }
    let Some(root) = parsed.root else { return Some("it is empty".into()) };
    let mut check = Check::new(Origin { level: Level::Company, ..Origin::default() }, None);
    check.settings(root);
    let problem = check.problems.into_iter().find(|problem| problem.severity == Severity::Unsafe)?;
    Some(format!("line {}: {}", problem.origin.line, problem.message.trim_end_matches('.')))
}

fn read(paths: &Paths) -> io::Result<Book> {
    let file = paths.data.join(FILE);
    match files::read(&file, 16 << 20) {
        Ok(content) => serde_json::from_slice(&content.bytes)
            .map_err(|error| io::Error::other(format!("{} is damaged: {error}", file.display()))),
        Err(Unread::Missing) => Ok(Book::new()),
        Err(Unread::Unusable(why)) => Err(io::Error::other(format!("{}: {why}", file.display()))),
    }
}

fn change(paths: &Paths, work: impl FnOnce(&mut Book)) -> io::Result<()> {
    let file = paths.data.join(FILE);
    files::locked(&paths.data, &file, || {
        // Damaged rules are fetched again. Until then nothing starts, which is the careful side.
        let old = read(paths).unwrap_or_default();
        let mut new = old.clone();
        work(&mut new);
        if new == old { Ok(()) } else { files::write(&file, serde_json::to_string(&new)?.as_bytes()) }
    })
}

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

fn millis(time: Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

/// Whether `then` is at most this long ago. A time to come is not.
fn is_within(now: i64, then: i64, time: Duration) -> bool {
    (0..=millis(time)).contains(&(now - then))
}

fn clock(at: i64) -> String {
    let time = Timestamp::from_millisecond(at).unwrap_or_default().to_zoned_datetime(TimeZone::system());
    time.strftime("%A, %-d %B, %H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_safe_address_brings_rules() {
        for good in ["https://acme.example/rules.json", "http://127.0.0.1:8080/r", "http://[::1]/r"] {
            assert!(is_safe(good), "{good}");
        }
        for bad in [
            "http://acme.example/rules.json",
            "http://127.0.0.1.evil.example/r",
            "http://127.0.0.1:80@evil.example/r",
            "http://localhost.evil.example",
            "https://",
            "https:///x",
            "file:///etc/rules",
            "https://a b",
            "",
        ] {
            assert!(!is_safe(bad), "{bad}");
        }
    }

    #[test]
    fn an_address_is_shown_without_its_key() {
        assert_eq!(shown("https://me:secret@acme.example/r.json?token=abc#x"), "https://acme.example/r.json");
        assert_eq!(shown("https://acme.example"), "https://acme.example");
    }
}
