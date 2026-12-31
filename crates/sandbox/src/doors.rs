//! On macOS a proxy listens on one of a few ports, and a command may connect to one of them for as
//! long as it runs. A server can outlive its session, and then the port is free again. So a note
//! says which process group knows which port, and no session takes one that is still known.

use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

/// Goes with its command. One that is left behind goes when somebody looks and nothing runs any more.
#[derive(Debug)]
pub struct Note {
    file: PathBuf,
    group: i32,
}

impl Note {
    pub fn new(folder: &Path, port: u16, group: i32) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let file = folder.join(format!("{port}-{group}"));
        std::fs::write(&file, "")?;
        Ok(Self { file, group })
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        if !runs(self.group) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// The ports that a command still may connect to.
pub fn still_known(folder: &Path) -> BTreeSet<u16> {
    let notes = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut known = BTreeSet::new();
    for note in notes {
        let name = note.file_name();
        let parts = name.to_str().and_then(|name| name.split_once('-'));
        let Some((Ok(port), Ok(group))) = parts.map(|(port, group)| (port.parse(), group.parse())) else {
            continue;
        };
        if runs(group) {
            known.insert(port);
        } else {
            let _ = std::fs::remove_file(note.path());
        }
    }
    known
}

/// Whether anything is left of a process group. Its number can belong to others by now, and then a
/// port rests a little longer.
fn runs(group: i32) -> bool {
    // SAFETY: signal 0 only asks.
    group > 1
        && (unsafe { libc::kill(-group, 0) } == 0
            || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt;

    use super::*;

    #[test]
    fn a_port_rests_as_long_as_somebody_knows_it() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("doors");
        assert!(still_known(&folder).is_empty());
        let start = || std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        let end = |mut child: std::process::Child| {
            child.kill().unwrap();
            child.wait().unwrap();
        };
        let (left, ends) = (start(), start());
        let note = |port, child: &std::process::Child| Note::new(&folder, port, child.id() as i32).unwrap();
        let (of_left, of_ends) = (note(42_600, &left), note(42_601, &ends));
        std::fs::write(folder.join("something else"), "").unwrap();
        assert_eq!(still_known(&folder), [42_600, 42_601].into());
        // The session is over, and one of the two goes on.
        end(ends);
        drop((of_left, of_ends));
        assert_eq!(still_known(&folder), [42_600].into());
        end(left);
        assert!(still_known(&folder).is_empty());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "only what isn't ours is left");
    }
}
