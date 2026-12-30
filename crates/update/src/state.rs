use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// When we last looked. All of it can be lost without harm, so nothing here is an error.
#[derive(Debug, Default)]
pub(crate) struct State {
    pub(crate) looked_at: u64,
    pub(crate) newest: Option<Version>,
    /// The version the person went back from. We don't offer it again.
    pub(crate) left: Option<Version>,
}

#[derive(Serialize, Deserialize)]
struct OnDisk {
    looked_at: u64,
    newest: Value,
    left: Value,
}

pub(crate) fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

pub(crate) fn read(folder: &Path) -> State {
    let found =
        fs::read(folder.join("state.json")).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let Some(OnDisk { looked_at, newest, left }) = found else { return State::default() };
    let version = |value: &Value| Version::parse(value.as_str()?).ok();
    State { looked_at, newest: version(&newest), left: version(&left) }
}

pub(crate) fn remember(folder: &Path, change: impl FnOnce(&mut State)) {
    let mut state = read(folder);
    change(&mut state);
    let text = |version: Option<Version>| version.map_or(Value::Null, |version| version.to_string().into());
    let on_disk = OnDisk { looked_at: state.looked_at, newest: text(state.newest), left: text(state.left) };
    let waiting = folder.join(format!("state.{}", std::process::id()));
    // See above: without it we only look once more than needed.
    let _ = fs::create_dir_all(folder)
        .and_then(|()| fs::write(&waiting, serde_json::to_vec(&on_disk)?))
        .and_then(|()| fs::rename(&waiting, folder.join("state.json")));
}
