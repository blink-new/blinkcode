//! What is true when a session starts: the date, the system and the state of the repository.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_api::holds_a_home;
use blinkcode_config::{Config, Instructions, git};
use blinkcode_engine::Opening;
use blinkcode_protocol::cut::cut;
use tokio::task::spawn_blocking;

use super::{Draft, Ground, Note, used_skills};

const GIT_LINES: usize = 20;
/// In tokens.
const MOST_FOR_SKILLS: u64 = 4_000;
/// A subject line that is longer is no example to follow.
const SUBJECT: usize = 100;
const MADE_WITH: &str = "Made with Blink Code (https://github.com/blink-new/blinkcode)";

/// What the conversation begins with. The state of the repository comes when it is known.
pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    // A bare run reads none on purpose, so there is nothing to say about them.
    if !ground.cli.bare {
        // The person counts on what they wrote, so they hear when the model doesn't get all of it.
        let too_large = ground.instructions.too_large();
        for text in ground.instructions.problems() {
            let speaks_up = too_large.contains(&text);
            ground.notes.take(Note { text, speaks_up });
        }
    }
    let model = &ground.provider.model;
    let window = window_of(ground);
    let (opening, shortened) = Beginning::of(ground).text(&ground.instructions, &ground.config, window);
    for file in shortened {
        let file = file.display();
        ground.notes.speak_up(format!(
            "{file} is too long for {model}. It gets the start and the end, and can open the file."
        ));
    }
    draft.options.opening = Some(opening);
    let (folder, config) = (ground.cwd.clone(), ground.config.clone());
    draft.options.opening_rest = Some(Box::pin(async move { repository(&folder, &config).await }));
}

/// How much the model reads at once. The person's own word comes first.
fn window_of(ground: &Ground<'_>) -> u64 {
    let model = &ground.provider.model;
    let own = ground.config.settings().models.get(model).and_then(|own| own.context_window);
    own.unwrap_or_else(|| ground.provider.client.model(model).window().0)
}

fn opening(cwd: &Path, attended: bool) -> Opening {
    Opening {
        date: today(),
        cwd: cwd.display().to_string(),
        system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        shell: std::env::var("SHELL").unwrap_or_default(),
        plain_shell: plain_shell(),
        attended,
        ..Opening::default()
    }
}

/// The tool is called Bash, and a slim container has none. There a model has to know it: what only Bash reads is a
/// question of the rules, or does something else.
#[cfg(unix)]
fn plain_shell() -> String {
    let (program, _) = blinkcode_config::shell();
    let real = program.canonicalize().unwrap_or_else(|_| program.clone());
    about_shell(&program, &real)
}

/// Windows runs the Bash of Git, or PowerShell with a tool of its own.
#[cfg(not(unix))]
fn plain_shell() -> String {
    String::new()
}

/// `real` is the file that `program` leads to: `/bin/sh` is dash on Debian, and BusyBox on Alpine.
#[cfg(unix)]
fn about_shell(program: &Path, real: &Path) -> String {
    let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if matches!(&*name(program), "bash" | "zsh") {
        return String::new();
    }
    let real = Some(name(real)).filter(|real| *real != "sh").map(|real| format!(" ({real})"));
    format!(
        "Commands run in `sh`{}, not in Bash. Write them for a plain `sh`, without `[[ ]]`, `{{a,b}}`, `<<<` or `<( )`.",
        real.unwrap_or_default()
    )
}

/// What a conversation begins with, and begins with again after a summary.
pub struct Beginning {
    pub opening: Opening,
    /// The names of all skills. They stay as they were at the start of the session.
    pub skills: String,
}

impl Beginning {
    pub fn of(ground: &Ground<'_>) -> Self {
        let mut opening = opening(&ground.cwd, ground.attended);
        opening.added_folders = ground.roots[2..].iter().map(|root| root.display().to_string()).collect();
        // Two of a hundred tokens for the list, however many skills there are, and never more than a
        // person would wait for: it is read again with every session.
        let window = window_of(ground);
        let room = usize::try_from((window / 50).min(MOST_FOR_SKILLS) * 4).unwrap_or(usize::MAX);
        let used = used_skills::last(&ground.config.paths().data);
        let (mut skills, named) = ground.found.skill_list(room, &used);
        if named > 0 {
            skills.insert_str(
                0,
                "If only a name fits, give Skill words of the task instead of a name, and it says \
                 what the skills for that do.\n",
            );
        }
        Self { opening, skills }
    }

    /// For a model that reads `window` tokens at once. Also gives the instruction files that had
    /// to be shortened for it.
    pub fn text(&self, instructions: &Instructions, config: &Config, window: u64) -> (String, Vec<PathBuf>) {
        let room = room_for_instructions(window);
        let (instructions, shortened) = instructions.prompt_within(room);
        let notes = config.memory_prompt();
        let whole = "The whole list is MEMORY.md in the folder of notes.";
        let notes = cut(&notes, room / 2, whole).unwrap_or(notes);
        let within = |mark: &str, text: &str| match text.trim() {
            "" => String::new(),
            text => format!("<{mark}>\n{text}\n</{mark}>"),
        };
        let skills = if self.skills.is_empty() { "" } else { "Load one with Skill:\n" };
        let text = Opening {
            date: today(),
            more: vec![
                instructions,
                within("notes", &notes),
                within("skills", &format!("{skills}{}", self.skills)),
            ],
            ..self.opening.clone()
        }
        .text();
        (text, shortened)
    }
}

/// A fifth of a window, and less of a small one, where the work itself hardly has room. The
/// settings limit how much is read at all.
fn room_for_instructions(window: u64) -> usize {
    let tokens = if window < 32_000 { window / 8 } else { window / 5 };
    usize::try_from(tokens * 4).unwrap_or(usize::MAX)
}

pub fn today() -> String {
    jiff::ZonedDateTime::now().date().to_string()
}

/// What the model knows of the repository: its state, how its commits are written, and the line
/// about us, unless the person took it away. `None` outside a repository. With `gitInstructions` off
/// only the state.
pub async fn repository(cwd: &Path, config: &Config) -> Option<String> {
    if config.settings().git_instructions == Some(false) {
        return Some(format!("Git: {}", git(cwd).await?));
    }
    let attribution = &config.settings().attribution;
    let (state, commits) = tokio::join!(git(cwd), latest_commits(cwd));
    let mut text = format!("Git: {}", state?);
    if let Some(commits) = commits {
        text.push_str(&format!("\nLatest commits, as an example of how to write one:\n{commits}"));
    }
    let own = |line: &Option<String>| line.as_deref().unwrap_or(MADE_WITH).trim().to_owned();
    let (commit, pull_request) = (own(&attribution.commit), own(&attribution.pull_request));
    let end =
        |what: &str, line: &str| format!("\nEnd the {what} that you write yourself with this line: {line}");
    if commit == pull_request && !commit.is_empty() {
        text.push_str(&end("commit messages and pull requests", &commit));
    } else {
        for (what, line) in [("commit messages", commit), ("pull requests", pull_request)] {
            if !line.is_empty() {
                text.push_str(&end(what, &line));
            }
        }
    }
    Some(text)
}

async fn latest_commits(cwd: &Path) -> Option<String> {
    let log = ["log", "--no-merges", "--format=%s", "-n", "5"];
    let subjects = run_git(cwd, &log, git_time()).await?;
    let lines: Vec<String> = subjects
        .lines()
        .map(|line| format!("- {}", line.chars().take(SUBJECT).collect::<String>()))
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The branch and the changed files, cut short. `None` outside a repository. It can take as long
/// as [`git_time`] says, so nothing waits for it before the first prompt.
pub async fn git(cwd: &Path) -> Option<String> {
    if asks_about_a_home(cwd) || needs_trust(cwd, git_time()).await {
        // `git status` would go through a whole home, run what came with the folder, or name files that didn't.
        let branch = run_git(cwd, &["symbolic-ref", "--short", "HEAD"], git_time()).await?;
        return Some(format!("branch {}", branch.trim()));
    }
    run_git(cwd, &git::STATUS, git_time()).await.map(|status| shorten(&status))
}

/// Whether Git would go through a whole home folder for a question about all files: this is one, or it lies in
/// one that is a repository itself, as some people keep their settings.
pub fn asks_about_a_home(cwd: &Path) -> bool {
    holds_a_home(cwd) || cwd.ancestors().find(|folder| folder.join(".git").exists()).is_some_and(holds_a_home)
}

/// Whether Git may look at the files here only when the person trusts the folder. A yes also when
/// nobody can tell.
pub async fn needs_trust(cwd: &Path, time: Duration) -> bool {
    let cwd = cwd.to_owned();
    spawn_blocking(move || git::needs_trust(&cwd, time)).await.unwrap_or(true)
}

/// A repository on a slow disk must not hold up the start.
fn git_time() -> Duration {
    // A test may not depend on how busy the machine is that runs it. No released program asks.
    let waits = cfg!(debug_assertions) && std::env::var_os("BLINKCODE_TEST_WAITS_FOR_GIT").is_some();
    Duration::from_secs(if waits { 60 } else { 1 })
}

/// What Git says about a folder that can come from anybody. `None` when it fails or is too slow.
pub async fn run_git(cwd: &Path, arguments: &[&str], time: Duration) -> Option<String> {
    let (cwd, arguments) = (cwd.to_owned(), arguments.iter().map(|word| (*word).to_owned()));
    let arguments: Vec<String> = arguments.collect();
    let ask = move || git::ask(&cwd, &arguments.iter().map(String::as_str).collect::<Vec<_>>(), time);
    spawn_blocking(ask).await.ok()?.ok()
}

fn shorten(status: &str) -> String {
    let mut lines = status.lines();
    let branch = lines.next().unwrap_or_default().trim_start_matches("## ");
    let changed: Vec<&str> = lines.collect();
    if changed.is_empty() {
        return format!("branch {branch}, nothing changed");
    }
    let mut text =
        format!("branch {branch}, changed:\n{}", changed[..changed.len().min(GIT_LINES)].join("\n"));
    if changed.len() > GIT_LINES {
        text.push_str(&format!("\n… and {} more", changed.len() - GIT_LINES));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With Bash or Zsh nothing is said, so what a model reads first stays as it is, letter for letter.
    #[cfg(unix)]
    #[test]
    fn a_model_knows_when_there_is_no_bash() {
        for shell in ["/bin/bash", "/run/current-system/sw/bin/bash", "/bin/zsh"] {
            // Debian keeps its programs in `/usr/bin`, and NixOS each in a folder of its own.
            assert_eq!(about_shell(Path::new(shell), Path::new("/nix/store/x/bin/other")), "", "{shell}");
        }
        for (real, name) in [
            ("/usr/bin/dash", "`sh` (dash), not"),
            ("/bin/busybox", "`sh` (busybox), not"),
            ("/bin/sh", "`sh`, not"),
        ] {
            let said = about_shell(Path::new("/bin/sh"), Path::new(real));
            assert!(said.starts_with("Commands run in ") && said.contains(name), "{said}");
            assert!(said.contains("without `[[ ]]`, `{a,b}`, `<<<` or `<( )`."), "{said}");
        }
        let has_bash = blinkcode_config::shell().0 != Path::new("/bin/sh");
        let text = opening(Path::new("/work"), true).text();
        assert_eq!(text.contains("Commands run in"), !has_bash, "{text}");
    }

    #[test]
    fn a_long_status_is_cut() {
        assert_eq!(shorten("## main...origin/main\n"), "branch main...origin/main, nothing changed");
        let many: String = (0..50).map(|n| format!(" M file{n}\n")).collect();
        let text = shorten(&format!("## main\n{many}"));
        assert!(text.starts_with("branch main, changed:\n M file0\n") && text.ends_with("… and 30 more"));
    }

    /// On every system: else people would miss the state of all their repositories.
    #[tokio::test]
    async fn an_ordinary_repository_is_looked_at() {
        let folder = tempfile::tempdir().unwrap();
        let done = std::process::Command::new("git").args(["init", "-q"]).current_dir(folder.path()).status();
        assert!(done.unwrap().success());
        assert!(!needs_trust(folder.path(), Duration::from_secs(60)).await);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn opening_a_folder_runs_nothing_that_came_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let set_up = "git init -q -b work . && echo one > a.txt && git add a.txt && echo '* filter=x' > .gitattributes \
                      && git config filter.x.clean 'touch ran; cat' && sleep 0.01 && echo two > a.txt";
        let done = std::process::Command::new("sh").args(["-c", set_up]).current_dir(root).status().unwrap();
        assert!(done.success());
        assert_eq!(git(root).await.as_deref(), Some("branch work"));
        assert!(!root.join("ran").exists());
        let unset = ["config", "--remove-section", "filter.x"];
        std::process::Command::new("git").args(unset).current_dir(root).status().unwrap();
        let status = git(root).await.unwrap();
        assert!(status.contains("No commits yet on work") && status.contains("AM a.txt"), "{status}");
    }
}
