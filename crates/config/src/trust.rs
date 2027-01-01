//! What the person said yes to, folder by folder.
//!
//! Trust is for one project, never for what lies inside or around it. And it is for what was
//! there: each thing that can run has a fingerprint, so a hook that arrives with the next
//! `git pull` asks again.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    Paths, files,
    jsonc::{Kind, Node},
    origin::{Origin, Problem, Severity},
    project::Project,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TrustFile {
    #[serde(default)]
    folders: BTreeMap<String, Folder>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Folder {
    #[serde(default)]
    pub trusted: bool,
    #[serde(default)]
    pub approved: BTreeSet<String>,
    /// Hashes of approved contents, by file. The newest stands last.
    #[serde(default)]
    pub files: BTreeMap<String, Vec<String>>,
}

/// The state of trust for the project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trust {
    /// The folder that is trusted or not.
    pub folder: PathBuf,
    pub trusted: bool,
    /// False for the home folder and the root of the disk: a yes there counts for this session
    /// only, because it would cover everything ever downloaded.
    pub can_be_kept: bool,
    pub(crate) approved: BTreeSet<String>,
    pub(crate) files: BTreeMap<String, Vec<String>>,
}

impl Trust {
    pub(crate) fn load(
        paths: &Paths,
        project: &Project,
        session: &Folder,
        problems: &mut Vec<Problem>,
    ) -> Self {
        let folder = project.main.clone();
        let home = paths.home.as_ref().and_then(|home| files::canonical(home).ok());
        let can_be_kept = folder.parent().is_some() && !home.is_some_and(|home| home.starts_with(&folder));
        let kept = match read(&paths.trust()) {
            Ok(mut file) => file.folders.remove(&*folder.to_string_lossy()).unwrap_or_default(),
            Err(error) => {
                problems.push(Problem {
                    severity: Severity::Warning,
                    origin: Origin { file: paths.trust(), ..Origin::default() },
                    message: format!(
                        "The list of trusted folders can't be read, so nothing is trusted: {error}"
                    ),
                });
                Folder::default()
            }
        };
        let mut kept = if can_be_kept { kept } else { Folder::default() };
        for (file, hashes) in &session.files {
            kept.files.entry(file.clone()).or_default().extend(hashes.iter().cloned());
        }
        Self {
            trusted: kept.trusted || session.trusted,
            approved: kept.approved.union(&session.approved).cloned().collect(),
            files: kept.files,
            folder,
            can_be_kept,
        }
    }

    /// Whether something about this folder is written down.
    pub fn is_kept(&self) -> bool {
        self.trusted || !self.approved.is_empty() || !self.files.is_empty()
    }

    /// Takes back every yes to this project, for the next start.
    pub fn forget(paths: &Paths, folder: &Path) -> io::Result<()> {
        if !paths.trust().exists() {
            return Ok(());
        }
        change(paths, folder, |folder| *folder = Folder::default())
    }

    pub(crate) fn has_file(&self, file: &str, hash: &str) -> bool {
        self.files.get(file).is_some_and(|known| known.iter().any(|known| known == hash))
    }

    /// The content that was approved last.
    pub(crate) fn last_file(&self, file: &str) -> Option<&str> {
        self.files.get(file)?.last().map(String::as_str)
    }

    pub(crate) fn has(&self, fingerprint: &str) -> bool {
        self.approved.contains(fingerprint)
    }
}

/// A fingerprint of one thing at one place in the settings.
pub(crate) fn fingerprint(key: &str, node: &Node) -> String {
    files::hash(format!("{key}\0{}", node.to_value()).as_bytes())[..32].to_owned()
}

/// Of a permission that the person gave for this project. Trust in the folder is no such yes.
pub(crate) fn fingerprint_of_given(rule: &str) -> String {
    fingerprint("given here", &Node::new(Kind::Text(rule.to_owned())))
}

fn read(path: &Path) -> io::Result<TrustFile> {
    match files::read(path, 64 << 20) {
        Ok(content) => Ok(serde_json::from_slice(&content.bytes)?),
        Err(files::Unread::Missing) => Ok(TrustFile::default()),
        Err(files::Unread::Unusable(why)) => Err(io::Error::other(why)),
    }
}

/// Changes what is kept for one folder. Safe with other programs doing the same.
pub(crate) fn change(paths: &Paths, folder: &Path, work: impl FnOnce(&mut Folder)) -> io::Result<()> {
    let path = paths.trust();
    files::locked(&paths.data, &path, || {
        let mut file = match read(&path) {
            Ok(file) => file,
            // Keep the broken file for the person to look at, and start a new one.
            Err(error)
                if error.kind() == io::ErrorKind::InvalidData
                    || error.kind() == io::ErrorKind::UnexpectedEof =>
            {
                std::fs::rename(&path, path.with_extension("json.broken"))?;
                TrustFile::default()
            }
            Err(error) => return Err(error),
        };
        let name = folder.to_string_lossy().into_owned();
        let kept = file.folders.entry(name.clone()).or_default();
        work(kept);
        if *kept == Folder::default() {
            // The name of a folder says something too.
            file.folders.remove(&name);
        }
        files::write(&path, &serde_json::to_vec_pretty(&file)?)
    })
}
