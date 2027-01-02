//! Files and folders that decide what a computer runs or what an agent may do, and those of keys. The rules ask before a
//! command changes one, and the sandbox keeps them from a command that nobody was asked about.

/// By their names in every folder, in small letters: a question wherever they lie.
pub const ANYWHERE: [&str; 60] = [
    ".git",
    ".blinkcode",
    ".claude",
    ".claude.json",
    ".agents",
    ".codex",
    ".cursor",
    ".gemini",
    ".opencode",
    ".vscode",
    ".idea",
    ".zed",
    ".husky",
    ".mcp.json",
    ".gitconfig",
    ".gitmodules",
    ".gitattributes",
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".bash_aliases",
    ".profile",
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".kshrc",
    ".cshrc",
    ".tcshrc",
    ".login",
    ".inputrc",
    ".envrc",
    ".cargo",
    "rust-toolchain",
    "rust-toolchain.toml",
    ".npmrc",
    ".yarnrc",
    ".yarnrc.yml",
    ".yarn",
    ".pnpmfile.cjs",
    ".mvn",
    ".ripgreprc",
    ".tool-versions",
    ".mise.toml",
    "mise.toml",
    ".python-version",
    ".ruby-version",
    ".node-version",
    "global.json",
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".netrc",
    "launchagents",
    "launchdaemons",
    "autostart",
    "authorized_keys",
];

/// The same for a folder that only means it below another one.
pub const FOLDERS_ANYWHERE: [[&str; 2]; 4] =
    [[".config", "fish"], [".config", "systemd"], [".config", "git"], ["etc", "cron.d"]];

/// What the sandbox keeps in a project: read by programs that then run what it says, or by us to learn what may run.
pub const IN_PROJECTS: [&str; 5] = [".blinkcode", ".claude", ".agents", ".vscode", ".mcp.json"];

/// What it keeps in a home folder, for a session that may write there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InHome {
    /// From the home folder on.
    pub path: &'static str,
    pub kind: Kind,
    /// Whether it has to be this file or folder itself. Where another one is a link, what it leads to is kept.
    pub is_itself: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// What exists of the keys is hidden anyway.
    KeyFile,
    KeyFolder,
}

const fn itself(path: &'static str, kind: Kind) -> InHome {
    InHome { path, kind, is_itself: true }
}

const fn also(path: &'static str, kind: Kind) -> InHome {
    InHome { path, kind, is_itself: false }
}

pub const IN_HOME: &[InHome] = &[
    itself(".bash_profile", Kind::File),
    itself(".bash_login", Kind::File),
    itself(".profile", Kind::File),
    itself(".bash_logout", Kind::File),
    itself(".bashrc", Kind::File),
    itself(".zlogin", Kind::File),
    itself(".zlogout", Kind::File),
    itself(".zprofile", Kind::File),
    itself(".zshenv", Kind::File),
    itself(".zshrc", Kind::File),
    itself(".gitconfig", Kind::File),
    itself(".config/autostart", Kind::Folder),
    itself(".config/fish", Kind::Folder),
    itself(".config/git", Kind::Folder),
    itself(".config/systemd", Kind::Folder),
    itself(".local/share/blinkcode", Kind::Folder),
    #[cfg(target_os = "macos")]
    itself("Library/LaunchAgents", Kind::Folder),
    // More start-up files, and folders that are usually in the `PATH`.
    also(".bash_aliases", Kind::File),
    also(".cargo/bin", Kind::Folder),
    also(".cargo/config.toml", Kind::File),
    also(".cargo/env", Kind::File),
    also(".codex", Kind::Folder),
    also(".config/Code/User", Kind::Folder),
    also(".config/environment.d", Kind::Folder),
    also(".config/nvim", Kind::Folder),
    also(".config/pip", Kind::Folder),
    also(".inputrc", Kind::File),
    also(".local/bin", Kind::Folder),
    also(".local/share/applications", Kind::Folder),
    #[cfg(target_os = "macos")]
    also("Library/Application Support/Code/User", Kind::Folder),
    also(".nvm/nvm.sh", Kind::File),
    also(".pam_environment", Kind::File),
    also(".tmux.conf", Kind::File),
    also(".vim", Kind::Folder),
    also(".vimrc", Kind::File),
    also(".xprofile", Kind::File),
    also("bin", Kind::Folder),
    also(".aws", Kind::KeyFolder),
    also(".docker", Kind::KeyFolder),
    also(".gnupg", Kind::KeyFolder),
    also(".kube", Kind::KeyFolder),
    also(".netrc", Kind::KeyFile),
    also(".npmrc", Kind::KeyFile),
    also(".ssh", Kind::KeyFolder),
];
