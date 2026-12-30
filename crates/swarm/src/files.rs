//! The files of one copy, as a worker's tools see them. Nothing is kept for an undo: the copy is
//! thrown away as a whole, and the person's own files are never reached from here.

use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use blinkcode_api::{FileChange, FileJournal, ToolError};

use crate::Place;

/// A larger file is read or searched in parts.
const LARGEST: u64 = 64 << 20;

/// Lets a worker change what belongs to its task, and only a file as it last read it.
pub struct CopyFiles {
    place: Place,
    seen: Mutex<HashMap<PathBuf, Vec<u8>>>,
}

impl CopyFiles {
    pub fn new(place: Place) -> Self {
        Self { place, seen: Mutex::default() }
    }

    fn full(&self, path: &Path) -> PathBuf {
        let path = if path.is_absolute() { path.to_owned() } else { self.place.cwd.join(path) };
        // One file has one name here, however it was reached. A new one has none yet.
        fs::canonicalize(&path).unwrap_or(path)
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Vec<u8>>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why this change can't be made. Everything is asked before anything is written.
    fn refusal(&self, change: &FileChange) -> Option<String> {
        if let Some(why) = self.place.refuses(&change.path) {
            return Some(why);
        }
        let path = self.full(&change.path);
        match (fs::read(&path), self.seen().get(&path)) {
            (Ok(now), Some(known)) if now == *known => None,
            (Ok(_), Some(_)) => Some("it changed since you read it. Read it again".into()),
            (Ok(_), None) => Some("it exists already. Read it first".into()),
            (Err(error), _) if error.kind() == ErrorKind::NotFound && change.content.is_some() => None,
            (Err(error), _) => Some(error.to_string()),
        }
    }

    fn put(&self, change: FileChange) -> std::io::Result<()> {
        let path = self.full(&change.path);
        let Some(content) = change.content else {
            self.seen().remove(&path);
            return fs::remove_file(path);
        };
        let folder = path.parent().unwrap_or(&self.place.root);
        fs::create_dir_all(folder)?;
        let mut kind = tempfile::Builder::new();
        // What the system gives a new file, and not the private mode of a temporary one.
        #[cfg(unix)]
        kind.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let mut new = kind.tempfile_in(folder)?;
        new.write_all(&content)?;
        if let Ok(about) = fs::metadata(&path) {
            new.as_file().set_permissions(about.permissions())?;
        }
        new.persist(&path)?;
        self.seen().insert(self.full(&path), content);
        Ok(())
    }
}

impl FileJournal for CopyFiles {
    fn read(&self, path: &Path) -> Result<Vec<u8>, ToolError> {
        let failed = |why: String| ToolError::Failed(format!("{}: {why}", path.display()));
        let real = self.full(path);
        let about = fs::metadata(&real).map_err(|error| match error.kind() {
            ErrorKind::NotFound => failed("no such file".into()),
            _ => failed(error.to_string()),
        })?;
        if !about.is_file() {
            return Err(failed("it is no file".into()));
        }
        if about.len() > LARGEST {
            return Err(failed("it is too large to read as a whole; read or search a part of it".into()));
        }
        let content = fs::read(&real).map_err(|error| failed(error.to_string()))?;
        self.seen().insert(real, content.clone());
        Ok(content)
    }

    fn apply(&self, _: &str, changes: Vec<FileChange>) -> Result<(), ToolError> {
        for change in &changes {
            if let Some(why) = self.refusal(change) {
                let name = change.path.display();
                return Err(ToolError::Failed(format!("{name}: {why}. Nothing was changed.")));
            }
        }
        let mut done: Vec<FileChange> = Vec::new();
        for change in changes {
            let path = self.full(&change.path);
            let before = FileChange { path: path.clone(), content: fs::read(&path).ok() };
            if let Err(error) = self.put(change) {
                // All of them, or none.
                for earlier in done.into_iter().rev() {
                    let missing = earlier.content.is_none() && !earlier.path.exists();
                    if !missing {
                        self.put(earlier).ok();
                    }
                }
                return Err(ToolError::Failed(format!("{}: {error}. Nothing was changed.", path.display())));
            }
            done.push(before);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Claim;

    fn change(path: &str, content: Option<&str>) -> FileChange {
        FileChange { path: path.into(), content: content.map(|text| text.as_bytes().to_vec()) }
    }

    fn files(root: &Path) -> CopyFiles {
        let claims = vec![Claim::parse("own/**").unwrap()];
        CopyFiles::new(Place { root: root.to_owned(), cwd: root.to_owned(), claims })
    }

    #[test]
    fn a_worker_changes_only_its_own_files_as_it_knows_them() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir(root.join("own")).unwrap();
        fs::write(root.join("own/a"), "1").unwrap();
        fs::write(root.join("other"), "x").unwrap();
        let files = files(root);
        let error = |changes: Vec<FileChange>| files.apply("c", changes).unwrap_err().to_string();
        assert!(error(vec![change("own/a", Some("2"))]).contains("Read it first"));
        assert_eq!(files.read(Path::new("own/a")).unwrap(), b"1");
        files.apply("c", vec![change("own/a", Some("2")), change("own/new/b", Some("b"))]).unwrap();
        files.apply("c", vec![change("own/a", Some("3")), change("own/new/b", None)]).unwrap();
        assert_eq!(fs::read_to_string(root.join("own/a")).unwrap(), "3");
        assert!(!root.join("own/new/b").exists());
        fs::write(root.join("own/a"), "by a command").unwrap();
        assert!(error(vec![change("own/a", Some("4"))]).contains("changed since you read it"));
        files.read(Path::new("other")).unwrap();
        // One of two is refused, so neither is written.
        assert!(
            error(vec![change("own/c", Some("c")), change("other", Some("y"))]).contains("doesn't belong")
        );
        assert!(!root.join("own/c").exists());
    }

    /// The second change can't be made, though nothing spoke against it before.
    #[test]
    fn a_change_that_fails_leaves_everything_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir(root.join("own")).unwrap();
        fs::write(root.join("own/a"), "1").unwrap();
        let files = files(root);
        files.read(Path::new("own/a")).unwrap();
        let too_long = format!("own/{}", "x".repeat(300));
        let both = [("own/a", "2"), ("own/new", "n")].map(|(name, text)| change(name, Some(text)));
        let all = both.into_iter().chain([change(&too_long, Some("3"))]).collect();
        let error = files.apply("c", all).unwrap_err().to_string();
        assert!(error.contains("Nothing was changed"), "{error}");
        let left: Vec<_> = fs::read_dir(root.join("own")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["a"]);
        assert_eq!(fs::read_to_string(root.join("own/a")).unwrap(), "1");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_stays_a_program_and_a_new_file_can_be_read_by_all() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir(root.join("own")).unwrap();
        fs::write(root.join("own/run"), "1").unwrap();
        fs::set_permissions(root.join("own/run"), fs::Permissions::from_mode(0o755)).unwrap();
        let files = files(root);
        files.read(Path::new("own/run")).unwrap();
        files.apply("c", vec![change("own/run", Some("2")), change("own/new", Some("n"))]).unwrap();
        let mode = |name: &str| fs::metadata(root.join(name)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode("own/run"), 0o755);
        fs::write(root.join("own/usual"), "").unwrap();
        assert_eq!(mode("own/new"), mode("own/usual"));
    }
}
