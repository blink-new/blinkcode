//! Stands in for the change journal until undo is part of the program. It keeps the promise
//! tools depend on: a file is replaced whole, and never when it changed since it was read.

use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use blinkcode_api::{FileChange, FileJournal, ToolError};

#[derive(Default)]
pub struct PlainFiles {
    /// The version of each file the agent knows.
    known: Mutex<HashMap<PathBuf, u64>>,
}

impl PlainFiles {
    fn known(&self) -> MutexGuard<'_, HashMap<PathBuf, u64>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl FileJournal for PlainFiles {
    fn read(&self, path: &Path) -> Result<Vec<u8>, ToolError> {
        let content = fs::read(path).map_err(|error| failed("read", path, &error))?;
        self.known().insert(path.to_path_buf(), version(&content));
        Ok(content)
    }

    fn apply(&self, _: &str, changes: Vec<FileChange>) -> Result<(), ToolError> {
        let mut known = self.known();
        // Everything is checked before anything is touched.
        for change in &changes {
            let path = &change.path;
            match (fs::read(path), known.get(path)) {
                (Ok(now), Some(seen)) if version(&now) == *seen => {}
                (Err(error), None) if error.kind() == ErrorKind::NotFound => {}
                (Ok(_), None) => {
                    let name = path.display();
                    return Err(ToolError::Failed(format!("{name} exists. Read it before you change it.")));
                }
                _ => {
                    let name = path.display();
                    return Err(ToolError::Failed(format!(
                        "{name} changed since you read it. Read it again."
                    )));
                }
            }
        }
        for FileChange { path, content } in changes {
            match content {
                Some(content) => {
                    replace(&path, &content).map_err(|error| failed("write", &path, &error))?;
                    known.insert(path, version(&content));
                }
                None => {
                    fs::remove_file(&path).map_err(|error| failed("delete", &path, &error))?;
                    known.remove(&path);
                }
            }
        }
        Ok(())
    }
}

/// Writes beside the file and moves the result over it. A link stays a link.
fn replace(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let folder = target.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(content)?;
    match fs::metadata(&target) {
        Ok(before) => file.as_file().set_permissions(before.permissions())?,
        #[cfg(unix)]
        Err(_) => {
            use std::os::unix::fs::PermissionsExt;
            file.as_file().set_permissions(fs::Permissions::from_mode(0o644))?;
        }
        #[cfg(not(unix))]
        Err(_) => {}
    }
    file.persist(&target)?;
    Ok(())
}

fn version(content: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

fn failed(what: &str, path: &Path, error: &std::io::Error) -> ToolError {
    ToolError::Failed(format!("Could not {what} {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &Path, content: &str) -> Vec<FileChange> {
        vec![FileChange { path: path.into(), content: Some(content.into()) }]
    }

    #[test]
    fn a_file_is_changed_only_as_it_was_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a/b.txt");
        let files = PlainFiles::default();
        files.apply("1", change(&path, "one")).unwrap();
        files.apply("2", change(&path, "two")).unwrap();
        fs::write(&path, "by somebody else").unwrap();
        assert!(files.apply("3", change(&path, "three")).is_err());
        files.read(&path).unwrap();
        files.apply("4", change(&path, "four")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "four");
        assert!(PlainFiles::default().apply("5", change(&path, "five")).is_err(), "it was never read");
        files.apply("6", vec![FileChange { path: path.clone(), content: None }]).unwrap();
        assert!(!path.exists());
    }
}
