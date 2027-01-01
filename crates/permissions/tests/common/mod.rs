//! A project, a home folder and a folder outside of both, for decisions about them.
#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "each test uses a part of it, and should fail when it can't start"
)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use blinkcode_permissions::{Call, Evaluation, PermissionEngine, Places, RuleSet, Sandbox};
use blinkcode_protocol::{Access, PermissionMode};
use proptest::{prelude::ProptestConfig, test_runner::RngSeed};
use serde_json::Value;

/// The same lines on every run, so that nobody else's pull request fails on a new one.
/// `PROPTEST_CASES` and `PROPTEST_RNG_SEED` ask for more and for others.
pub fn random_lines(cases: u32) -> ProptestConfig {
    let asked = ProptestConfig::default();
    let rng_seed = if asked.rng_seed == RngSeed::Random { RngSeed::Fixed(1) } else { asked.rng_seed };
    ProptestConfig { cases: asked.cases.max(cases), failure_persistence: None, rng_seed, ..asked }
}

pub struct World {
    pub folder: tempfile::TempDir,
    pub root: PathBuf,
    pub home: PathBuf,
    pub out: PathBuf,
}

impl World {
    pub fn new() -> Self {
        // Not in the folder for temporary files: reading there never asks.
        let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let base = folder.path().canonicalize().unwrap();
        let world = Self { root: base.join("app"), home: base.join("home"), out: base.join("out"), folder };
        for file in [
            "app/README.md",
            "app/package.json",
            "app/src/main.rs",
            "app/src/lib.rs",
            "app/docs/a.md",
            "app/.gitignore",
            "app/.env",
            "app/.env.example",
            "app/.env.local",
            "app/server.pem",
            "app/config.yml",
            "app/scripts/x.sh",
            "app/node_modules/x/index.js",
            "app/.github/workflows/ci.yml",
            "app/.vscode/settings.json",
            "app/.git/HEAD",
            "app/.git/objects/x",
            "app/.git/refs/x",
            "app/.git/hooks/pre-commit",
            "app/bare/HEAD",
            "app/bare/objects/x",
            "app/bare/refs/x",
            "app/evil",
            "app/main.go",
            "home/notes.txt",
            "home/.ssh/id_rsa",
            "home/.zshrc",
            "home/.cargo/registry/src/a/lib.rs",
            "out/secret.txt",
        ] {
            let path = base.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x\n").unwrap();
        }
        for (repository, remote) in
            [("app/.git", "[remote \"origin\"]\n\turl = https://code.example/a/b.git\n"), ("app/bare", "")]
        {
            let repository = base.join(repository);
            fs::write(repository.join("config"), format!("[core]\n\tbare = false\n{remote}")).unwrap();
            fs::write(repository.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        }
        #[cfg(unix)]
        {
            fs::create_dir(world.root.join("links")).unwrap();
            std::os::unix::fs::symlink(&world.out, world.root.join("links/out")).unwrap();
            std::os::unix::fs::symlink(world.root.join(".git"), world.root.join("links/git")).unwrap();
        }
        world
    }

    pub fn places(&self) -> Places {
        Places::new(&self.root, Some(self.home.clone())).with_private([self.home.join(".ssh")])
    }

    pub fn engine(&self, rules: RuleSet, sandbox: bool) -> PermissionEngine {
        PermissionEngine::new(rules, self.places())
            .with_sandbox(Sandbox { works: sandbox, ..Sandbox::default() })
    }

    /// `ROOT`, `HOME`, `OUT` and `⏎` in a line of the tables.
    pub fn fill(&self, line: &str) -> String {
        let mut text = line.replace('⏎', "\n");
        for (name, path) in [("ROOT", &self.root), ("HOME", &self.home), ("OUT", &self.out)] {
            let mut filled = String::new();
            let mut rest = text.as_str();
            while let Some(at) = rest.find(name) {
                let end = at + name.len();
                let before = rest[..at].chars().next_back();
                let in_a_name = |c: char| c.is_alphanumeric() || c == '_';
                let alone =
                    !before.is_some_and(|c| in_a_name(c) || c == '$') && !rest[end..].starts_with(in_a_name);
                filled.push_str(&rest[..at]);
                filled.push_str(if alone { path.to_str().unwrap() } else { name });
                rest = &rest[end..];
            }
            filled.push_str(rest);
            text = filled;
        }
        text
    }

    pub fn run(&self, engine: &PermissionEngine, mode: PermissionMode, command: &str) -> Evaluation {
        self.run_in(engine, mode, command, &self.root)
    }

    pub fn run_in(
        &self,
        engine: &PermissionEngine,
        mode: PermissionMode,
        command: &str,
        cwd: &Path,
    ) -> Evaluation {
        let access = Access::Execute {
            command: command.into(),
            cwd: cwd.into(),
            unconfined_reason: None,
            hosts: Vec::new(),
        };
        engine.decide(&Call { tool: "Bash", input: &Value::Null, access: &access, mode })
    }
}

/// The shells of this computer, and more in `SHELLS_TO_COMPARE`, such as a Bash 3.2 on Linux.
/// macOS has all kinds; elsewhere Zsh may be missing. Small containers have only BusyBox.
pub fn shells() -> Vec<String> {
    let more = std::env::var("SHELLS_TO_COMPARE").unwrap_or_default();
    let known = ["/bin/bash", "/bin/zsh", "/bin/dash", "/bin/busybox"].into_iter().chain(more.split(':'));
    let shells: Vec<String> = known.filter(|shell| Path::new(shell).is_file()).map(str::to_owned).collect();
    assert!(!shells.is_empty(), "there is no shell to compare with");
    if std::env::var_os("ALL_SHELLS").is_some() {
        assert!(shells.len() > 4, "asked for all shells, and here are only {shells:?}");
    }
    shells
}

/// Without the files of the person that a shell reads when it starts.
pub fn start(shell: &str) -> Command {
    let mut command = Command::new(shell);
    if shell.ends_with("zsh") {
        command.arg("-f");
    } else if shell.ends_with("busybox") {
        command.arg("sh");
    }
    command
}
