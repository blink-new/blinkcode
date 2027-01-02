//! Which shell runs the commands of a model. The sandbox starts it, and the rules read a line as it does.

use std::path::{Path, PathBuf};

/// Bash, then Zsh, then `sh`, whatever the person's own shell is, and what makes it start
/// without reading their profile.
pub fn shell() -> (PathBuf, &'static [&'static str]) {
    const SHELLS: &[(&str, &[&str])] = &[
        ("/bin/bash", &["-c"]),
        ("/usr/bin/bash", &["-c"]),
        ("/usr/local/bin/bash", &["-c"]),
        ("/run/current-system/sw/bin/bash", &["-c"]),
        ("/bin/zsh", &["-f", "-c"]),
        ("/usr/bin/zsh", &["-f", "-c"]),
    ];
    let found = SHELLS.iter().find(|(path, _)| Path::new(path).is_file());
    let (path, options) = found.unwrap_or(&("/bin/sh", &["-c"]));
    (path.into(), options)
}
