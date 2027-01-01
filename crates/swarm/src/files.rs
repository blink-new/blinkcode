//! The files of one copy, as a worker's tools see them. Nothing is kept for an undo: the copy is
//! thrown away as a whole, and the person's own files are never reached from here.

use std::{
    collections::HashMap,
    fs::File,
    io::{self, ErrorKind, Read, Seek},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use blinkcode_api::{FileChange, FileJournal, ToolError};

use crate::{
    Place,
    folder::{Folder, Found},
};

/// A larger file is read or searched in parts.
const LARGEST: u64 = 64 << 20;

/// Lets a worker change what belongs to its task, and only a file as it last read it.
pub struct CopyFiles {
    place: Place,
    /// By where they really are in the copy: one file has one name here, however it was reached.
    seen: Mutex<HashMap<PathBuf, Vec<u8>>>,
}

/// One file of a change, seen from the root of the copy.
struct Step {
    at: PathBuf,
    before: Option<Found>,
    after: Option<Vec<u8>>,
}

impl CopyFiles {
    pub fn new(place: Place) -> Self {
        Self { place, seen: Mutex::default() }
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Vec<u8>>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The change with what stands there now, or why it can't be made. Everything is asked before
    /// anything is written.
    fn step(&self, change: FileChange) -> Result<Step, String> {
        let at = self.place.own(&change.path)?;
        let before = self.now(&at).map_err(|error| error.to_string())?;
        match (&before, self.seen().get(&at)) {
            (Some((now, _)), Some(known)) if now == known => {}
            (Some(_), Some(_)) => return Err("it changed since you read it. Read it again".into()),
            (Some(_), None) => return Err("it exists already. Read it first".into()),
            (None, _) if change.content.is_some() => {}
            (None, _) => return Err("there is no such file".into()),
        }
        Ok(Step { at, before, after: change.content })
    }

    fn folder_of<'a>(&self, at: &'a Path, make: bool) -> io::Result<(Folder, &'a std::ffi::OsStr)> {
        let name = at.file_name().ok_or(ErrorKind::IsADirectory)?;
        Ok((Folder::open(&self.place.root, at.parent().unwrap_or(Path::new("")), make)?, name))
    }

    fn now(&self, at: &Path) -> io::Result<Option<Found>> {
        match self.folder_of(at, false).and_then(|(folder, name)| folder.read(name)) {
            Ok(found) => Ok(Some(found)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn put(&self, step: &Step) -> io::Result<()> {
        let (folder, name) = self.folder_of(&step.at, step.after.is_some())?;
        let Some(content) = &step.after else {
            self.seen().remove(&step.at);
            return folder.remove(name);
        };
        folder.put(name, content, step.before.as_ref().map(|(_, may)| may.clone()))?;
        self.seen().insert(step.at.clone(), content.clone());
        Ok(())
    }

    fn take_back(&self, step: Step) {
        let after = step.before.as_ref().map(|(content, _)| content.clone());
        self.put(&Step { after, ..step }).ok();
    }
}

impl FileJournal for CopyFiles {
    fn read(&self, real: &Path, mut file: &File) -> Result<Vec<u8>, ToolError> {
        let failed = |why: &str| ToolError::Failed(format!("{}: {why}", real.display()));
        let broken = |error: io::Error| failed(&error.to_string());
        let about = file.metadata().map_err(broken)?;
        if !about.is_file() {
            return Err(failed("it is no file"));
        }
        if about.len() > LARGEST {
            return Err(failed("it is too large to read as a whole; read or search a part of it"));
        }
        let mut content = Vec::new();
        file.rewind().and_then(|()| file.take(LARGEST).read_to_end(&mut content)).map_err(broken)?;
        // What lies outside the copy can be read, and never changed.
        if let Some(at) = self.place.inside(real) {
            self.seen().insert(at, content.clone());
        }
        Ok(content)
    }

    fn apply(&self, _: &str, changes: Vec<FileChange>) -> Result<(), ToolError> {
        let failed = |path: &Path, why: &str| {
            ToolError::Failed(format!("{}: {why}. Nothing was changed.", path.display()))
        };
        let step = |change: FileChange| {
            let path = change.path.clone();
            self.step(change).map_err(|why| failed(&path, &why))
        };
        let steps: Vec<Step> = changes.into_iter().map(step).collect::<Result<_, _>>()?;
        let mut done: Vec<Step> = Vec::new();
        for step in steps {
            if let Err(error) = self.put(&step) {
                // All of them, or none.
                done.into_iter().rev().for_each(|earlier| self.take_back(earlier));
                return Err(failed(&step.at, &error.to_string()));
            }
            done.push(step);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::Claim;

    fn change(path: &str, content: Option<&str>) -> FileChange {
        FileChange { path: path.into(), content: content.map(|text| text.as_bytes().to_vec()) }
    }

    fn files(root: &Path) -> CopyFiles {
        let claims = vec![Claim::parse("own/**").unwrap()];
        CopyFiles::new(Place { root: root.to_owned(), cwd: root.to_owned(), claims })
    }

    fn read(files: &CopyFiles, name: &str) -> Vec<u8> {
        let path = files.place.cwd.join(name);
        files.read(&path, &File::open(&path).unwrap()).unwrap()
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
        assert_eq!(read(&files, "own/a"), b"1");
        files.apply("c", vec![change("own/a", Some("2")), change("own/new/b", Some("b"))]).unwrap();
        files.apply("c", vec![change("own/a", Some("3")), change("own/new/b", None)]).unwrap();
        assert_eq!(fs::read_to_string(root.join("own/a")).unwrap(), "3");
        assert!(!root.join("own/new/b").exists());
        fs::write(root.join("own/a"), "by a command").unwrap();
        assert!(error(vec![change("own/a", Some("4"))]).contains("changed since you read it"));
        read(&files, "other");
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
        read(&files, "own/a");
        // The last one needs a folder where the one before it has made a file.
        let all = [("own/a", "2"), ("own/new", "n"), ("own/new/below", "3")];
        let all = all.map(|(name, text)| change(name, Some(text))).to_vec();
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
        read(&files, "own/run");
        files.apply("c", vec![change("own/run", Some("2")), change("own/new", Some("n"))]).unwrap();
        let mode = |name: &str| fs::metadata(root.join(name)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode("own/run"), 0o755);
        fs::write(root.join("own/usual"), "").unwrap();
        assert_eq!(mode("own/new"), mode("own/usual"));
    }

    /// AGENT-155: a second name of the person's file, made by a command, is a file of the worker's own
    /// after an edit. Theirs stays as it was.
    #[test]
    fn an_edit_never_goes_through_a_hard_link() {
        let all = tempfile::tempdir().unwrap();
        let root = all.path().join("copy");
        fs::create_dir_all(root.join("own")).unwrap();
        fs::write(all.path().join("theirs"), "1").unwrap();
        fs::hard_link(all.path().join("theirs"), root.join("own/a")).unwrap();
        let files = files(&root.canonicalize().unwrap());
        read(&files, "own/a");
        // The last one fails, so the first is taken back, and that goes over no link either.
        let all_of_them = [("own/a", "2"), ("own/new", "n"), ("own/new/below", "3")];
        let all_of_them = all_of_them.map(|(name, text)| change(name, Some(text))).to_vec();
        files.apply("c", all_of_them).unwrap_err();
        files.apply("c", vec![change("own/a", Some("2"))]).unwrap();
        assert_eq!(fs::read_to_string(root.join("own/a")).unwrap(), "2");
        assert_eq!(fs::read_to_string(all.path().join("theirs")).unwrap(), "1");
    }

    /// AGENT-155: a command of the worker turns its folder into a link to the person's, again and
    /// again, while the worker writes. Whatever it hits, nothing arrives over there.
    #[cfg(unix)]
    #[test]
    fn no_folder_that_became_a_link_leads_a_change_out_of_the_copy() {
        use std::{os::unix::fs::symlink, sync::atomic::AtomicBool, sync::atomic::Ordering::Relaxed};
        let all = tempfile::tempdir().unwrap();
        let (root, theirs) = (all.path().join("copy"), all.path().join("project"));
        for folder in [root.join("own/deep"), theirs.join("deep")] {
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("a"), "theirs").unwrap();
        }
        let files = files(&root.canonicalize().unwrap());
        let (own, aside, stop) = (root.join("own"), root.join("aside"), AtomicBool::new(false));
        let mut written = 0;
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !stop.load(Relaxed) {
                    fs::rename(&own, &aside).ok();
                    symlink(&theirs, &own).ok();
                    fs::remove_file(&own).ok();
                    // The worker may have made a new one meanwhile.
                    fs::remove_dir_all(&own).ok();
                    fs::rename(&aside, &own).ok();
                }
            });
            for n in 0..3_000 {
                let new = change(&format!("own/deep/new{n}"), Some("x"));
                written += usize::from(files.apply("c", vec![new]).is_ok());
                files.apply("c", vec![change("own/deep/a", None)]).ok();
            }
            stop.store(true, Relaxed);
        });
        let left: Vec<_> =
            fs::read_dir(theirs.join("deep")).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["a"], "{written} were written");
        assert!(written > 0);
    }
}
