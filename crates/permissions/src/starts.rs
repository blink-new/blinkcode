//! What of the project a command starts by itself: a hook of Git, or a build before it publishes.
//!
//! In the sandbox that is held like the command. Outside it would have every right of the person, though
//! commands in the sandbox could change what a hook calls. So only the person lets such a command out, each
//! time.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    Places,
    facts::Word,
    judge::Judged,
    paths::{self, Repository, Text},
    project::{self, Setting, path_in_settings, shown},
    table::{Starts, table},
};

/// What it starts, as a sentence that begins with "it" and has no end yet.
pub(crate) fn starts(part: &Judged, places: &Places) -> Option<String> {
    let path: Vec<&str> = part.path.iter().map(String::as_str).collect();
    let found = match table().starts(&path) {
        Starts::This(_) if installs_a_package(part) => None,
        Starts::This(what) => Some(format!("it would also run {what} out there")),
        Starts::Compose => Some("it would also run what the project's compose file says out there".into()),
        Starts::Hooks(command) => Git { command, part, places }.starts(),
        Starts::Nothing if path.first() == Some(&"git") => {
            Git { command: path.get(1).copied().unwrap_or_default(), part, places }.starts()
        }
        Starts::Nothing => None,
    };
    found.or_else(|| project::named(part, places).filter(|_| path.first() != Some(&"git")))
}

/// `npm install -g typescript` starts nothing of the project, but `npm link` and `npm install -g .` do.
fn installs_a_package(part: &Judged) -> bool {
    const INSTALL: [&str; 7] = ["install", "i", "add", "reinstall", "link", "global", "tool"];
    let is_ours = |name: &String| name.starts_with(['.', '/', '~']) || name.starts_with("file:");
    let mut packages = part.path.iter().skip(2).peekable();
    let from_a_folder = part.words.iter().filter_map(Word::literal).any(|word| word.starts_with("--path"));
    part.needs.outside.is_some()
        && part.path.get(1).is_some_and(|command| INSTALL.contains(&command.as_str()))
        && packages.peek().is_some()
        && !packages.any(is_ours)
        && !from_a_folder
}

const UNCLEAR: &str =
    "it would also run what the settings of its repository name out there, and they can't be checked";

/// Hooks that this command of Git starts. For one that isn't listed here, all of them count.
fn hooks_of(command: &str) -> &'static [&'static str] {
    match command {
        "ls-remote" | "clone" | "archive" | "status" | "diff" | "log" | "show" => &[],
        "push" => &["pre-push", "reference-transaction"],
        // What takes a push on this computer.
        "receive-pack" => &[
            "pre-receive",
            "update",
            "proc-receive",
            "post-receive",
            "post-update",
            "push-to-checkout",
            "post-index-change",
            "reference-transaction",
            "pre-auto-gc",
        ],
        "fetch" | "remote" => &["reference-transaction", "pre-auto-gc"],
        "checkout" | "switch" | "restore" | "reset" | "worktree" => {
            &["post-checkout", "post-index-change", "reference-transaction"]
        }
        "commit" => &[
            "pre-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "post-rewrite",
            "post-index-change",
            "reference-transaction",
            "pre-auto-gc",
        ],
        "pull" | "merge" => &[
            "pre-merge-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-merge",
            "post-checkout",
            "pre-rebase",
            "post-rewrite",
            "post-commit",
            "applypatch-msg",
            "pre-applypatch",
            "post-applypatch",
            "post-index-change",
            "reference-transaction",
            "pre-auto-gc",
        ],
        _ => &[
            "pre-push",
            "pre-commit",
            "pre-merge-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "post-merge",
            "post-checkout",
            "pre-rebase",
            "post-rewrite",
            "applypatch-msg",
            "pre-applypatch",
            "post-applypatch",
            "post-index-change",
            "reference-transaction",
            "pre-auto-gc",
            "sendemail-validate",
        ],
    }
}

/// These are left out when the command says so.
const KEPT_OUT: [&str; 4] = ["pre-push", "pre-commit", "commit-msg", "pre-merge-commit"];

#[derive(Clone, Copy)]
struct Git<'a> {
    /// `push`
    command: &'a str,
    part: &'a Judged,
    places: &'a Places,
}

impl Git<'_> {
    fn starts(&self) -> Option<String> {
        if hooks_of(self.command).is_empty() {
            return None;
        }
        if self.names_a_program() {
            return Some("it would also start what its options name out there".into());
        }
        let Some(cwds) = &self.part.cwds.0 else {
            return Some(
                "it would also run hooks out there, in a folder that isn't known before it runs".into(),
            );
        };
        cwds.iter().find_map(|cwd| match project::repository(cwd) {
            Ok(Some((folder, git))) => self.repository(&folder, &git, 0).or_else(|| self.receives(cwd)),
            Ok(None) => None,
            Err(project::Unclear) => Some(UNCLEAR.into()),
        })
    }

    /// A push to a folder of this computer starts the hooks of the repository there. Commands in the sandbox can
    /// have made one, or changed it.
    fn receives(&self, cwd: &Path) -> Option<String> {
        if self.command != "push" || self.part.path.first().is_none_or(|program| program != "git") {
            return None;
        }
        let there = Git { command: "receive-pack", ..*self };
        project::pushes_to(&self.part.path[1..], cwd, self.places).iter().find_map(|folder| {
            match paths::git_folder(folder) {
                Repository::At(git) => there.repository(folder, &git, 0),
                Repository::None => there.repository(folder, folder, 0),
                Repository::Unclear => Some(UNCLEAR.into()),
            }
        })
    }

    /// `git -c core.sshCommand=./x push`, `git push --receive-pack=./x ../y`
    fn names_a_program(&self) -> bool {
        const ANYWHERE: [&str; 4] = ["--config-env", "--exec-path", "--receive-pack", "--upload-pack"];
        let words: Vec<&str> = self.part.words.iter().filter_map(Word::literal).collect();
        let is_git = self.part.path.first().is_some_and(|program| program == "git");
        let mut before = words.iter().take_while(|word| **word != self.command);
        !self.part.variables.is_empty()
            || is_git && before.any(|word| *word == "-c")
            || words.iter().any(|word| {
                ANYWHERE.iter().any(|name| word.starts_with(name)) || word.split('=').next() == Some("--exec")
            })
    }

    fn has(&self, option: &str) -> bool {
        self.part.words.iter().filter_map(Word::literal).any(|word| word == option)
    }

    fn repository(&self, folder: &Path, git: &Path, depth: usize) -> Option<String> {
        let unclear = || Some(UNCLEAR.to_owned());
        let Some(common) = paths::common_folder(git) else { return unclear() };
        let mut own = Vec::new();
        for file in [common.join("config"), git.join("config.worktree")] {
            match read(&file) {
                None => return unclear(),
                // Another file can have more of them.
                Some(set) if set.iter().any(|set| set.section.starts_with("include")) => return unclear(),
                Some(set) => own.extend(set.into_iter().map(|set| (set, file.clone()))),
            }
        }
        if let Some((set, file)) = own.iter().find(|(set, _)| self.is_a_program(set)) {
            let (file, set) = (shown(file, folder), set.shown());
            return Some(format!("it would also start a program that {file} names out there: `{set}`"));
        }
        let own: Vec<Setting> = own.into_iter().map(|(set, _)| set).collect();
        let Some(places) = self.hook_folders(&own, folder, &common) else { return unclear() };
        for name in hooks_of(self.command) {
            for place in &places {
                let Some(hook) = code_of(&place.join(name)) else { continue };
                let real = paths::real(&hook);
                let is_ours = [folder, &common].iter().any(|ours| real.starts_with(paths::real(ours)));
                let hook = if self.command == "receive-pack" {
                    format!("the hook `{name}` of {}", shown(folder, folder.parent().unwrap_or(folder)))
                } else if is_ours {
                    format!("the project's hook `{name}`")
                } else {
                    format!("your hook {}", shown(&hook, folder))
                };
                return Some(if self.has("--no-verify") && KEPT_OUT.contains(name) {
                    format!("it leaves out {hook}")
                } else {
                    format!("it would also run {hook} out there")
                });
            }
        }
        if !self.goes_into_submodules(&own) || depth >= 4 {
            return None;
        }
        let Some(submodules) = project::submodules(git, folder) else { return unclear() };
        submodules.iter().find_map(|submodule| match paths::git_folder(submodule) {
            Repository::None => None,
            Repository::At(git) => self.repository(submodule, &git, depth + 1),
            Repository::Unclear => unclear(),
        })
    }

    /// A push goes there only when it is told to. The others can.
    fn goes_into_submodules(&self, own: &[Setting]) -> bool {
        let is_told = |word: &str| {
            word.starts_with("--recurse-submodules") && !word.ends_with("=no") && !word.ends_with("=check")
        };
        let is_set = |set: &Setting| {
            let name = (set.section.as_str(), set.key.as_str());
            matches!(name, ("push", "recursesubmodules") | ("submodule", "recurse"))
        };
        self.command != "push"
            || self.part.words.iter().filter_map(Word::literal).any(is_told)
            || own.iter().any(is_set)
    }

    /// A setting of the project that names a program. `ssh -i key` starts nothing of it.
    fn is_a_program(&self, set: &Setting) -> bool {
        let value = set.value.as_deref().unwrap_or_default();
        let receives = set.section == "remote" && set.key == "receivepack";
        !(set.key == "sshcommand" && is_plain_ssh(value)) && (receives || set.names_a_program(self.command))
    }

    /// The folders that Git may take its hooks from. `None`: only Git knows.
    fn hook_folders(&self, own: &[Setting], folder: &Path, common: &Path) -> Option<Vec<PathBuf>> {
        if let Some(text) = own.iter().rev().find_map(hooks_path) {
            return Some(vec![path_in_settings(text, folder, self.places)?]);
        }
        let mut found = vec![common.join("hooks")];
        let home = self.places.home.iter();
        for file in home.flat_map(|home| [home.join(".config/git/config"), home.join(".gitconfig")]) {
            self.of_the_person(&file, folder, (false, 0), &mut found)?;
        }
        Some(found)
    }

    /// Settings of the person can include others, and some only count in some repositories. Then each folder
    /// that can be the one is looked at.
    fn of_the_person(
        &self,
        file: &Path,
        folder: &Path,
        (perhaps, depth): (bool, usize),
        found: &mut Vec<PathBuf>,
    ) -> Option<()> {
        for set in read(file)? {
            if let Some(text) = hooks_path(&set) {
                if !perhaps {
                    found.clear();
                }
                found.push(path_in_settings(text, folder, self.places)?);
            } else if set.section.starts_with("include") && set.key == "path" && depth < 10 {
                let next = path_in_settings(set.value.as_deref()?, file.parent()?, self.places)?;
                let perhaps = perhaps || set.section == "includeif";
                self.of_the_person(&next, folder, (perhaps, depth + 1), found)?;
            }
        }
        Some(())
    }
}

/// What a file sets. Nothing when it isn't there, and `None` when it can't be read as Git reads it.
fn read(file: &Path) -> Option<Vec<Setting>> {
    match paths::small_text(file) {
        Text::Missing => Some(Vec::new()),
        Text::Unreadable => None,
        Text::Is(text) => project::read_settings(&text),
    }
}

fn hooks_path(set: &Setting) -> Option<&str> {
    let is_it = set.section == "core" && set.of.is_none() && set.key == "hookspath";
    set.value.as_deref().filter(|_| is_it)
}

/// `ssh -i ~/.ssh/work -o IdentitiesOnly=yes`
fn is_plain_ssh(value: &str) -> bool {
    let mut words = value.split_whitespace();
    if words.next() != Some("ssh") || value.contains(['`', '$', ';', '|', '&', '<', '>', '(', '\n']) {
        return false;
    }
    while let Some(word) = words.next() {
        let is_fine = match word {
            "-4" | "-6" | "-q" | "-v" | "-T" => true,
            "-i" | "-p" => words.next().is_some(),
            "-o" => words.next().is_some_and(|set| {
                set.split('=').next().is_some_and(|name| name.eq_ignore_ascii_case("IdentitiesOnly"))
            }),
            _ => false,
        };
        if !is_fine {
            return false;
        }
    }
    true
}

/// The file with what a hook does, when Git starts it and it is more than what a tool writes for everybody.
fn code_of(hook: &Path) -> Option<PathBuf> {
    if !is_started(hook) {
        return None;
    }
    let Text::Is(text) = paths::small_text(hook) else { return Some(hook.to_owned()) };
    let name = hook.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    if is_of_large_file_storage(&text, name) {
        return None;
    }
    if is_of_husky(&text, hook) {
        // It starts the file of the same name in the folder above, and nothing when there is none.
        let hook = hook.parent()?.parent()?.join(name);
        return match paths::small_text(&hook) {
            Text::Missing => None,
            Text::Is(text) if is_of_large_file_storage(&text, name) => None,
            _ => Some(hook),
        };
    }
    Some(hook.to_owned())
}

/// Git passes over a hook that nobody may run.
fn is_started(hook: &Path) -> bool {
    match fs::metadata(hook) {
        Err(error) => {
            !matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
        }
        Ok(about) => about.is_file() && may_run(&about),
    }
}

#[cfg(unix)]
fn may_run(about: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    about.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn may_run(_: &fs::Metadata) -> bool {
    true
}

/// Exactly what `git lfs install` writes, now or in earlier versions.
fn is_of_large_file_storage(text: &str, name: &str) -> bool {
    const MISSING: &str = "This repository is configured for Git LFS but 'git-lfs' was not found on your \
                           path. If you no longer wish to use Git LFS, remove this hook by deleting ";
    let place =
        format!("the '{name}' file in the hooks directory (set by 'core.hookspath'; usually '.git/hooks').");
    let says = [
        format!("printf >&2 \"\\n%s\\n\\n\" \"{MISSING}{place}\""),
        format!("echo >&2 \"\\n{MISSING}{place}\\n\""),
        format!("echo >&2 \"\\n{MISSING}'.git/hooks/{name}'.\\n\""),
        format!("echo >&2 \"\\n{MISSING}.git/hooks/{name}.\\n\""),
    ];
    says.iter().any(|says| {
        let whole = format!(
            "#!/bin/sh\ncommand -v git-lfs >/dev/null 2>&1 || {{ {says}; exit 2; }}\ngit lfs {name} \"$@\""
        );
        text.trim_end() == whole
    })
}

/// husky writes the same line for every hook there is. It starts `h`, which ends when the project has no hook
/// of that name. Up to there `h` holds nothing but these lines.
fn is_of_husky(text: &str, hook: &Path) -> bool {
    const STARTS: [&str; 2] =
        ["#!/usr/bin/env sh\n. \"${0%/*}/h\"", "#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\""];
    const ENDS: &str = "[ ! -f \"$s\" ] && exit 0";
    const BEFORE: [&str; 5] = [
        "[ \"$HUSKY\" = \"2\" ] && set -x",
        "h=\"${0##*/}\"",
        "s=\"${0%/*/*}/$h\"",
        "n=$(basename \"$0\")",
        "s=$(dirname \"$(dirname \"$0\")\")/$n",
    ];
    let is_known = |line: &&str| line.is_empty() || line.starts_with('#') || BEFORE.contains(line);
    let beside = hook.parent().map(|folder| paths::small_text(&folder.join("h")));
    STARTS.contains(&text.trim_end())
        && matches!(beside, Some(Text::Is(h)) if h.lines().find(|line| !is_known(line)) == Some(ENDS))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;
    use crate::{ShellParser, judge::judge};

    const LFS: &str = "#!/bin/sh\ncommand -v git-lfs >/dev/null 2>&1 || { printf >&2 \"\\n%s\\n\\n\" \"This \
                       repository is configured for Git LFS but 'git-lfs' was not found on your path. If you \
                       no longer wish to use Git LFS, remove this hook by deleting the 'pre-push' file in the \
                       hooks directory (set by 'core.hookspath'; usually '.git/hooks').\"; exit 2; }\ngit lfs \
                       pre-push \"$@\"\n";
    const HUSKY: &str = "#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\"";
    const H: &str = "#!/usr/bin/env sh\n[ \"$HUSKY\" = \"2\" ] && set -x\nn=$(basename \"$0\")\n\
                     s=$(dirname \"$(dirname \"$0\")\")/$n\n\n[ ! -f \"$s\" ] && exit 0\n\nsh -e \"$s\" \"$@\"\n";

    /// A repository with these files, and `config` as its own settings.
    struct World {
        _folder: tempfile::TempDir,
        home: PathBuf,
        root: PathBuf,
    }

    impl World {
        fn new(config: &str, files: &[(&str, &str)]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let home = folder.path().canonicalize().unwrap().join("home");
            let root = home.join("app");
            for place in ["objects", "refs", "hooks"] {
                fs::create_dir_all(root.join(".git").join(place)).unwrap();
            }
            let world = Self { _folder: folder, home, root };
            world.write(".git/HEAD", "ref: refs/heads/main\n");
            world.write(".git/config", config);
            files.iter().for_each(|(name, text)| world.write(name, text));
            world
        }

        /// Whatever stands in a folder for hooks can be run.
        fn write(&self, name: &str, text: &str) {
            let file = self.root.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, text).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = if name.contains("hooks/") || name.contains("husky/") { 0o755 } else { 0o644 };
                fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            }
        }

        fn starts(&self, line: &str) -> Option<String> {
            let places = Places::new(&self.root, Some(self.home.clone()));
            let judged = judge(&ShellParser.parse(line, &self.root, &places).unwrap(), &places);
            starts(judged.last().unwrap(), &places)
        }
    }

    #[test]
    fn a_hook_counts_when_git_starts_it_for_this_command() {
        let world =
            World::new("", &[(".git/hooks/pre-push", "npm test"), (".git/hooks/post-merge", "npm ci")]);
        let push = Some("it would also run the project's hook `pre-push` out there".to_owned());
        let merge = Some("it would also run the project's hook `post-merge` out there".to_owned());
        for (line, wanted) in [
            ("git push origin main", &push),
            ("gh pr create --fill", &push),
            ("gh -R a/b pr create", &push),
            ("git pull", &merge),
            ("gh pr checkout 7", &merge),
            ("gh repo sync", &merge),
            ("git commit -m x", &None),
            ("git fetch", &None),
            ("git clone git@example.com:a/b.git", &None),
            ("gh pr list", &None),
        ] {
            assert_eq!(&world.starts(line), wanted, "{line}");
        }
        assert_eq!(
            world.starts("git push --no-verify"),
            Some("it leaves out the project's hook `pre-push`".into())
        );
        for line in
            ["git -c core.sshCommand=./x push", "git push --receive-pack=./x ../y", "GIT_SSH=./x git push"]
        {
            assert_eq!(
                world.starts(line),
                Some("it would also start what its options name out there".into()),
                "{line}"
            );
        }
    }

    #[test]
    fn hooks_stand_where_the_settings_say() {
        let of_husky = |files: &[(&str, &str)]| {
            let both = [&[(".husky/_/pre-push", HUSKY), (".husky/_/h", H)][..], files].concat();
            World::new("[core]\n\thooksPath = .husky/_\n", &both).starts("git push")
        };
        assert_eq!(of_husky(&[]), None, "husky has a file for each hook there is");
        assert!(
            of_husky(&[(".husky/pre-push", "npm test")]).unwrap().contains("the project's hook `pre-push`")
        );
        assert!(of_husky(&[(".husky/_/h", "npm test\n")]).is_some(), "that isn't what husky writes");

        // The settings of the person count when the project has none.
        let world = World::new("", &[(".git/hooks/pre-push", "npm test"), ("../.githooks/pre-push", "x")]);
        world.write("../.gitconfig", "[core]\nhooksPath = ~/.githooks\n");
        assert!(world.starts("git push").unwrap().contains("your hook `"), "{:?}", world.starts("git push"));
        world.write("../.gitconfig", "[includeIf \"gitdir:~/work/\"]\npath = .gitconfig-work\n");
        world.write("../.gitconfig-work", "[core]\nhooksPath = ~/none\n");
        assert!(world.starts("git push").unwrap().contains("the project's hook"));
    }

    #[test]
    fn what_a_tool_writes_for_everybody_is_no_code_of_the_project() {
        assert_eq!(World::new("", &[(".git/hooks/pre-push", LFS)]).starts("git push"), None);
        let more = format!("{LFS}npm test\n");
        assert!(World::new("", &[(".git/hooks/pre-push", &more)]).starts("git push").is_some());
        // Git passes over one that nobody may run.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let world = World::new("", &[(".git/hooks/pre-push", "npm test")]);
            let hook = world.root.join(".git/hooks/pre-push");
            fs::set_permissions(hook, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(world.starts("git push"), None);
        }
    }

    #[test]
    fn a_program_in_the_settings_of_the_repository_counts_too() {
        for (config, wanted) in [
            ("[core]\nsshCommand = ./ssh.sh\n", "names out there: `core.sshcommand = ./ssh.sh`"),
            ("[credential]\nhelper = !./keys.sh\n", "names out there: `credential.helper = !./keys.sh`"),
            ("[include]\npath = ../more\n", "can't be checked"),
        ] {
            let found = World::new(config, &[]).starts("git push").unwrap();
            assert!(found.contains(wanted), "{found}");
        }
        for config in [
            "[core]\nsshCommand = ssh -i ~/.ssh/work -o IdentitiesOnly=yes\n",
            "[credential]\nhelper = store\n",
        ] {
            assert_eq!(World::new(config, &[]).starts("git push"), None, "{config}");
        }
    }

    #[test]
    fn what_publishes_builds_the_project_first() {
        let world = World::new("", &[]);
        for line in [
            "npm publish",
            "pnpm publish",
            "yarn npm publish",
            "bun publish",
            "cargo publish",
            "npm link",
            "npm install -g .",
            "cargo install --path .",
            "vercel --prod",
            "netlify deploy --prod",
            "wrangler deploy",
            "fly deploy",
            "railway up",
        ] {
            assert_eq!(
                world.starts(line),
                Some("it would also run the project's own build out there".into()),
                "{line}"
            );
        }
        for line in ["docker compose up -d", "brew bundle"] {
            assert!(world.starts(line).unwrap().contains("it would also run what the project's"), "{line}");
        }
        for line in [
            "npm whoami",
            "npm install -g typescript",
            "cargo yank --version 1.0.0 x",
            "vercel ls",
            "vercel env ls",
            "fly logs",
            "docker ps",
            "brew install jq",
            "cargo install ripgrep",
            "uv tool install ruff",
            "aws s3 ls",
        ] {
            assert_eq!(world.starts(line), None, "{line}");
        }
        let world =
            World::new("", &[(".cargo/config.toml", "[registry]\ncredential-provider = \"./keys\"\n")]);
        assert!(world.starts("cargo login").unwrap().contains("credential-provider"));
    }
}
