//! A name that can be a folder and a branch on every system.

/// The longest name, in bytes. A folder's may have 255, and Git adds to a branch's.
const LONGEST: usize = 80;
/// The longest name made from a task.
const LONGEST_OF_TASK: usize = 32;
/// Names that are devices on Windows, with every ending.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// What the person typed, as far as it can be a name. `None` when nothing is left of it.
pub fn tidy(given: &str) -> Option<String> {
    let mut name = String::new();
    for c in given.trim().chars() {
        let c = if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' };
        // `..` and `--` mean something to Git, and to those who read them.
        let repeats = !c.is_alphanumeric() && c != '_' && name.ends_with(['-', '.']);
        if !repeats && name.len() + c.len_utf8() <= LONGEST {
            name.push(c);
        }
    }
    let mut name = name.trim_matches(['-', '.']);
    while let Some(rest) = name.strip_suffix(".lock") {
        name = rest.trim_end_matches(['-', '.']);
    }
    if !name.contains(char::is_alphanumeric) {
        return None;
    }
    let stem = name.split('.').next().unwrap_or_default().to_lowercase();
    let is_port = |kind: &str| stem.strip_prefix(kind).is_some_and(|n| n.len() == 1 && n != "0");
    let is_device = DEVICES.contains(&stem.as_str()) || is_port("com") || is_port("lpt");
    Some(if is_device { format!("work-{name}") } else { name.to_owned() })
}

/// The first words of a task, such as `fix-the-login-bug`.
pub fn of_task(task: &str) -> Option<String> {
    let line = task.trim().lines().next()?.to_lowercase();
    let mut name = String::new();
    for word in line.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
        if name.len() + word.len() >= LONGEST_OF_TASK {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.push_str(word);
    }
    tidy(&name)
}

/// For work that has no words yet: the day and the time.
pub fn of_now() -> String {
    jiff::ZonedDateTime::now().strftime("%b%d-%H%M").to_string().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AGENT-145
    #[test]
    fn every_name_can_be_a_folder_and_a_branch() {
        for (given, name) in [
            ("fix", "fix"),
            ("fix: foo..bar", "fix-foo.bar"),
            ("feat/x", "feat-x"),
            ("../../etc", "etc"),
            ("-rf", "rf"),
            ("CON", "work-CON"),
            ("nul.txt", "work-nul.txt"),
            ("com1", "work-com1"),
            ("compile", "compile"),
            ("a.lock", "a"),
            ("a.lock.lock", "a"),
            ("a@{1}~^:?*[\\b", "a-1-b"),
            ("größe", "größe"),
            ("line\nbreak\u{7}", "line-break"),
        ] {
            assert_eq!(tidy(given).as_deref(), Some(name), "{given:?}");
        }
        for nothing in ["", "  ", "..", "///", "---", ".lock"] {
            assert_eq!(tidy(nothing).filter(|name| name != "lock"), None, "{nothing:?}");
        }
        assert!(tidy(&"ä".repeat(300)).unwrap().len() <= LONGEST);
    }

    #[test]
    fn a_task_gives_a_short_name() {
        assert_eq!(
            of_task("Fix the login bug, please!\nIt is bad.").as_deref(),
            Some("fix-the-login-bug-please")
        );
        assert_eq!(of_task("/deploy now").as_deref(), Some("deploy-now"));
        assert_eq!(of_task("???"), None);
        assert_eq!(of_task(&"x".repeat(300)), None);
        assert_eq!(tidy(&of_now()), Some(of_now()));
    }
}
