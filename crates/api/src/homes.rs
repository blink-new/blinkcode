//! Folders that hold the whole life of a person, not a project.

use std::path::{Path, PathBuf};

/// Whether this is a home folder, or one that holds homes, such as `/` or `/Users`. Nothing of ours goes
/// through such a folder by itself: it can hold millions of files, and on a Mac the system asks the person
/// for each of their documents, pictures and downloads that a program looks into.
pub fn holds_a_home(folder: &Path) -> bool {
    let own = ["HOME", "USERPROFILE"].into_iter().filter_map(std::env::var_os).map(PathBuf::from);
    holds_one_of(folder, own.filter(|home| home.is_absolute()))
}

fn holds_one_of(folder: &Path, homes: impl Iterator<Item = PathBuf>) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let folder = real(folder);
    folder.parent().is_none()
        // On a Mac `/home` is a link.
        || ["/home", "/Users"].iter().any(|all| folder == real(Path::new(all)))
        || homes.into_iter().any(|home| real(&home).starts_with(&folder))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a panic is a failed test")]
mod tests {
    use super::*;

    #[test]
    fn a_project_in_a_home_is_none() {
        let place = tempfile::tempdir().unwrap();
        let home = place.path().join("homes/me");
        std::fs::create_dir_all(home.join("work/app")).unwrap();
        let holds = |folder: &Path| holds_one_of(folder, [home.clone()].into_iter());
        assert!(holds(&home) && holds(&place.path().join("homes")) && holds(place.path()));
        assert!(holds(place.path().ancestors().last().unwrap()), "the whole disk");
        assert!(!holds(&home.join("work")) && !holds(&home.join("work/app")));
        #[cfg(unix)]
        {
            let link = place.path().join("link");
            std::os::unix::fs::symlink(&home, &link).unwrap();
            assert!(holds(&link), "by any name");
        }
    }
}
