//! Company policy as device management delivers it: a macOS configuration profile, or a value in
//! the Windows registry. Both hold the same settings as `managed.json`.

use std::path::PathBuf;

/// The domain of the macOS profile.
#[cfg(target_os = "macos")]
const DOMAIN: &str = "new.blink.blinkcode.plist";
/// The key in the Windows registry, and its value with the JSON.
#[cfg(windows)]
const KEY: &str = r"SOFTWARE\Policies\Blinkcode";
#[cfg(windows)]
const VALUE: &str = "Settings";

/// A place that device management writes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Managed {
    /// The preferences a macOS profile sets, with our keys as they are in `managed.json`. A key
    /// `Settings` with JSON as text works too.
    Preferences(PathBuf),
    /// A key of the Windows registry with JSON in the text value `Settings`.
    Registry { machine: bool, key: String },
}

impl Managed {
    /// The places of this system. Nothing in the environment can change them.
    pub(crate) fn of_system() -> Vec<Self> {
        #[cfg(target_os = "macos")]
        {
            let folder = PathBuf::from("/Library/Managed Preferences");
            // `$USER` can be anything, so the system is asked who we are.
            let user = nix::unistd::User::from_uid(nix::unistd::Uid::effective()).ok().flatten();
            let own = user.map(|user| folder.join(user.name).join(DOMAIN));
            std::iter::once(folder.join(DOMAIN)).chain(own).map(Self::Preferences).collect()
        }
        #[cfg(windows)]
        {
            [true, false].map(|machine| Self::Registry { machine, key: KEY.into() }).to_vec()
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        Vec::new()
    }

    /// For messages.
    pub(crate) fn name(&self) -> PathBuf {
        match self {
            Self::Preferences(file) => file.clone(),
            Self::Registry { machine, key } => {
                PathBuf::from(format!(r"{}\{key}", if *machine { "HKLM" } else { "HKCU" }))
            }
        }
    }

    /// Whether everything in it is the company's word. A person can write to their own part of
    /// the registry on some machines, so that one can only add limits.
    pub(crate) fn has_authority(&self) -> bool {
        !matches!(self, Self::Registry { machine: false, .. })
    }

    /// The settings as JSON. `None` when nothing is there, and an error for everything that is
    /// there and can't be read.
    pub(crate) fn read(&self) -> Result<Option<String>, String> {
        match self {
            #[cfg(any(target_os = "macos", test))]
            Self::Preferences(file) => preferences(file),
            #[cfg(windows)]
            Self::Registry { machine, key } => registry(*machine, key),
            #[allow(unreachable_patterns)]
            _ => Err("this system has no such place".into()),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn preferences(file: &std::path::Path) -> Result<Option<String>, String> {
    use crate::files::{self, Unread};
    let content = match files::read(file, 4 << 20) {
        Ok(content) if content.is_cut() => return Err("it is larger than 4 MB".into()),
        Ok(content) => content,
        Err(Unread::Missing) if file.is_dir() => return Err("it is a folder, not a file".into()),
        Err(Unread::Missing) => return Ok(None),
        Err(Unread::Unusable(why)) => return Err(why),
    };
    let value =
        plist::Value::from_reader(std::io::Cursor::new(content.bytes)).map_err(|error| error.to_string())?;
    let plist::Value::Dictionary(mut all) = value else { return Err("it doesn't hold a dictionary".into()) };
    // What the profile says about itself is not a setting.
    all.retain(|key, _| !key.starts_with("Payload") && !key.starts_with("PFC_") && !key.starts_with("pfm_"));
    let text = match all.remove("Settings") {
        Some(plist::Value::String(text)) => Some(text),
        Some(_) => return Err("`Settings` must be text with JSON in it".into()),
        None => None,
    };
    match text {
        Some(_) if !all.is_empty() => Err("it has `Settings` and other keys. Use one or the other".into()),
        Some(text) => Ok(Some(text)),
        None if all.is_empty() => Ok(None),
        None => json(plist::Value::Dictionary(all)).map(|value| Some(value.to_string())),
    }
}

#[cfg(any(target_os = "macos", test))]
fn json(value: plist::Value) -> Result<serde_json::Value, String> {
    use serde_json::Value;
    Ok(match value {
        plist::Value::Array(items) => Value::Array(items.into_iter().map(json).collect::<Result<_, _>>()?),
        plist::Value::Dictionary(members) => {
            let members = members.into_iter().map(|(key, value)| Ok((key, json(value)?)));
            Value::Object(members.collect::<Result<_, String>>()?)
        }
        plist::Value::Boolean(value) => value.into(),
        plist::Value::Real(value) => value.into(),
        plist::Value::Integer(value) => match (value.as_unsigned(), value.as_signed()) {
            (Some(value), _) => value.into(),
            (None, Some(value)) => value.into(),
            (None, None) => return Err("a number is too large".into()),
        },
        plist::Value::String(value) => value.into(),
        _ => return Err("it holds a date or data, which no setting takes".into()),
    })
}

#[cfg(windows)]
fn registry(machine: bool, key: &str) -> Result<Option<String>, String> {
    /// "The system cannot find the file specified."
    const NOT_FOUND: i32 = 0x8007_0002_u32 as i32;
    let root = if machine { windows_registry::LOCAL_MACHINE } else { windows_registry::CURRENT_USER };
    let key = match root.open(key) {
        Ok(key) => key,
        Err(error) if error.code().0 == NOT_FOUND => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    match key.get_type(VALUE) {
        // Group policy writes long texts as a list of lines.
        Ok(windows_registry::Type::MultiString) => {
            key.get_multi_string(VALUE).map(|lines| Some(lines.join("\n"))).map_err(|error| error.to_string())
        }
        Ok(_) => key.get_string(VALUE).map(Some).map_err(|error| error.to_string()),
        Err(error) if error.code().0 == NOT_FOUND => {
            // A key without any value is what group policy leaves behind. A value with another
            // name is a mistake, and a mistake must not switch the policy off.
            let mut names = key.values().map_err(|error| error.to_string())?.map(|(name, _)| name);
            match names.next() {
                Some(name) => Err(format!("it has a value `{name}` and none called `{VALUE}`")),
                None => Ok(None),
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Result<Option<String>, String> {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("x.plist");
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">{body}</plist>"
        );
        std::fs::write(&file, &text).unwrap();
        let as_text = Managed::Preferences(file.clone()).read();
        // The system keeps them in the binary form.
        if let Ok(value) = plist::Value::from_reader(std::io::Cursor::new(text)) {
            value.to_file_binary(&file).unwrap();
            assert_eq!(Managed::Preferences(file).read(), as_text);
        }
        as_text
    }

    /// CC-932: a profile with our own keys, or with JSON in one key.
    #[test]
    fn a_profile_becomes_settings() {
        let keys = "<dict><key>PayloadType</key><string>x</string><key>permissions</key><dict><key>deny</key><array><string>Bash</string></array></dict><key>policy</key><dict><key>sandboxRequired</key><true/><key>offlineHours</key><integer>4</integer></dict></dict>";
        let wanted = serde_json::json!({"permissions": {"deny": ["Bash"]}, "policy": {"sandboxRequired": true, "offlineHours": 4}});
        assert_eq!(serde_json::from_str::<serde_json::Value>(&read(keys).unwrap().unwrap()).unwrap(), wanted);
        assert_eq!(
            read("<dict><key>Settings</key><string>{\"a\": 1}</string></dict>"),
            Ok(Some("{\"a\": 1}".into()))
        );
        assert_eq!(read("<dict><key>PayloadUUID</key><string>x</string></dict>"), Ok(None));
    }

    /// CC-936: what is there and can't be read is an error, never "no policy".
    #[test]
    fn a_broken_profile_is_an_error() {
        for body in [
            "<dict><key>a</key><date>2026-12-30T00:00:00Z</date></dict>",
            "<dict><key>Settings</key><true/></dict>",
            "<dict><key>Settings</key><string>{}</string><key>b</key><true/></dict>",
            "<array/>",
            "<dict><key>a</key>",
        ] {
            assert!(read(body).is_err(), "{body}");
        }
        assert_eq!(Managed::Preferences("/no/such/file".into()).read(), Ok(None));
    }

    #[cfg(windows)]
    #[test]
    fn a_registry_value_becomes_settings() {
        let name = format!(r"SOFTWARE\BlinkcodeTest-{}", std::process::id());
        let place = Managed::Registry { machine: false, key: name.clone() };
        assert_eq!(place.read(), Ok(None));
        let key = windows_registry::CURRENT_USER.create(&name).unwrap();
        let empty = place.read();
        key.set_string("Setings", "{}").unwrap();
        let misspelled = place.read();
        key.remove_value("Setings").unwrap();
        key.set_string("Settings", "{\"a\": 1}").unwrap();
        let text = place.read();
        key.set_multi_string("Settings", &["{", "\"a\": 1}"]).unwrap();
        let lines = place.read();
        key.set_u32("Settings", 1).unwrap();
        let number = place.read();
        windows_registry::CURRENT_USER.remove_tree(&name).unwrap();
        assert_eq!(
            (empty, text, lines),
            (Ok(None), Ok(Some("{\"a\": 1}".into())), Ok(Some("{\n\"a\": 1}".into())))
        );
        assert!(misspelled.is_err() && number.is_err());
    }
}
