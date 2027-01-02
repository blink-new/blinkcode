//! Which folder a session belongs to, also after the folder has moved.

use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[cfg(unix)]
use blinkcode_config::OnDisk;
use serde::{Deserialize, Serialize};

use crate::{Result, StoreError, fsio};

/// A folder name such as `web-app-3f9a2c1b`. It stays the same when the project moves.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProjectId(pub(crate) String);

impl ProjectId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// From the name of a folder in `sessions/`, such as a setting or a script may hold it.
    pub fn from_folder_name(name: &str) -> Self {
        Self(name.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    /// The real path of the folder.
    pub path: PathBuf,
    /// The same folder was here before. Certain: it is the same folder on the same disk.
    /// Ask before a session that began there runs anything here.
    pub moved_from: Option<PathBuf>,
    /// Projects whose folder is gone and which look like this one (the same Git remote).
    /// Ask, then call [`Store::adopt`](crate::Store::adopt).
    pub maybe_moved_from: Vec<(ProjectId, PathBuf)>,
}

/// `project.json`, beside the sessions of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    path: String,
    /// The folder itself, whatever it is called. Absent where the system can't tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote: Option<String>,
    /// Where it was before, for the question about moving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    moved_from: Option<String>,
}

const FILE: &str = "project.json";

/// Find the project of a folder. Writes nothing for a folder that has no sessions.
pub(crate) fn find(sessions: &Path, folder: &Path) -> Result<Project> {
    find_with(sessions, folder, &|id| try_to_read(sessions, id))
}

/// `look` gives what the file of a project says at that moment. Another program can write it between two looks.
fn find_with(
    sessions: &Path,
    folder: &Path,
    look: &dyn Fn(&ProjectId) -> io::Result<Option<Known>>,
) -> Result<Project> {
    let path = real(folder).map_err(StoreError::io(folder))?;
    let here =
        Known { path: name_of(&path), folder: identity(&path), remote: git_remote(&path), moved_from: None };
    let first = id_for(&path, 0);
    let found = |id: ProjectId, known: Known| Project {
        id,
        path: path.clone(),
        moved_from: known.moved_from.map(PathBuf::from),
        maybe_moved_from: Vec::new(),
    };
    // Static programs up to 0.1.3 couldn't tell when a folder was made. Written down now, it is found after a move.
    let complete = |id: &ProjectId, mut known: Known| {
        if known.folder.is_none() && here.folder.is_some() {
            known.folder.clone_from(&here.folder);
            // The next one that looks tries it again.
            let _ = write(sessions, id, &known);
        }
        known
    };
    // Without an answer this folder would pass for a new project, and its sessions would be gone.
    let look_at = |id: &ProjectId| look(id).map_err(StoreError::io(sessions.join(&id.0).join(FILE)));
    let named_so = look_at(&first)?;
    if let Some(known) = named_so.filter(|known| known.path == here.path) {
        let known = complete(&first, known);
        return Ok(found(first, known));
    }

    let mut maybe = Vec::new();
    let all = try_folders(sessions).map_err(StoreError::io(sessions))?;
    let all = all.into_iter().filter_map(|id| Some((id.clone(), look(&id).ok()??)));
    for (id, known) in all {
        if known.path == here.path {
            let known = complete(&id, known);
            return Ok(found(id, known));
        }
        let same_folder = known.folder.is_some() && known.folder == here.folder;
        if same_folder {
            let moved = !Path::new(&known.path).exists();
            let moved_from = if moved { Some(known.path.clone()) } else { None };
            let now = Known { moved_from, ..here.clone() };
            // Another name for a folder that is still there, such as a second mount of it,
            // is the same project and hasn't moved.
            if moved {
                // The next one that looks tries it again.
                let _ = write(sessions, &id, &now);
            }
            return Ok(found(id, now));
        }
        if known.remote.is_some() && known.remote == here.remote && !Path::new(&known.path).exists() {
            maybe.push((id, PathBuf::from(known.path)));
        }
    }
    // The name may be taken by a project that has moved away from here. One with our own path isn't taken: another
    // program has begun here since the first look, and with the next name its sessions and ours would part.
    let mut n = 0;
    loop {
        let id = id_for(&path, n);
        match look_at(&id)? {
            None => return Ok(Project { id, path, moved_from: None, maybe_moved_from: maybe }),
            Some(known) if known.path == here.path => {
                let known = complete(&id, known);
                return Ok(found(id, known));
            }
            Some(_) => n += 1,
        }
    }
}

/// Remember where a project is, once there is a session in it.
pub(crate) fn remember(sessions: &Path, project: &Project) -> Result<()> {
    if read(sessions, &project.id).is_some() {
        return Ok(());
    }
    let path = &project.path;
    let known =
        Known { path: name_of(path), folder: identity(path), remote: git_remote(path), moved_from: None };
    write(sessions, &project.id, &known)
}

/// The person says that `old` is now `folder`.
pub(crate) fn adopt(sessions: &Path, old: &ProjectId, folder: &Path) -> Result<Project> {
    let before = read(sessions, old).ok_or_else(|| StoreError::NoSuchProject(old.0.clone()))?;
    let path = real(folder).map_err(StoreError::io(folder))?;
    let known = Known {
        path: name_of(&path),
        folder: identity(&path),
        remote: git_remote(&path),
        moved_from: Some(before.path.clone()),
    };
    write(sessions, old, &known)?;
    let moved_from = Some(before.path.into());
    Ok(Project { id: old.clone(), path, moved_from, maybe_moved_from: Vec::new() })
}

/// The folder a project was in when it was last used.
pub(crate) fn path_of(sessions: &Path, id: &ProjectId) -> Option<PathBuf> {
    read(sessions, id).map(|known| known.path.into())
}

/// Whether the project with this name was last used in this very folder. Where one of both can't tell, the path counts.
pub(crate) fn was_at(sessions: &Path, id: &str, path: &Path) -> bool {
    let is_same = |known: Known| match (known.folder, identity(path)) {
        _ if known.path != name_of(path) => false,
        (Some(then), Some(now)) => then == now,
        _ => true,
    };
    read(sessions, &ProjectId(id.to_owned())).is_some_and(is_same)
}

/// Every folder with sessions, whether it says where its project is or not.
pub(crate) fn folders(sessions: &Path) -> Vec<ProjectId> {
    try_folders(sessions).unwrap_or_default()
}

/// The same for whoever must not take a folder that can't be read for an empty one.
pub(crate) fn try_folders(sessions: &Path) -> io::Result<Vec<ProjectId>> {
    let entries = fsio::entries(sessions)?.into_iter();
    let names = entries
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .map(ProjectId);
    Ok(names.collect())
}

fn read(sessions: &Path, id: &ProjectId) -> Option<Known> {
    try_to_read(sessions, id).ok().flatten()
}

/// `None` when there is none, or when nobody can make sense of it. An error when it is there and can't be read now.
fn try_to_read(sessions: &Path, id: &ProjectId) -> io::Result<Option<Known>> {
    let path = sessions.join(&id.0).join(FILE);
    let text = fsio::patiently(|| {
        let file = fsio::open_ours(&path, fsio::private_file().read(true))?;
        let mut text = Vec::new();
        file.take(1 << 20).read_to_end(&mut text)?;
        Ok(text)
    });
    match text {
        Ok(text) => Ok(serde_json::from_slice(&text).ok()),
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidInput) => {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn write(sessions: &Path, id: &ProjectId, known: &Known) -> Result<()> {
    let dir = sessions.join(&id.0);
    let path = dir.join(FILE);
    let text = serde_json::to_vec_pretty(known).map_err(|e| StoreError::io(&path)(e.into()))?;
    fsio::private_dir(&dir).and_then(|()| fsio::replace(&path, &text)).map_err(StoreError::io(&path))
}

/// The real path, in the form people know it.
pub(crate) fn real(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize().map(plain)
}

/// Windows answers with `\\?\C:\…`, which few programs understand.
pub(crate) fn plain(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(short) =
        path.to_str().and_then(|p| p.strip_prefix(r"\\?\")).filter(|p| p.as_bytes().get(1) == Some(&b':'))
    {
        return short.into();
    }
    path
}

/// A path as text that no other path has.
fn name_of(path: &Path) -> String {
    match path.to_str() {
        Some(text) => text.to_owned(),
        None => format!("{} ({})", path.display(), fsio::hex(path.as_os_str().as_encoded_bytes())),
    }
}

fn id_for(path: &Path, n: usize) -> ProjectId {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut plain = String::new();
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() { c } else { '-' };
        if c != '-' || !plain.ends_with('-') {
            plain.push(c);
        }
    }
    let plain: String = plain.trim_matches('-').chars().take(32).collect();
    let plain = if plain.is_empty() { "project" } else { &plain };
    let hash = fsio::hex(&blake3::hash(path.as_os_str().as_encoded_bytes()).as_bytes()[..4]);
    ProjectId(if n == 0 { format!("{plain}-{hash}") } else { format!("{plain}-{hash}-{}", n + 1) })
}

/// The number of a folder on its disk and the moment it was made. A number alone is used
/// again after a folder is deleted. `None` where the disk doesn't keep that moment: with a zero in its place, two
/// folders could pass for one.
///
/// It is written down, and other builds of the program read it. So the same folder always has the same text.
pub(crate) fn identity(path: &Path) -> Option<String> {
    let (number, made) = number_and_birth(path)?;
    let made = made.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(format!("{number:x}-{made:x}"))
}

#[cfg(unix)]
fn number_and_birth(path: &Path) -> Option<(u128, SystemTime)> {
    let mut about = OnDisk::at(path).ok()?;
    if about.is_link {
        about = OnDisk::at(&path.canonicalize().ok()?).ok()?;
    }
    Some((about.number.into(), about.born?))
}

#[cfg(windows)]
fn number_and_birth(path: &Path) -> Option<(u128, SystemTime)> {
    let made = std::fs::metadata(path).ok()?.created().ok()?;
    let number = match file_id::get_file_id(path).ok()? {
        file_id::FileId::Inode { inode_number, .. } => u128::from(inode_number),
        file_id::FileId::LowRes { file_index, .. } => u128::from(file_index),
        file_id::FileId::HighRes { file_id, .. } => file_id,
    };
    Some((number, made))
}

/// Where the repository comes from, read from its settings without running Git. Without the
/// name or key somebody may have put into the address.
fn git_remote(path: &Path) -> Option<String> {
    // A pipe or an endless device in an untrusted project must not hold us up.
    let text = String::from_utf8(crate::changes::read_some(&path.join(".git/config"), 1 << 20).ok()?).ok()?;
    let mut in_origin = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_origin = line == "[remote \"origin\"]";
        } else if let (true, Some((key, address))) = (in_origin, line.split_once('='))
            && key.trim() == "url"
        {
            let address = address.trim();
            let address = address.split_once("://").map_or(address, |(_, rest)| rest);
            let host = address.find(['/', ':']).unwrap_or(address.len());
            let start = address[..host].rfind('@').map_or(0, |at| at + 1);
            let start = address.split('/').next().and_then(|user| user.rfind('@')).map_or(start, |at| at + 1);
            let plain = address[start..].replacen(':', "/", 1);
            return Some(plain.trim_end_matches('/').trim_end_matches(".git").to_lowercase());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn project(root: &Path, name: &str, remote: Option<&str>) -> PathBuf {
        let path = root.join(name);
        fs::create_dir_all(path.join(".git")).unwrap();
        if let Some(remote) = remote {
            fs::write(
                path.join(".git/config"),
                format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {remote}\n"),
            )
            .unwrap();
        }
        path
    }

    /// Not every disk keeps when a folder was made. In CI it has to, or these tests would show nothing.
    fn can_tell(folder: &Path) -> bool {
        let can = identity(folder).is_some();
        assert!(can || std::env::var_os("CI").is_none(), "this disk doesn't keep when a folder was made");
        can
    }

    /// The text that stands in the files of everybody who has used the program.
    #[cfg(unix)]
    #[test]
    fn a_folder_is_known_by_its_number_and_its_first_moment() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (place, link) = (dir.path().join("place"), dir.path().join("link"));
        fs::create_dir(&place).unwrap();
        std::os::unix::fs::symlink(&place, &link).unwrap();
        let about = place.metadata().unwrap();
        let first = identity(&place).expect("this disk keeps the time, or the test shows nothing");
        let (number, made) = first.split_once('-').unwrap();
        assert_eq!(u64::from_str_radix(number, 16).unwrap(), about.ino());
        // Nobody has changed it since, so that moment is the one it was made in, down to the nanosecond.
        #[cfg(target_os = "linux")]
        assert_eq!(
            i128::from_str_radix(made, 16).unwrap(),
            i128::from(about.mtime()) * 1_000_000_000 + i128::from(about.mtime_nsec())
        );
        assert!(u128::from_str_radix(made, 16).unwrap() > 0);
        assert_eq!(identity(&link).as_ref(), Some(&first));
        fs::remove_dir(&place).unwrap();
        // The clock for new files moves in steps. Within one, a later folder can have the same number and time.
        let (clock, born) = (dir.path().join("clock"), OnDisk::at(&link).unwrap().born);
        while OnDisk::at(&clock).ok().and_then(|clock| clock.born) <= born {
            let _ = fs::remove_file(&clock);
            fs::write(&clock, "").unwrap();
        }
        fs::create_dir(&place).unwrap();
        assert_ne!(identity(&place), Some(first), "a later one in the same place");
    }

    /// Another program begins the first session of a folder while this one looks for its project. Whenever that
    /// happens between two looks, both go on in the same place, or what one saves is in no list of the other.
    #[test]
    fn two_that_begin_in_a_new_folder_have_one_project() {
        let dir = tempfile::tempdir().unwrap();
        let app = project(dir.path(), "app", None);
        // There are three looks at most.
        for before in 0..4 {
            for has_folder in [false, true] {
                let sessions = dir.path().join(format!("sessions-{before}-{has_folder}"));
                let first = find(&sessions, &app).unwrap();
                if has_folder {
                    fs::create_dir_all(sessions.join(&first.id.0)).unwrap();
                }
                let looks = std::cell::Cell::new(0);
                let look = |id: &ProjectId| {
                    if looks.replace(looks.get() + 1) == before {
                        // One that couldn't tell when the folder was made.
                        let path = name_of(&first.path);
                        let known = Known { path, folder: None, remote: None, moved_from: None };
                        write(&sessions, &first.id, &known).unwrap();
                    }
                    try_to_read(&sessions, id)
                };
                let found = find_with(&sessions, &app, &look).unwrap();
                assert_eq!(found.id, first.id, "before look {before}, with its folder: {has_folder}");
                if looks.get() > before {
                    let known = read(&sessions, &first.id).unwrap();
                    assert_eq!(known.folder, identity(&app), "before look {before}: it can move from now on");
                }
            }
        }
    }

    /// A file that is closed at one of the looks is no free name. Either it is found out all the same, or nobody
    /// says anything.
    #[test]
    fn a_closed_file_is_no_free_name() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let old = project(dir.path(), "app", None);
        let moved = find(&sessions, &old).unwrap();
        // The usual name belongs to a project that was here before. Ours has the next one.
        let other = Known { path: "/gone/elsewhere".into(), folder: None, remote: None, moved_from: None };
        write(&sessions, &moved.id, &other).unwrap();
        let ours = find(&sessions, &old).unwrap();
        assert_eq!(ours.id, id_for(&ours.path, 1));
        for has_file in [false, true] {
            if has_file {
                remember(&sessions, &ours).unwrap();
            }
            for closed in 0..6 {
                let looks = std::cell::Cell::new(0);
                let look = |id: &ProjectId| {
                    if looks.replace(looks.get() + 1) == closed {
                        return Err(io::ErrorKind::PermissionDenied.into());
                    }
                    try_to_read(&sessions, id)
                };
                if let Ok(found) = find_with(&sessions, &old, &look) {
                    assert_eq!(found.id, ours.id, "closed at look {closed}, has a file: {has_file}");
                }
            }
        }
        // The look through all projects goes first: the usual name is free by now, and ours stays ours.
        fs::remove_dir_all(sessions.join(&moved.id.0)).unwrap();
        assert_eq!(find(&sessions, &old).unwrap().id, ours.id);
    }

    /// The disk takes nothing now. The sessions are there all the same, and the move is written down another time.
    #[cfg(unix)]
    #[test]
    fn a_move_that_cannot_be_written_down_hides_no_session() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let (old, new) = (project(dir.path(), "app", None), dir.path().join("renamed"));
        let first = find(&sessions, &old).unwrap();
        remember(&sessions, &first).unwrap();
        fs::rename(&old, &new).unwrap();
        let place = sessions.join(&first.id.0);
        let allow = |mode| fs::set_permissions(&place, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o500);
        // Root may write anywhere.
        let is_refused = fs::write(place.join("x"), "").is_err();
        let found = find(&sessions, &new);
        allow(0o700);
        if !can_tell(&new) || !is_refused {
            return;
        }
        let found = found.unwrap();
        assert_eq!((found.id, found.moved_from), (first.id.clone(), Some(first.path.clone())));
        assert_eq!(read(&sessions, &first.id).unwrap().path, name_of(&first.path));
        assert_eq!(find(&sessions, &new).unwrap().moved_from, Some(first.path));
        assert_eq!(read(&sessions, &first.id).unwrap().path, name_of(&real(&new).unwrap()));
    }

    /// Static programs up to 0.1.3 couldn't tell, and left it out.
    #[test]
    fn a_project_without_the_moment_is_found_by_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let app = project(dir.path(), "app", None);
        let first = find(&sessions, &app).unwrap();
        let known = Known { path: name_of(&first.path), folder: None, remote: None, moved_from: None };
        write(&sessions, &first.id, &known).unwrap();
        assert!(
            was_at(&sessions, first.id.as_str(), &first.path),
            "one of both can't tell, so the path counts"
        );
        let again = find(&sessions, &app).unwrap();
        assert_eq!((&again.id, again.moved_from), (&first.id, None));
        // That look wrote the moment down, so now it can move.
        if !can_tell(&app) {
            return;
        }
        assert_eq!(read(&sessions, &first.id).unwrap().folder, identity(&app));
        let new = dir.path().join("renamed");
        fs::rename(&app, &new).unwrap();
        assert_eq!(find(&sessions, &new).unwrap().id, first.id);
        assert!(!was_at(&sessions, first.id.as_str(), &first.path), "it isn't there any more");
    }

    /// STATE-005, STATE-041, STATE-042: known again after a move, never confused by a name.
    #[test]
    fn a_moved_project_is_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let old = project(dir.path(), "work/app", None);
        let first = find(&sessions, &old).unwrap();
        assert!(!sessions.exists(), "looking makes nothing");
        remember(&sessions, &first).unwrap();
        assert_eq!(find(&sessions, &old).unwrap(), first);

        let new = dir.path().join("app-renamed");
        fs::rename(&old, &new).unwrap();
        // Somebody else's folder with the old name and place.
        project(dir.path(), "work/app", None);

        let moved = find(&sessions, &new).unwrap();
        if !can_tell(&new) {
            return;
        }
        // Its old place is taken, so it can't be said to have moved from there.
        assert_eq!(moved.id, first.id);
        let other = find(&sessions, &old);
        assert!(other.is_ok());
    }

    #[test]
    fn a_move_is_reported_and_the_old_place_starts_anew() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let old = project(dir.path(), "app", None);
        let first = find(&sessions, &old).unwrap();
        remember(&sessions, &first).unwrap();
        let new = dir.path().join("renamed");
        fs::rename(&old, &new).unwrap();
        if !can_tell(&new) {
            return;
        }
        let moved = find(&sessions, &new).unwrap();
        assert_eq!(
            (moved.id.clone(), moved.moved_from.clone()),
            (first.id.clone(), Some(first.path.clone()))
        );
        assert_eq!(find(&sessions, &new).unwrap(), moved, "and stays known");
        project(dir.path(), "app", None);
        let fresh = find(&sessions, &old).unwrap();
        assert_ne!(fresh.id, first.id);
        assert_eq!(fresh.moved_from, None);
    }

    /// STATE-080: a worktree is a project of its own, not the repository it belongs to.
    #[test]
    fn a_worktree_is_its_own_project() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let main = project(dir.path(), "main", Some("https://example.com/a/b"));
        let tree = dir.path().join("tree");
        fs::create_dir(&tree).unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}/.git/worktrees/tree\n", main.display())).unwrap();
        let first = find(&sessions, &main).unwrap();
        remember(&sessions, &first).unwrap();
        let second = find(&sessions, &tree).unwrap();
        assert_ne!(first.id, second.id);
        assert!(second.maybe_moved_from.is_empty());
    }

    /// STATE-198: on another machine only the remote is the same, and that is a question.
    #[test]
    fn a_copy_with_the_same_remote_is_only_offered() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let old = project(dir.path(), "a", Some("https://someone:secret@example.com/Team/App.git"));
        let first = find(&sessions, &old).unwrap();
        remember(&sessions, &first).unwrap();
        let saved = fs::read_to_string(sessions.join(&first.id.0).join(FILE)).unwrap();
        assert!(!saved.contains("secret"), "{saved}");
        let new = project(dir.path(), "b", Some("git@example.com:team/app"));
        assert!(find(&sessions, &new).unwrap().maybe_moved_from.is_empty(), "the first is still there");
        fs::remove_dir_all(&old).unwrap();
        let found = find(&sessions, &new).unwrap();
        assert_ne!(found.id, first.id);
        assert_eq!(found.maybe_moved_from, [(first.id.clone(), first.path)]);
        assert_eq!(adopt(&sessions, &first.id, &new).unwrap().id, first.id);
        assert_eq!(find(&sessions, &new).unwrap().id, first.id);
    }

    #[test]
    fn names_are_plain_and_differ_by_path() {
        let id = |p: &str| id_for(Path::new(p), 0).0;
        assert!(id("/x/My App (2)").starts_with("my-app-2-"));
        assert!(id("/x/日本").starts_with("project-"));
        assert_ne!(id("/x/app"), id("/y/app"));
    }

    /// STATE-101: a name that is not Unicode is a name like any other.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_with_a_name_that_is_not_unicode_works() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let odd = |b: &[u8]| dir.path().join(std::ffi::OsStr::from_bytes(b));
        let (a, b) = (odd(b"x\xff"), odd(b"x\xfe"));
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        let first = find(&sessions, &a).unwrap();
        remember(&sessions, &first).unwrap();
        assert_eq!(find(&sessions, &a).unwrap().id, first.id);
        assert_ne!(find(&sessions, &b).unwrap().id, first.id);
    }
}
