//! What the empty prompt suggests at the start: a question about a file somebody has worked on lately. No model
//! is asked, and nobody waits for it.

use std::{
    path::Path,
    time::{Duration, Instant, SystemTime},
};

use blinkcode_api::holds_a_home;
use blinkcode_tools::{stay_here, stays_here};
use ignore::WalkBuilder;

/// A large project gives what was found by then.
const PATIENCE: Duration = Duration::from_millis(150);
const MOST_FILES: usize = 5_000;
/// A longer name would push the question out of the field.
const LONGEST: usize = 36;

const CODE: [&str; 27] = [
    "rs", "ts", "tsx", "js", "jsx", "mjs", "py", "go", "rb", "java", "kt", "swift", "c", "cc", "cpp", "h",
    "hpp", "cs", "php", "vue", "svelte", "ex", "exs", "scala", "dart", "lua", "zig",
];
/// Such a name is better not on the screen, whatever is in the file.
const NOT_SHOWN: [&str; 7] = ["secret", "password", "passwd", "credential", "token", "private", "key"];

pub fn about(folder: &Path) -> String {
    // A home folder can be in Git, too, and nobody goes through all of that for a suggestion.
    let is_project = !holds_a_home(folder) && folder.ancestors().any(|folder| folder.join(".git").exists());
    let newest = is_project.then(|| newest(folder)).flatten();
    newest.map_or_else(|| "what is in this folder?".to_owned(), |file| ask(&file))
}

/// Another question for another file, and always the same for one.
fn ask(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file).to_lowercase();
    if name.contains("test") || name.contains("spec") {
        return format!("what does {file} not test yet?");
    }
    match file.bytes().map(usize::from).sum::<usize>() % 3 {
        0 => format!("how does {file} work?"),
        1 => format!("what could go wrong in {file}?"),
        _ => format!("write a test for {file}"),
    }
}

/// The file that was changed last, of those that Git knows and that hold code.
fn newest(folder: &Path) -> Option<String> {
    let begun = Instant::now();
    let mut walk = WalkBuilder::new(folder);
    stay_here(&mut walk, folder);
    let walk = walk.filter_entry(stays_here).build().flatten();
    let in_time = walk.take(MOST_FILES).take_while(|_| begun.elapsed() < PATIENCE);
    let named = in_time.filter_map(|entry| {
        let path = entry.path().strip_prefix(folder).ok()?.to_str()?.replace('\\', "/");
        may_be_shown(&path).then_some(())?;
        let changed = entry.metadata().ok().filter(|file| file.is_file())?.modified().ok()?;
        Some((changed, path))
    });
    named.max_by_key(|(changed, _): &(SystemTime, String)| *changed).map(|(_, path)| path)
}

fn may_be_shown(path: &str) -> bool {
    let is_code = path.rsplit_once('.').is_some_and(|(_, end)| CODE.contains(&end));
    let words = path.to_lowercase();
    is_code
        && path.len() <= LONGEST
        && !NOT_SHOWN.iter().any(|word| words.contains(word))
        && !words.contains(".min.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_names_the_file_changed_last_and_nothing_private() {
        let folder = tempfile::tempdir().unwrap();
        let at = |seconds: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds);
        let write = |name: &str, seconds: u64| {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
            std::fs::File::options().write(true).open(path).unwrap().set_modified(at(seconds)).unwrap();
        };
        write("src/old.ts", 1);
        assert_eq!(about(folder.path()), "what is in this folder?", "no project");
        std::fs::create_dir(folder.path().join(".git")).unwrap();
        write("src/dates.ts", 2);
        for (name, seconds) in
            [("src/api_keys.ts", 3), (".hidden/x.ts", 4), ("notes.md", 5), ("built/x.js", 6)]
        {
            write(name, seconds);
        }
        std::fs::write(folder.path().join(".gitignore"), "built\n").unwrap();
        assert!(about(folder.path()).contains("src/dates.ts"), "{}", about(folder.path()));
    }
}
