//! Folders that are too much to be one project: the home folder, those above it, and those in it where
//! programs keep their settings. What starts by itself lies there, and every other project. So a command
//! changes nothing there without a yes, unless the person has named the folder in the settings.

use std::path::{Component, Path, PathBuf};

use blinkcode_api::holds_a_home;
use blinkcode_config::Config;

/// Too much even when they are a repository, as with settings that somebody keeps under Git.
const SHARED: [&str; 6] = [".config", ".local", ".local/bin", ".local/share", "bin", "Library"];
/// The person's own documents, though macOS keeps them in `Library`.
const DRIVES: [&str; 2] = ["Library/Mobile Documents", "Library/CloudStorage"];

/// The home folders of whoever runs this: the one that tools go by, and the one the system has on file.
pub fn homes(config: &Config) -> Vec<PathBuf> {
    let home = config.paths().home.clone();
    #[cfg(unix)]
    let all = home.into_iter().chain(blinkcode_sandbox::homes());
    #[cfg(not(unix))]
    let all = home.into_iter();
    all.map(|home| home.canonicalize().unwrap_or(home)).collect()
}

/// `project` and `homes` are the real ones.
pub fn is_too_wide(project: &Path, homes: &[PathBuf]) -> bool {
    holds_a_home(project)
        || homes.iter().any(|home| home.starts_with(project) || holds_settings(project, home))
}

/// Whether a folder that the agent makes can become its project. None that programs look into by themselves, and
/// none in a project that is there already: what lies there belongs to that one. `programs` are the folders of the
/// `PATH`: none of those, none around one and none in one.
#[cfg_attr(not(unix), allow(dead_code, reason = "none counts there"))]
pub fn may_be_a_new_project(folder: &Path, homes: &[PathBuf], programs: &[PathBuf]) -> bool {
    const FOR_PROGRAMS: [&str; 3] = ["bin", "library", "node_modules"];
    const PROJECT: [&str; 7] =
        [".git", "package.json", "Cargo.toml", "pyproject.toml", "go.mod", "Gemfile", "composer.json"];
    let is_in = |home: &PathBuf| {
        let Ok(inside) = folder.strip_prefix(home) else { return false };
        let names: Vec<String> = inside.iter().map(|name| name.to_string_lossy().to_lowercase()).collect();
        let is_plain = |name: &String| !name.starts_with('.') && name != "node_modules";
        let around = folder.ancestors().skip(1).take_while(|around| *around != home);
        names.first().is_some_and(|first| !FOR_PROGRAMS.contains(&first.as_str()))
            && names.iter().all(is_plain)
            && !around.into_iter().any(|around| PROJECT.iter().any(|mark| around.join(mark).exists()))
    };
    // Some disks take capital letters for small ones.
    let small = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let new = small(folder);
    let is_for_programs = programs
        .iter()
        .map(|place| small(place))
        .any(|place| place.starts_with(&new) || new.starts_with(&place));
    !is_for_programs && homes.iter().any(is_in)
}

fn holds_settings(project: &Path, home: &Path) -> bool {
    let Ok(inside) = project.strip_prefix(home) else { return false };
    let Some(Component::Normal(first)) = inside.components().next() else { return false };
    let is_for_programs = first.to_string_lossy().starts_with('.') || first == "bin" || first == "Library";
    let is_own = project.join(".git").exists() || DRIVES.iter().any(|drive| inside.starts_with(drive));
    SHARED.iter().any(|shared| inside == Path::new(shared)) || is_for_programs && !is_own
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_what_is_above_it_and_its_settings_are_too_wide() {
        let disk = tempfile::tempdir().unwrap();
        let home = disk.path().canonicalize().unwrap().join("users/me");
        for repository in [".config", ".dotfiles", ".config/nvim", "bin", "code/app", ""] {
            std::fs::create_dir_all(home.join(repository).join(".git")).unwrap();
        }
        let homes = [home.clone()];
        let is_wide = |place: &str| is_too_wide(&home.join(place), &homes);
        for place in [
            "",
            ".config",
            ".config/fish",
            ".local",
            ".local/bin",
            ".local/share",
            ".local/share/x",
            ".ssh",
            ".cargo",
            ".cargo/bin",
            "bin",
            "Library",
            "Library/LaunchAgents",
        ] {
            assert!(is_wide(place), "{place}");
        }
        for above in home.ancestors() {
            assert!(is_too_wide(above, &homes), "{}", above.display());
        }
        for place in [
            "code/app",
            "code",
            "Downloads",
            "Desktop/x",
            "Documents/.drafts",
            ".dotfiles",
            ".config/nvim",
            "Library/Mobile Documents/com~apple~CloudDocs/Letters",
            "binary",
        ] {
            assert!(!is_wide(place), "{place}");
        }
        assert!(
            !is_too_wide(&home.with_file_name("me2"), &homes) && !is_too_wide(Path::new("/srv/app"), &homes)
        );
        assert!(is_too_wide(Path::new("/"), &[]), "the whole disk, whoever has no home");
        assert!(is_too_wide(Path::new("/home"), &["/root".into()]), "the homes of others");
    }
}
