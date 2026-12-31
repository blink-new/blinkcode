use std::path::{Path, PathBuf};

use semver::Version;

use crate::UpdateError;

/// Who put this program here, read from where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The install script, or a person: we may replace it.
    Ours,
    Homebrew,
    /// A package on npm, by one of the programs that install from there.
    Package(Manager, Reach, Name),
    Cargo,
    Nix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

/// For whom a package was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Everywhere,
    /// One project has it among its packages.
    Project,
    /// Started once with `npx` or the like, from a cache.
    Once,
}

/// Both packages hold the same, in the same version. A copy is updated and removed under the name
/// it was installed by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Name {
    /// `blinkcode`
    Plain,
    /// `@blinkdotnew/blinkcode`, the only one with the program in 0.1.0.
    Scoped,
}

impl Name {
    pub fn on_npm(self) -> &'static str {
        match self {
            Self::Plain => "blinkcode",
            Self::Scoped => "@blinkdotnew/blinkcode",
        }
    }
}

/// How the starter of our package on npm was called. pnpm keeps programs in a store that all
/// projects share, so the place of the program doesn't say who installed it.
const STARTER: &str = "BLINKCODE_STARTER";
/// The name of the starter's package. Most package managers put the program beside both.
const PACKAGE: &str = "BLINKCODE_PACKAGE";

/// `program` is the real file, with links followed.
pub fn install_method(program: &Path) -> How {
    let starter = std::env::var_os(STARTER).map(PathBuf::from);
    method_of(program, starter.as_deref(), std::env::var(PACKAGE).ok().as_deref())
}

fn method_of(program: &Path, starter: Option<&Path>, package: Option<&str>) -> How {
    let has_modules = |path: &Path| path.iter().any(|part| part == "node_modules");
    // A copy that no starter has started may have the variables from a program around it.
    let how = match starter.filter(|starter| has_modules(starter) && has_modules(program)) {
        Some(starter) => by_place(starter),
        None => by_place(program),
    };
    match (how, package) {
        (How::Package(manager, reach, _), Some(told)) => {
            let known = [Name::Plain, Name::Scoped].into_iter().find(|name| name.on_npm() == told);
            How::Package(manager, reach, known.unwrap_or(Name::Plain))
        }
        _ => how,
    }
}

fn by_place(program: &Path) -> How {
    let parts: Vec<String> = program.iter().map(|part| part.to_string_lossy().to_lowercase()).collect();
    let has = |name: &str| parts.iter().any(|part| part == name);
    if let Some(at) = parts.iter().position(|part| part == "node_modules") {
        // The folder that holds `node_modules`. A project has its `package.json` there.
        let folder: PathBuf = program.iter().take(at).collect();
        return package(&parts, folder.join("package.json").exists());
    }
    if has("cellar") || has("linuxbrew") {
        How::Homebrew
    } else if has(".cargo") {
        How::Cargo
    } else if parts.windows(2).any(|pair| pair == ["nix", "store"]) {
        How::Nix
    } else {
        How::Ours
    }
}

fn package(parts: &[String], is_project: bool) -> How {
    let is_scoped = parts.windows(2).any(|pair| pair == ["@blinkdotnew", "blinkcode"]);
    let name = if is_scoped { Name::Scoped } else { Name::Plain };
    let (manager, reach) = manager(parts, is_project);
    How::Package(manager, reach, name)
}

fn manager(parts: &[String], is_project: bool) -> (Manager, Reach) {
    let has = |name: &str| parts.iter().any(|part| part == name);
    let starts = |name: &str| parts.iter().any(|part| part.starts_with(name));
    if has("_npx") {
        return (Manager::Npm, Reach::Once);
    }
    if starts("bunx-") {
        return (Manager::Bun, Reach::Once);
    }
    if has("dlx") || starts("dlx-") {
        let is_yarn = has(".yarn") || starts("xfs-");
        return (if is_yarn { Manager::Yarn } else { Manager::Pnpm }, Reach::Once);
    }
    // Bun's folder can have any name, and these two in it are always the same.
    if parts.windows(3).any(|three| three == ["install", "global", "node_modules"]) {
        return (Manager::Bun, Reach::Everywhere);
    }
    // These two keep what is installed everywhere in a project of their own, too.
    if has("global") {
        for (name, manager) in [("pnpm", Manager::Pnpm), ("yarn", Manager::Yarn)] {
            if has(name) {
                return (manager, Reach::Everywhere);
            }
        }
    }
    let manager = match () {
        () if has(".pnpm") => Manager::Pnpm,
        () if has(".yarn") => Manager::Yarn,
        () if has(".bun") => Manager::Bun,
        () => Manager::Npm,
    };
    let reach = if is_project || manager != Manager::Npm { Reach::Project } else { Reach::Everywhere };
    (manager, reach)
}

impl Manager {
    fn name(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "Yarn",
            Self::Bun => "Bun",
        }
    }

    fn add(self, reach: Reach) -> &'static str {
        match (self, reach) {
            (Self::Npm, Reach::Everywhere) => "npm install -g",
            (Self::Pnpm, Reach::Everywhere) => "pnpm add -g",
            (Self::Yarn, Reach::Everywhere) => "yarn global add",
            (Self::Bun, Reach::Everywhere) => "bun add -g",
            (Self::Npm, Reach::Project) => "npm install",
            (Self::Pnpm, Reach::Project) => "pnpm add",
            (Self::Yarn, Reach::Project) => "yarn add",
            (Self::Bun, Reach::Project) => "bun add",
            (Self::Npm, Reach::Once) => "npx",
            (Self::Pnpm, Reach::Once) => "pnpm dlx",
            (Self::Yarn, Reach::Once) => "yarn dlx",
            (Self::Bun, Reach::Once) => "bunx",
        }
    }

    fn remove(self, reach: Reach) -> &'static str {
        match (self, reach) {
            (Self::Npm, Reach::Everywhere) => "npm uninstall -g",
            (Self::Pnpm, Reach::Everywhere) => "pnpm remove -g",
            (Self::Yarn, Reach::Everywhere) => "yarn global remove",
            (Self::Bun, Reach::Everywhere) => "bun remove -g",
            (Self::Npm, _) => "npm uninstall",
            (Self::Pnpm, _) => "pnpm remove",
            (Self::Yarn, _) => "yarn remove",
            (Self::Bun, _) => "bun remove",
        }
    }
}

impl How {
    /// The command that updates it, when a package manager owns it.
    pub fn command(self, version: &Version) -> Option<(&'static str, String)> {
        Some(match self {
            Self::Ours => return None,
            Self::Homebrew => ("Homebrew", "brew upgrade blinkcode".into()),
            Self::Package(manager, reach, name) => {
                (manager.name(), format!("{} {}@{version}", manager.add(reach), name.on_npm()))
            }
            Self::Cargo => (
                "Cargo",
                format!(
                    "cargo install --locked --git https://github.com/blink-new/blinkcode --tag v{version} blinkcode"
                ),
            ),
            Self::Nix => ("Nix", "the way you installed it, such as `nix profile upgrade blinkcode`".into()),
        })
    }

    /// The command that removes it, when a package manager owns it.
    pub fn removal(self) -> Option<(&'static str, String)> {
        Some(match self {
            Self::Ours => return None,
            Self::Homebrew => ("Homebrew", "brew uninstall blinkcode".into()),
            Self::Package(manager, Reach::Once, _) => {
                (manager.name(), "nothing. It was started once and lies in a cache that cleans itself".into())
            }
            Self::Package(manager, reach, name) => {
                (manager.name(), format!("{} {}", manager.remove(reach), name.on_npm()))
            }
            Self::Cargo => ("Cargo", "cargo uninstall blinkcode".into()),
            Self::Nix => ("Nix", "the way you installed it, such as `nix profile remove blinkcode`".into()),
        })
    }

    pub(crate) fn must_be_ours(self, version: &Version) -> Result<(), UpdateError> {
        match self.command(version) {
            None => Ok(()),
            Some((name, command)) => Err(UpdateError::Managed { name, command }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_is_read_from_the_path() {
        for (path, how) in [
            ("/home/a/.local/bin/blinkcode", How::Ours),
            ("/opt/homebrew/Cellar/blinkcode/0.1.0/bin/blinkcode", How::Homebrew),
            ("/home/linuxbrew/.linuxbrew/Cellar/blinkcode/0.1.0/bin/blinkcode", How::Homebrew),
            ("/home/a/.cargo/bin/blinkcode", How::Cargo),
            ("/nix/store/abc-blinkcode/bin/blinkcode", How::Nix),
        ] {
            assert_eq!(install_method(Path::new(path)), how, "{path}");
        }
        assert_eq!(How::Ours.command(&Version::new(1, 0, 0)), None);
        assert_eq!(How::Ours.removal(), None);
    }

    #[test]
    fn the_starter_says_what_the_store_of_pnpm_does_not() {
        let program = Path::new("/home/a/pnpm/store/v11/links/@b/c/0.1.0/22/node_modules/@b/c/bin/blinkcode");
        let everywhere = Path::new("/home/a/pnpm/global/v11/2f/node_modules/@b/c/bin/blinkcode");
        let pnpm = How::Package(Manager::Pnpm, Reach::Everywhere, Name::Plain);
        assert_eq!(method_of(program, Some(everywhere), None), pnpm);
        // The name in PATH with npm, which says nothing, and a copy that isn't from npm at all.
        let npm = Path::new("/usr/lib/node_modules/@b/c/bin/blinkcode");
        assert_eq!(
            method_of(npm, Some(Path::new("/usr/bin/blinkcode")), None),
            How::Package(Manager::Npm, Reach::Everywhere, Name::Plain)
        );
        let own = Path::new("/home/a/.local/bin/blinkcode");
        assert_eq!(method_of(own, Some(everywhere), Some("blinkcode")), How::Ours);
        // Both packages have the program in the same place, and only the starter knows its own name.
        for name in [Name::Plain, Name::Scoped] {
            assert_eq!(
                method_of(program, Some(everywhere), Some(name.on_npm())),
                How::Package(Manager::Pnpm, Reach::Everywhere, name)
            );
        }
    }

    #[test]
    fn each_way_to_install_from_npm_has_its_own_lines() {
        let system = "@blinkdotnew/blinkcode-linux-x64/bin/blinkcode";
        let files = [
            ("blinkcode/bin/blinkcode".to_owned(), "blinkcode"),
            (format!("blinkcode/node_modules/{system}"), "blinkcode"),
            ("@blinkdotnew/blinkcode/bin/blinkcode".to_owned(), "@blinkdotnew/blinkcode"),
            (format!("@blinkdotnew/blinkcode/node_modules/{system}"), "@blinkdotnew/blinkcode"),
        ];
        for (folder, is_project, update, remove) in [
            ("/usr/lib/node_modules", false, "npm install -g", "npm uninstall -g"),
            (
                "/home/a/.nvm/versions/node/v24.1.0/lib/node_modules",
                false,
                "npm install -g",
                "npm uninstall -g",
            ),
            (
                "/home/a/.local/share/pnpm/global/5/.pnpm/x/node_modules",
                true,
                "pnpm add -g",
                "pnpm remove -g",
            ),
            ("/Users/a/Library/pnpm/global/v11/x/node_modules", true, "pnpm add -g", "pnpm remove -g"),
            ("/home/a/.config/yarn/global/node_modules", true, "yarn global add", "yarn global remove"),
            ("/home/a/.bun/install/global/node_modules", true, "bun add -g", "bun remove -g"),
            ("/opt/tools/bun/install/global/node_modules", true, "bun add -g", "bun remove -g"),
            ("/home/a/work/node_modules", true, "npm install", "npm uninstall"),
            ("/home/a/work/node_modules/.pnpm/x/node_modules", true, "pnpm add", "pnpm remove"),
            ("/home/a/work/node_modules/.bun/x/node_modules", true, "bun add", "bun remove"),
            ("/home/a/work/.yarn/unplugged/x/node_modules", false, "yarn add", "yarn remove"),
            ("/home/a/.npm/_npx/0f3a/node_modules", true, "npx", "nothing."),
            (
                "/home/a/.cache/pnpm/dlx/0f3a/x/node_modules/.pnpm/x/node_modules",
                true,
                "pnpm dlx",
                "nothing.",
            ),
            ("/tmp/bunx-501-@blinkdotnew/node_modules", true, "bunx", "nothing."),
            ("/tmp/xfs-1/dlx-2/node_modules", true, "yarn dlx", "nothing."),
        ] {
            for (file, name) in &files {
                let path = format!("{folder}/{file}").to_lowercase();
                let parts: Vec<String> =
                    Path::new(&path).iter().map(|part| part.to_string_lossy().into_owned()).collect();
                let how = package(&parts, is_project);
                let (_, command) = how.command(&Version::new(0, 2, 0)).unwrap();
                assert_eq!(command, format!("{update} {name}@0.2.0"), "{path}");
                let (_, removal) = how.removal().unwrap();
                assert!(removal.starts_with(remove), "{path}: {removal}");
                assert!(remove == "nothing." || removal.ends_with(&format!(" {name}")), "{path}: {removal}");
            }
        }
    }
}
