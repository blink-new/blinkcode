//! The tables under `docs/`. People write them; what a test proves is never in them.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::Context;

use crate::ids;

/// Who builds and tests a row. Each has a file in both folders, or none when it has no rows.
pub const OWNERS: [&str; 13] = [
    "account",
    "cli",
    "config",
    "engine",
    "mcp",
    "models",
    "permissions",
    "sandbox",
    "store",
    "tools",
    "tui",
    "bench",
    "release",
];

pub const TIERS: [&str; 3] = ["core", "common", "niche"];

/// Where a row stands, for messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub file: PathBuf,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub owner: String,
    /// `core`, `common` or `niche`. Edge cases have none.
    pub tier: String,
    pub id: String,
    pub what: String,
    pub sources: Vec<String>,
    pub place: Place,
}

/// A line of one of the lists of what isn't planned, or of a list of ids.
#[derive(Debug, Clone)]
pub struct Listed {
    pub id: String,
    pub place: Place,
}

#[derive(Debug, Default)]
pub struct Ledger {
    pub features: Vec<Row>,
    pub edges: Vec<Row>,
    /// Ids of features, edge cases and sources that a person decided against.
    pub not_planned: Vec<Listed>,
    /// Every source id there is.
    pub sources: Vec<Listed>,
    pub most_used: Vec<Listed>,
    /// Lines that look like a row and can't be read as one.
    pub unreadable: Vec<(Place, String)>,
}

const FEATURE: &str = "| ID | What a person can do or notice | What a test must see | Tier | Sources |";
const EDGE: &str = "| ID | What is unusual | How to cause it | What must happen | Harm | Source |";

impl Ledger {
    pub fn read(root: &Path) -> anyhow::Result<Self> {
        let mut ledger = Self::default();
        for folder in ["docs/parity", "docs/edge-cases"] {
            let mut files: Vec<PathBuf> = fs::read_dir(root.join(folder))
                .with_context(|| format!("can't list {folder}"))?
                .map(|entry| Ok(entry?.path()))
                .collect::<anyhow::Result<_>>()?;
            files.sort();
            for path in files {
                let text =
                    fs::read_to_string(&path).with_context(|| format!("can't read {}", path.display()))?;
                let file = path.strip_prefix(root).unwrap_or(&path).to_owned();
                ledger.read_file(&file, folder == "docs/parity", &text);
            }
        }
        Ok(ledger)
    }

    fn read_file(&mut self, file: &Path, features: bool, text: &str) {
        let name = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        for (index, line) in text.lines().enumerate() {
            let place = Place { file: file.to_owned(), line: index + 1 };
            if name == "most-used" {
                self.most_used
                    .extend(ids::find(line).into_iter().map(|id| Listed { id, place: place.clone() }));
                continue;
            }
            if !line.starts_with('|') || line.starts_with("|---") || line.starts_with("| ID |") {
                continue;
            }
            let cells = cells(line);
            match name.as_str() {
                "not-planned" => {
                    let listed = if features { cells.last() } else { cells.first() };
                    let ids = listed.map(|cell| ids::find(cell)).unwrap_or_default();
                    self.not_planned.extend(ids.into_iter().map(|id| Listed { id, place: place.clone() }));
                }
                "sources" => {
                    let id = cells.first().cloned().unwrap_or_default();
                    self.sources.push(Listed { id, place });
                }
                owner if OWNERS.contains(&owner) => match row(owner, features, cells, place.clone()) {
                    Ok(row) if features => self.features.push(row),
                    Ok(row) => self.edges.push(row),
                    Err(message) => self.unreadable.push((place, message)),
                },
                _ => self
                    .unreadable
                    .push((place, format!("`{name}` is no owner. The owners are {}", OWNERS.join(", ")))),
            }
        }
    }
}

fn row(owner: &str, features: bool, cells: Vec<String>, place: Place) -> Result<Row, String> {
    let head = if features { FEATURE } else { EDGE };
    if cells.len() != head.matches('|').count() - 1 || cells.iter().any(String::is_empty) {
        return Err(format!(
            "a row has the columns {head} and none is empty. The state is worked out from the tests and is \
             written nowhere"
        ));
    }
    let kind = ids::parse(&cells[0]).map(|(kind, number)| (kind, ids::write(kind, number)));
    let right = match &kind {
        Some(("F", id)) => features && *id == cells[0],
        Some((kind, id)) => !features && ids::EDGES.contains(kind) && *id == cells[0],
        None => false,
    };
    if !right {
        return Err(format!("`{}` is no id for this table", cells[0]));
    }
    let tier = if features { cells[3].clone() } else { String::new() };
    if features && !TIERS.contains(&tier.as_str()) {
        return Err(format!("`{tier}` is no tier. The tiers are {}", TIERS.join(", ")));
    }
    let sources = if features { ids::find(&cells[4]) } else { Vec::new() };
    if features && sources.is_empty() && cells[4] != "ours" {
        return Err("a row without a source id says `ours`".into());
    }
    Ok(Row { owner: owner.to_owned(), tier, id: cells[0].clone(), what: cells[1].clone(), sources, place })
}

/// The cells of a row, with `\|` left as it is, so that they can be printed into a table again.
fn cells(line: &str) -> Vec<String> {
    let mut cells = vec![String::new()];
    let mut escaped = false;
    for c in line.trim().trim_start_matches('|').chars() {
        match c {
            '|' if !escaped => cells.push(String::new()),
            _ => cells.last_mut().into_iter().for_each(|cell| cell.push(c)),
        }
        escaped = c == '\\' && !escaped;
    }
    // What stands behind the last `|`.
    cells.pop();
    cells.into_iter().map(|cell| cell.trim().to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, features: bool, text: &str) -> Ledger {
        let mut ledger = Ledger::default();
        ledger.read_file(Path::new(name), features, text);
        ledger
    }

    #[test]
    fn a_feature_is_read_with_its_sources() {
        let ledger = read("cli.md", true, "| F-0001 | Pipe `a \\| b` | It works | core | CC-004 CX-042 |\n");
        assert!(ledger.unreadable.is_empty(), "{:?}", ledger.unreadable);
        let row = &ledger.features[0];
        assert_eq!((row.owner.as_str(), row.what.as_str()), ("cli", "Pipe `a \\| b`"));
        assert_eq!(row.sources, ["CC-004", "CX-042"]);
    }

    #[test]
    fn a_state_written_by_hand_is_refused() {
        let ledger = read("cli.md", true, "| F-0001 | Start | It starts | core | CC-004 | proved |\n");
        assert!(ledger.features.is_empty());
        assert!(ledger.unreadable[0].1.contains("worked out from the tests"));
    }

    #[test]
    fn wrong_ids_tiers_and_owners_are_refused() {
        for (name, features, line) in [
            ("cli.md", true, "| F-1 | a | b | core | ours |"),
            ("cli.md", true, "| MODEL-001 | a | b | core | ours |"),
            ("cli.md", true, "| F-0001 | a | b | urgent | ours |"),
            ("cli.md", true, "| F-0001 | a | b | core | somewhere |"),
            ("cli.md", true, "| F-0001 | a |  | core | ours |"),
            ("cli.md", false, "| F-0001 | a | b | c | money, rare | ours |"),
            ("clii.md", true, "| F-0001 | a | b | core | ours |"),
        ] {
            assert_eq!(read(name, features, line).unreadable.len(), 1, "{line}");
        }
    }
}
