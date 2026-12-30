use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process,
};

const AREAS: [&str; 11] = [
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
];
const STATES: [&str; 4] = ["missing", "partial", "done", "not planned"];

#[derive(Debug, Clone)]
struct Row {
    id: String,
    state: String,
    test: String,
    tier: Option<String>,
    area: String,
    source_count: usize,
    path: PathBuf,
}

fn split_markdown(line: &str) -> Vec<String> {
    let body = line.trim().trim_start_matches('|').trim_end_matches('|');
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut escaped = false;
    for ch in body.chars() {
        if escaped {
            cell.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '|' {
            cells.push(cell.trim().to_owned());
            cell.clear();
        } else {
            cell.push(ch);
        }
    }
    cells.push(cell.trim().to_owned());
    cells
}

fn id_token(token: &str) -> bool {
    let Some((prefix, number)) = token.split_once('-') else { return false };
    matches!(
        prefix,
        "F" | "E"
            | "ADV"
            | "BRIEF"
            | "CC"
            | "CX"
            | "OC"
            | "AG"
            | "AGENT"
            | "MODEL"
            | "SAFE"
            | "STATE"
            | "TUI"
    ) && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
}

fn ids_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            word.push(ch);
        } else if id_token(&word) {
            out.push(word.clone());
            word.clear();
        } else {
            word.clear();
        }
    }
    if id_token(&word) {
        out.push(word);
    }
    out
}

fn read_rows(root: &Path, dir: &str) -> Result<Vec<Row>, String> {
    let folder = root.join("docs").join(dir);
    let mut paths: Vec<_> = fs::read_dir(&folder)
        .map_err(|e| format!("read {}: {e}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("md"))
        .collect();
    paths.sort();
    let mut rows = Vec::new();
    for path in paths {
        let area = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
        if !AREAS.contains(&area.as_str()) {
            continue;
        }
        for line in fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?.lines() {
            if !line.trim_start().starts_with('|') {
                continue;
            }
            let c = split_markdown(line);
            if c.is_empty() || !id_token(&c[0]) {
                continue;
            }
            let is_parity = dir == "parity";
            let state_at = if is_parity { 6 } else { 5 };
            let test_at = if is_parity { 7 } else { 6 };
            if c.len() <= test_at {
                return Err(format!("{} row {} has {} columns", path.display(), c[0], c.len()));
            }
            let tier = is_parity.then(|| c.get(4).cloned().unwrap_or_default());
            let source_at = 3;
            rows.push(Row {
                id: c[0].clone(),
                state: c[state_at].clone(),
                test: c[test_at].clone(),
                tier,
                area: area.clone(),
                source_count: ids_in(&c[source_at]).len(),
                path: path.clone(),
            });
        }
    }
    Ok(rows)
}

fn test_files(root: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().and_then(|x| x.to_str()) == Some("rs")
                && let Ok(text) = fs::read_to_string(&path)
            {
                out.push((path, text));
            }
        }
    }
    for dir in [root.join("tests"), root.join("crates"), root.join("xtask")] {
        if dir.exists() {
            walk(&dir, &mut out);
        }
    }
    out
}

fn check_duplicates(rows: &[Row], errors: &mut Vec<String>) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    for row in rows {
        if !seen.insert(row.id.clone()) {
            errors.push(format!("id {} appears twice ({})", row.id, row.path.display()));
        }
        if !STATES.contains(&row.state.as_str()) {
            errors.push(format!("{} has invalid state {:?}", row.id, row.state));
        }
        if let Some(tier) = &row.tier
            && !["core", "common", "niche"].contains(&tier.as_str())
        {
            errors.push(format!("{} has invalid tier {:?}", row.id, tier));
        }
    }
    seen
}

fn check_source_duplicates(rows: &[Row], errors: &mut Vec<String>) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    for row in rows {
        let text = fs::read_to_string(&row.path).unwrap_or_default();
        for line in text.lines().filter(|line| line.trim_start().starts_with('|')) {
            let c = split_markdown(line);
            if c.first().map(|x| x == &row.id).unwrap_or(false) {
                for id in ids_in(c.get(3).map(String::as_str).unwrap_or_default()) {
                    if !seen.insert(id.clone()) {
                        errors.push(format!("source id {id} appears twice"));
                    }
                }
            }
        }
    }
    seen
}

fn check_done(rows: &[Row], known: &BTreeSet<String>, files: &[(PathBuf, String)], errors: &mut Vec<String>) {
    for row in rows.iter().filter(|r| r.state == "done") {
        let found = files
            .iter()
            .any(|(_, text)| text.contains(&row.id) || ids_in(&row.test).iter().any(|id| text.contains(id)));
        if !found {
            errors.push(format!("{} is done but its test is absent: {}", row.id, row.test));
        }
        if row.test.to_lowercase().contains("not implemented") || row.test == "—" || row.test.is_empty() {
            errors.push(format!("{} is done but has no proving test name", row.id));
        }
        if !known.contains(&row.id) {
            errors.push(format!("{} is done but is not in the ledger", row.id));
        }
    }
}

fn check_test_ids(known: &BTreeSet<String>, files: &[(PathBuf, String)], errors: &mut Vec<String>) {
    for (path, text) in files {
        for id in ids_in(text) {
            if !known.contains(&id) {
                errors.push(format!("test file {} names unknown id {}", path.display(), id));
            }
        }
    }
}

fn counts(rows: &[Row]) -> BTreeMap<String, [usize; 9]> {
    let mut out = BTreeMap::new();
    for area in AREAS {
        out.insert(area.to_owned(), [0; 9]);
    }
    for row in rows {
        let c = out.get_mut(&row.area).expect("validated area");
        c[0] += 1;
        match row.state.as_str() {
            "done" => c[1] += 1,
            "partial" => c[2] += 1,
            "missing" => c[3] += 1,
            "not planned" => c[4] += 1,
            _ => {}
        }
        if let Some(tier) = &row.tier {
            match tier.as_str() {
                "core" => c[5] += 1,
                "common" => c[6] += 1,
                "niche" => c[7] += 1,
                _ => {}
            }
        }
    }
    out
}

fn summary_rows(root: &Path, file: &str) -> Result<Vec<Vec<String>>, String> {
    let text = fs::read_to_string(root.join("docs").join(file)).map_err(|e| format!("read summary: {e}"))?;
    Ok(text
        .lines()
        .filter(|l| l.trim_start().starts_with('|'))
        .map(split_markdown)
        .filter(|c| c.first().map(|x| AREAS.contains(&x.as_str())).unwrap_or(false))
        .collect())
}

fn check_summary(root: &Path, rows: &[Row], file: &str, parity: bool, errors: &mut Vec<String>) {
    let want = counts(rows);
    let Ok(got) = summary_rows(root, file) else {
        errors.push(format!("missing or unreadable {file}"));
        return;
    };
    let mut seen = BTreeSet::new();
    for cells in got {
        let area = cells[0].clone();
        seen.insert(area.clone());
        let values: Vec<usize> = cells[1..].iter().filter_map(|x| x.parse().ok()).collect();
        let w = want.get(&area).expect("validated area");
        let expected: Vec<usize> = if parity { w[..8].to_vec() } else { w[..5].to_vec() };
        if values != expected {
            errors.push(format!("{file} summary for {area} is stale: got {values:?}, expected {expected:?}"));
        }
    }
    for area in AREAS {
        if !seen.contains(area) {
            errors.push(format!("{file} omits area {area}"));
        }
    }
}

fn print_missing(rows: &[Row], label: &str) -> io::Result<()> {
    let mut missing: Vec<_> = rows.iter().filter(|r| r.state == "missing" || r.state == "partial").collect();
    missing.sort_by_key(|r| {
        let rank = match r.tier.as_deref() {
            Some("core") => 0,
            Some("common") => 1,
            Some("niche") => 2,
            _ => 3,
        };
        (std::cmp::Reverse(r.source_count), rank, r.id.clone())
    });
    let stdout = io::stdout();
    let mut output = io::BufWriter::new(stdout.lock());
    writeln!(output, "{label} missing or partial: {}", missing.len())?;
    for row in missing {
        writeln!(
            output,
            "- {} [{}{}] {} ({} source ids)",
            row.id,
            row.area,
            row.tier.as_deref().map(|t| format!(", {t}")).unwrap_or_default(),
            row.test,
            row.source_count
        )?;
    }
    Ok(())
}

fn check(root: &Path) -> Result<(), String> {
    let parity = read_rows(root, "parity")?;
    let edges = read_rows(root, "edge-cases")?;
    let mut all = Vec::new();
    all.append(&mut parity.clone());
    all.extend(edges.clone());
    let mut errors = Vec::new();
    let mut known = check_duplicates(&all, &mut errors);
    let sources = check_source_duplicates(&all, &mut errors);
    known.extend(sources);
    let files = test_files(root);
    check_done(&all, &known, &files, &mut errors);
    check_test_ids(&known, &files, &mut errors);
    check_summary(root, &parity, "parity.md", true, &mut errors);
    check_summary(root, &edges, "edge-cases.md", false, &mut errors);
    if !errors.is_empty() {
        let stderr = io::stderr();
        let mut output = io::BufWriter::new(stderr.lock());
        for error in &errors {
            writeln!(output, "ledger: {error}").map_err(|e| e.to_string())?;
        }
        return Err(format!("ledger check failed with {} error(s)", errors.len()));
    }
    print_missing(&parity, "Parity").map_err(|e| e.to_string())?;
    print_missing(&edges, "Edge cases").map_err(|e| e.to_string())?;
    let stdout = io::stdout();
    let mut output = io::BufWriter::new(stdout.lock());
    writeln!(
        output,
        "Ledger is consistent: {} parity rows and {} edge-case rows.",
        parity.len(),
        edges.len()
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn main() {
    let mut args = env::args().skip(1);
    let result = match (args.next().as_deref(), args.next().as_deref()) {
        (Some("ledger"), Some("check")) => {
            env::current_dir().map_err(|e| e.to_string()).and_then(|root| check(&root))
        }
        _ => Err("usage: cargo run -p xtask -- ledger check".to_owned()),
    };
    if let Err(error) = result {
        let stderr = io::stderr();
        let mut output = io::BufWriter::new(stderr.lock());
        let _ = writeln!(output, "{error}");
        process::exit(1);
    }
}
