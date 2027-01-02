use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use blinkcode_protocol::away;

use crate::paths::{firm as firm_of, real, straight};

/// Where the folders lead that the person named. A command can put a link in the place of one, and the next session
/// would follow it, to somewhere nobody was asked about. So each is opened where it led when it was first used.
#[derive(Debug, Clone, Default)]
pub struct Led {
    /// By the folder as the settings name it.
    pub(crate) open: HashMap<PathBuf, PathBuf>,
    pub(crate) closed: HashMap<PathBuf, Turned>,
    /// What nobody has written down yet.
    new: BTreeMap<PathBuf, PathBuf>,
}

/// A folder that the person named.
#[derive(Debug, Clone)]
pub struct Named {
    /// As the settings name it.
    pub folder: PathBuf,
    /// Whether they named it for this project. A name for all projects, or one that a file of the project has, says
    /// nothing about where a link of this project leads.
    pub is_for_here: bool,
}

/// A folder that stays closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turned {
    /// Where it led when it was first used. Nowhere yet: a link of the project leads out of it, or it lies on another
    /// computer.
    pub before: Option<PathBuf>,
    pub now: PathBuf,
}

impl Led {
    /// `known` is where they led at first. `begins`: no command of this session has run yet, so a folder that is new
    /// counts as it is.
    pub fn of(
        named: impl IntoIterator<Item = Named>,
        known: &BTreeMap<PathBuf, PathBuf>,
        begins: bool,
        is_changeable: impl Fn(&Path) -> bool,
        is_of_project: impl Fn(&Path) -> bool,
    ) -> Self {
        let mut led = Self::default();
        for Named { folder, is_for_here } in named {
            let written = straight(&folder);
            let before = known.get(&written);
            // To look at another computer is to go there, and nobody goes because a file of a project names it.
            if let Some(now) = away(&folder)
                && before != Some(&now)
            {
                led.closed.insert(folder, Turned { before: before.cloned(), now });
                continue;
            }
            let firm = firm_of(&folder, &is_changeable);
            let is_firm = firm.is_some();
            let leads_to = firm.unwrap_or_else(|| real(&folder));
            if before.is_none() {
                let leads_out = || firm_of(&folder, &is_of_project).is_none() && !is_of_project(&leads_to);
                if !is_for_here && leads_out() {
                    led.closed.insert(folder, Turned { before: None, now: leads_to });
                    continue;
                }
                led.new.insert(written, leads_to.clone());
            }
            if before == Some(&leads_to) || begins && (is_firm || before.is_none()) {
                led.open.insert(folder, leads_to);
            } else if let Some(before) = before.filter(|_| !is_firm) {
                led.closed.insert(folder, Turned { before: Some(before.clone()), now: leads_to });
            }
        }
        led
    }

    /// Where a folder leads, or nothing when it stays closed.
    pub fn leads_to(&self, folder: &Path) -> Option<PathBuf> {
        if self.closed.contains_key(folder) {
            return None;
        }
        Some(self.open.get(folder).cloned().unwrap_or_else(|| real(folder)))
    }

    /// The folders that stay closed.
    pub fn closed(&self) -> &HashMap<PathBuf, Turned> {
        &self.closed
    }

    /// What to write down, once.
    pub fn take_new(&mut self) -> BTreeMap<PathBuf, PathBuf> {
        std::mem::take(&mut self.new)
    }

    #[must_use]
    pub fn with_new(mut self, more: BTreeMap<PathBuf, PathBuf>) -> Self {
        self.new.extend(more);
        self
    }
}

/// A worktree has the links of its project as somebody has committed them, and that can have been a command. So a folder
/// in it counts as known when it is known in the main folder, or is there: it leads to the same place, or the same way
/// from the worktree as from the main folder. Gives what is new about the main folder.
pub fn known_in_worktree(
    named: &[Named],
    known: &mut BTreeMap<PathBuf, PathBuf>,
    root: &Path,
    main: &Path,
) -> BTreeMap<PathBuf, PathBuf> {
    let mut new = BTreeMap::new();
    for Named { folder, is_for_here } in named {
        let written = straight(folder);
        let Some(there) = written.strip_prefix(root).ok().map(|below| main.join(below)) else { continue };
        if known.contains_key(&written) {
            continue;
        }
        if *is_for_here && !known.contains_key(&there) && there.symlink_metadata().is_ok() {
            new.insert(there.clone(), real(&there));
        }
        let Some(led) = known.get(&there).or_else(|| new.get(&there)).cloned() else { continue };
        let same_way = from_another_folder(&led, main, root);
        known.insert(written, if real(folder) == same_way { same_way } else { led });
    }
    new
}

/// The place that lies to `to` as `path` lies to `from`.
fn from_another_folder(path: &Path, from: &Path, to: &Path) -> PathBuf {
    let shared = path.components().zip(from.components()).take_while(|(a, b)| a == b).count();
    let mut place = to.to_owned();
    for _ in shared..from.components().count() {
        place.pop();
    }
    place.extend(path.components().skip(shared));
    place
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_from_one_folder_is_the_same_from_another() {
        let way = |path: &str| {
            let place = from_another_folder(Path::new(path), Path::new("/a/shop"), Path::new("/b/c/tree"));
            place.display().to_string().replace('\\', "/")
        };
        for (path, same) in [
            ("/a/shared/x", "/b/c/shared/x"),
            ("/a/shop/out", "/b/c/tree/out"),
            ("/a/shop", "/b/c/tree"),
            ("/a", "/b/c"),
            ("/other", "/b/other"),
        ] {
            assert_eq!(way(path), same, "{path}");
        }
    }
}
