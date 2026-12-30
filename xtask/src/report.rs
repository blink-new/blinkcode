//! What is proved and what is missing, as Markdown, so that it reads well in a terminal and on the
//! page of a CI run.

use std::{collections::BTreeMap, fmt::Write};

use crate::{
    found::Test,
    rules::{Mistake, Proofs, State},
    tables::{Ledger, OWNERS, Place, Row, TIERS},
};

/// More ids than this in one test, and somebody should look whether it really proves each.
const MANY: usize = 5;
const MOST_USED: usize = 50;

pub fn report(ledger: &Ledger, tests: &[Test], proofs: &Proofs, all: bool) -> String {
    let mut out = String::from("# What the tests prove\n\n");
    // Writing into a text can't fail.
    let _ = summary(&mut out, ledger, proofs);
    let _ = per_crate(&mut out, tests);
    let _ = partly(&mut out, ledger, proofs);
    let _ = most_used(&mut out, ledger, proofs);
    if all {
        let _ = every_row(&mut out, ledger, proofs);
    }
    out
}

fn summary(out: &mut String, ledger: &Ledger, proofs: &Proofs) -> std::fmt::Result {
    writeln!(out, "Proved of all, by the crate that owns the row. A test that starts the program proves a")?;
    writeln!(out, "feature; any test proves an edge case.\n")?;
    writeln!(out, "| Owner | Core | Common | Niche | Tested only inside the crate | Edge cases |")?;
    writeln!(out, "|---|---:|---:|---:|---:|---:|")?;
    let proved = |rows: &[&Row]| {
        let proved = rows.iter().filter(|row| matches!(proofs.state(row), State::Proved(_))).count();
        format!("{proved} of {}", rows.len())
    };
    for owner in OWNERS.map(Some).into_iter().chain([None]) {
        let of = |rows: &'_ [Row]| -> Vec<Row> {
            rows.iter().filter(|row| owner.is_none_or(|owner| row.owner == owner)).cloned().collect()
        };
        let (features, edges) = (of(&ledger.features), of(&ledger.edges));
        let tiers =
            TIERS.map(|tier| proved(&features.iter().filter(|row| row.tier == tier).collect::<Vec<_>>()));
        let inside = features.iter().filter(|row| matches!(proofs.state(row), State::Inside(_))).count();
        let edges = proved(&edges.iter().collect::<Vec<_>>());
        writeln!(out, "| {} | {} | {inside} | {edges} |", owner.unwrap_or("**all**"), tiers.join(" | "))?;
    }
    Ok(())
}

fn per_crate(out: &mut String, tests: &[Test]) -> std::fmt::Result {
    writeln!(out, "\n## Tests that name ids\n")?;
    writeln!(out, "| Crate | Tests | Of them with ids | Ids for each of those | Most in one |")?;
    writeln!(out, "|---|---:|---:|---:|---:|")?;
    let mut crates: BTreeMap<&str, Vec<&Test>> = BTreeMap::new();
    for test in tests {
        crates.entry(&test.home).or_default().push(test);
    }
    for (name, tests) in crates {
        let counts: Vec<usize> = tests.iter().map(|test| test.ids.len()).filter(|count| *count > 0).collect();
        let (with, sum) = (counts.len(), counts.iter().sum::<usize>());
        let each = if with == 0 { "–".into() } else { format!("{:.1}", sum as f64 / with as f64) };
        let most = counts.iter().max().copied().unwrap_or_default();
        writeln!(out, "| {name} | {} | {with} | {each} | {most} |", tests.len())?;
    }
    let mut many: Vec<&Test> = tests.iter().filter(|test| test.ids.len() > MANY).collect();
    many.sort_by_key(|test| std::cmp::Reverse(test.ids.len()));
    if !many.is_empty() {
        writeln!(out, "\n**More than {MANY} ids in one test.** Does it really prove each of them?\n")?;
    }
    for test in many {
        writeln!(out, "- {} ids: `{}`, {}", test.ids.len(), test.name, show(&test.place))?;
    }
    let skipped: Vec<&Test> = tests.iter().filter(|test| test.skipped && !test.ids.is_empty()).collect();
    if !skipped.is_empty() {
        writeln!(out, "\n**Named by a test that CI never runs,** so it proves nothing:\n")?;
    }
    for test in skipped {
        writeln!(out, "- `{}`, {}", test.name, show(&test.place))?;
    }
    Ok(())
}

fn partly(out: &mut String, ledger: &Ledger, proofs: &Proofs) -> std::fmt::Result {
    let begun = |row: &&Row| matches!(proofs.state(row), State::Missing) && proofs.named(row) > 0;
    let rows: Vec<&Row> = ledger.features.iter().filter(begun).collect();
    if !rows.is_empty() {
        writeln!(out, "\n## Begun\n\nTests name some of the sources, not all. When a test proves the whole")?;
        writeln!(out, "feature, let it name the feature.\n")?;
    }
    for row in rows {
        let (named, all) = (proofs.named(row), row.sources.len());
        writeln!(out, "- {} ({}) {}: {named} of {all}", row.id, row.owner, row.what)?;
    }
    Ok(())
}

fn most_used(out: &mut String, ledger: &Ledger, proofs: &Proofs) -> std::fmt::Result {
    let by_id: BTreeMap<&str, &Row> = ledger.features.iter().map(|row| (row.id.as_str(), row)).collect();
    let missing = ledger
        .most_used
        .iter()
        .filter_map(|listed| by_id.get(listed.id.as_str()))
        .filter(|row| !matches!(proofs.state(row), State::Proved(_)))
        .take(MOST_USED);
    writeln!(out, "\n## The most used features that are still missing\n")?;
    for (number, row) in missing.enumerate() {
        let inside = match proofs.state(row) {
            State::Inside(_) => " *(tested inside its crate)*",
            _ => "",
        };
        writeln!(out, "{}. {} ({}) {}{inside}", number + 1, row.id, row.owner, row.what)?;
    }
    Ok(())
}

fn every_row(out: &mut String, ledger: &Ledger, proofs: &Proofs) -> std::fmt::Result {
    for (title, rows) in [("features", &ledger.features), ("edge cases", &ledger.edges)] {
        for owner in OWNERS {
            let rows: Vec<&Row> = rows.iter().filter(|row| row.owner == owner).collect();
            if rows.is_empty() {
                continue;
            }
            writeln!(out, "\n<details><summary>All {title} of {owner}</summary>\n")?;
            writeln!(out, "| ID | What | State | Tests |\n|---|---|---|---|")?;
            for row in rows {
                let (word, tests) = match proofs.state(row) {
                    State::Proved(tests) => ("proved", tests),
                    State::Inside(tests) => ("missing, tested inside the crate", tests),
                    State::Missing => ("missing", Vec::new()),
                };
                let tests: Vec<String> = tests.iter().map(|test| format!("`{}`", test.name)).collect();
                writeln!(out, "| {} | {} | {word} | {} |", row.id, row.what, tests.join(", "))?;
            }
            writeln!(out, "\n</details>")?;
        }
    }
    Ok(())
}

/// With `annotate`, GitHub shows each mistake beside its line in the pull request.
pub fn mistakes(mistakes: &[Mistake], annotate: bool) -> String {
    let mut out = String::new();
    for Mistake { place, text } in mistakes {
        let line = place.line;
        let _ = match annotate {
            true => {
                writeln!(out, "::error file={},line={line},title=Ledger::{text}", place.file.display())
            }
            false => writeln!(out, "{}: {text}", show(place)),
        };
    }
    if !mistakes.is_empty() {
        let _ = writeln!(
            out,
            "\n{} to correct in the list of features and edge cases. docs/parity.md says how it works. Look \
             again with: cargo run -p xtask -- ledger",
            if mistakes.len() == 1 { "1 mistake".into() } else { format!("{} mistakes", mistakes.len()) }
        );
    }
    out
}

fn show(place: &Place) -> String {
    format!("{}:{}", place.file.display(), place.line)
}
