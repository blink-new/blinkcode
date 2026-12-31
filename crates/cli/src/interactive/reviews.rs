//! What `/review` can look at, and about what that costs: the list behind the command.

use std::path::Path;

use blinkcode_models::Prices;
use blinkcode_protocol::Usage;
use blinkcode_tui::Choice;

use super::folder::ago;
use crate::session::reviews::{Subject, base, commits, subject};

/// What a reviewer does, in the middle of 30 that were measured on changes of about 4,000 tokens:
/// so many requests, each with so much more to read, and so much written in all. Half of them cost
/// between 7 and 14 tenths of what comes of this.
const CALLS: u64 = 6;
const GROWS: u64 = 3_000;
const WRITES: u64 = 16_000;
/// Our own words and tools, which every reviewer reads first.
const OURS: u64 = 2_500;
/// Less than this is not worth a word.
const A_CENT: f64 = 0.01;

/// The rows for what stands behind `/review` so far. A row that ends with a space opens the next list.
pub fn list(folder: &Path, query: &str, is_trusted: bool, prices: Option<&Prices>) -> Vec<Choice> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    // Without one there is no list, and the command still works as it is typed.
    runtime.map(|runtime| runtime.block_on(rows(folder, query, is_trusted, prices))).unwrap_or_default()
}

/// What the plain screen says before a review starts, because it has no list to choose from.
pub async fn announce(
    folder: &Path,
    line: &str,
    is_trusted: bool,
    prices: Option<&Prices>,
) -> Option<String> {
    let asked =
        line.trim().strip_prefix("/review").filter(|rest| !rest.starts_with(|c: char| !c.is_whitespace()))?;
    let asked = if asked.trim().is_empty() { "--uncommitted" } else { asked.trim() };
    let subject = subject(folder, asked, is_trusted).await.ok()?;
    let about = [size(&subject), price(&subject, prices)].into_iter().filter(|part| !part.is_empty());
    let about = about.collect::<Vec<_>>().join(", ");
    let about = if about.is_empty() { about } else { format!(" ({about})") };
    Some(format!("A reviewer looks at this: {}{about}. /stop stops it", subject.name))
}

async fn rows(folder: &Path, query: &str, is_trusted: bool, prices: Option<&Prices>) -> Vec<Choice> {
    let row = |subject: Subject, also: &str| Choice {
        detail: [&*size(&subject), &*price(&subject, prices), also]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("   "),
        value: subject.asked,
        label: Some(subject.name),
        is_blind: false,
    };
    let query = query.trim_start();
    if let Some(words) = query.strip_prefix("--commit") {
        let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
        let found = commits(folder, words).await.into_iter();
        return found.map(|(subject, at)| row(subject, &ago(now.saturating_sub(at * 1_000)))).collect();
    }
    if !query.is_empty() {
        return subject(folder, query.trim_end(), is_trusted)
            .await
            .map(|found| row(found, ""))
            .into_iter()
            .collect();
    }
    let mut rows = Vec::new();
    match subject(folder, "--uncommitted", is_trusted).await {
        Ok(found) => rows.push(row(found, "")),
        // Why there is nothing is worth a row: somebody looks for exactly this.
        Err(why) => rows.push(Choice {
            value: "--uncommitted".into(),
            label: Some("What isn't committed".into()),
            detail: why.trim_start_matches("There is nothing to review: ").to_owned(),
            is_blind: false,
        }),
    }
    if let Some(base) = base(folder).await
        && let Ok(found) = subject(folder, &format!("--base {base}"), is_trusted).await
    {
        // It can be the wrong one, and nobody should pay for that.
        rows.push(row(found, "or another: /review and its name"));
    }
    rows.push(Choice {
        value: "--commit ".into(),
        label: Some("One commit".into()),
        detail: "Choose it from a list".into(),
        is_blind: false,
    });
    rows
}

/// `3 files, +40 −12`
fn size(subject: &Subject) -> String {
    match subject.files {
        0 => String::new(),
        files => {
            let s = if files == 1 { "" } else { "s" };
            format!("{files} file{s}, +{} −{}", subject.added, subject.removed)
        }
    }
}

/// `about $0.02`, when it is more than a cent.
fn price(subject: &Subject, prices: Option<&Prices>) -> String {
    let costs = subject.tokens.zip(prices).map(|(tokens, prices)| costs(prices, tokens));
    costs.filter(|usd| *usd > A_CENT).map_or_else(String::new, |usd| format!("about ${usd:.2}"))
}

fn costs(prices: &Prices, change: u64) -> f64 {
    let call = |n: u64| {
        let read = |n: u64| OURS + change + n * GROWS;
        let cache_read = if n == 0 { 0 } else { read(n - 1) };
        let usage = Usage { input: read(n), cache_read, output: WRITES / CALLS, ..Usage::default() };
        prices.cost(&usage).usd
    };
    (0..CALLS).map(call).sum()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use blinkcode_models::Rates;

    use super::*;

    /// The 30 measured ones cost $0.021 in the middle, and half of them between $0.016 and $0.031.
    #[test]
    fn the_price_is_about_what_was_measured() {
        let rates = Rates { input: 0.25, output: 1.0, cache_read: Some(0.005), cache_write: None };
        let prices = Prices { base: rates, tiers: Vec::new() };
        let usd = costs(&prices, 4_300);
        assert!((0.016..0.031).contains(&usd), "{usd}");
        let of = |tokens| Subject {
            asked: String::new(),
            name: String::new(),
            files: 1,
            added: 2,
            removed: 0,
            tokens,
        };
        assert_eq!(price(&of(Some(4_300)), Some(&prices)), "about $0.02");
        assert_eq!(size(&of(None)), "1 file, +2 −0");
        let free = Prices::default();
        assert_eq!(price(&of(Some(4_300)), Some(&free)), "", "less than a cent isn't worth a word");
        assert_eq!(price(&of(None), Some(&prices)), "", "nobody knows how large it is");
    }
}
