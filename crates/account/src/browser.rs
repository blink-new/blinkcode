use std::process::Stdio;

use blinkcode_api::Start as _;
use tokio::process::Command;
use url::Url;

use crate::{Environment, SECRET_VARIABLES};

/// They would draw over our own screen.
const TEXT_BROWSERS: [&str; 7] = ["w3m", "lynx", "links", "links2", "elinks", "browsh", "carbonyl"];

/// Asks the system to show a page, and says whether it was asked. It never waits, never writes to
/// the screen, and can't know whether a window really opened: show the address in any case.
///
/// Needs a running Tokio runtime. `BROWSER` is honoured, with `%s` for the address.
pub fn open_browser(address: &Url, environment: &Environment) -> bool {
    if !matches!(address.scheme(), "https" | "http") {
        return false;
    }
    let Some(mut words) = opener(environment) else { return false };
    if !words.iter().any(|word| word.contains("%s")) {
        words.push("%s".into());
    }
    let words: Vec<String> = words.iter().map(|word| word.replace("%s", address.as_str())).collect();
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    // Ctrl+C in our terminal must not close the person's browser.
    #[cfg(unix)]
    command.process_group(0);
    match command.start() {
        Ok(mut child) => {
            tokio::spawn(async move { child.wait().await.map(drop).ok() });
            true
        }
        Err(_) => false,
    }
}

fn opener(environment: &Environment) -> Option<Vec<String>> {
    let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    if let Some(chosen) = environment.get("BROWSER") {
        let words = words(chosen);
        let name = words.first()?.rsplit('/').next()?;
        return (!TEXT_BROWSERS.contains(&name)).then_some(words);
    }
    let on_a_screen = ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|name| environment.get(name).is_some());
    if cfg!(target_os = "macos") {
        Some(words("open"))
    } else if cfg!(windows) {
        // Not `cmd /c start`, which would run what stands behind an `&` in the address.
        Some(words("rundll32.exe url.dll,FileProtocolHandler"))
    } else if environment.get("WSL_DISTRO_NAME").is_some() {
        Some(words("rundll32.exe url.dll,FileProtocolHandler"))
    } else {
        on_a_screen.then(|| words("xdg-open"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-277
    #[test]
    fn a_text_browser_or_a_missing_screen_opens_nothing() {
        let opener = |pairs: &[(&str, &str)]| opener(&pairs.iter().copied().collect());
        assert_eq!(opener(&[("BROWSER", "/usr/bin/w3m")]), None);
        assert_eq!(opener(&[("BROWSER", "firefox --new-tab %s")]).unwrap()[0], "firefox");
        if cfg!(target_os = "linux") {
            assert_eq!(opener(&[]), None);
            assert_eq!(opener(&[("DISPLAY", ":0")]).unwrap(), ["xdg-open"]);
        } else {
            assert!(opener(&[]).is_some());
        }
    }
}
