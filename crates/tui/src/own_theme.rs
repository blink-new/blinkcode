//! Themes of somebody's own, one in each file. The format is that of OpenCode, the older flat one
//! and the newer one with hues, so a theme that was made for it works here as it is.
//!
//! A file names colors for far more parts than there are here, and may leave out any of them. What
//! is missing is mixed as in every other theme.

use serde_json::{Map, Value};

use crate::theme::{Colors, Ground, Rgb};

/// Names of names of names, and then somebody made a circle.
const DEEPEST: usize = 16;

/// The text of a file, before anybody has read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeFile {
    /// The name of the file without its ending.
    pub name: String,
    /// Whose it is and where it lies, for the list.
    pub place: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnTheme {
    pub name: String,
    pub dark: Colors,
    pub light: Colors,
}

impl OwnTheme {
    /// The error is for the person who wrote the file.
    pub fn read(file: &ThemeFile) -> Result<Self, String> {
        let problem = |why: String| format!("The theme {} can't be used: {why}", file.name);
        let json: Value = serde_json::from_str(&file.text).map_err(|error| problem(error.to_string()))?;
        let read = |mode: &str| Source::of(&json, mode).and_then(|source| source.colors());
        // A newer one may have only one of the two.
        let (dark, light) = match (read("dark"), read("light")) {
            (Ok(dark), Ok(light)) => (dark, light),
            (Ok(only), Err(_)) | (Err(_), Ok(only)) => (only.clone(), only),
            (Err(why), Err(_)) => return Err(problem(why)),
        };
        Ok(Self { name: file.name.clone(), dark, light })
    }

    /// The side that belongs to this ground.
    pub fn for_ground(&self, ground: Option<Ground>) -> &Colors {
        if ground.is_none_or(Ground::is_dark) { &self.dark } else { &self.light }
    }
}

/// Where the colors of one mode are looked up.
struct Source<'a> {
    mode: &'a str,
    /// Named colors that others point at.
    names: Option<&'a Map<String, Value>>,
    /// The tokens of the mode, and those of all modes. The flat format has only one of them.
    layers: Vec<&'a Map<String, Value>>,
    is_flat: bool,
}

impl<'a> Source<'a> {
    fn of(json: &'a Value, mode: &'a str) -> Result<Self, String> {
        let part = |name: &str| json.get(name).and_then(Value::as_object);
        if let Some(theme) = part("theme") {
            return Ok(Self { mode, names: part("defs"), layers: vec![theme], is_flat: true });
        }
        let own = part(mode).ok_or_else(|| format!("it has no \"theme\", and no \"{mode}\""))?;
        Ok(Self {
            mode,
            names: None,
            layers: [Some(own), part("base")].into_iter().flatten().collect(),
            is_flat: false,
        })
    }

    fn colors(&self) -> Result<Colors, String> {
        // The name in the flat format, and the path in the newer one.
        let get = |flat: &str, path: &str| self.color(if self.is_flat { flat } else { path });
        let first = |all: &[(&str, &str)]| -> Result<Option<Rgb>, String> {
            for (flat, path) in all {
                if let Some(color) = get(flat, path)? {
                    return Ok(Some(color));
                }
            }
            Ok(None)
        };
        Ok(Colors {
            text: get("text", "text.base")?,
            paper: get("background", "background.base")?,
            soft: get("textMuted", "text.muted")?,
            faint: first(&[("borderSubtle", "border.base"), ("border", "border")])?,
            accent: first(&[("primary", "hue.accent.500"), ("accent", "hue.interactive.500")])?,
            good: get("success", "text.feedback.success")?,
            bad: get("error", "text.feedback.error")?,
            warn: get("warning", "text.feedback.warning")?,
            keyword: get("syntaxKeyword", "syntax.keyword")?,
            string: get("syntaxString", "syntax.string")?,
            number: get("syntaxNumber", "syntax.number")?,
            kind: get("syntaxType", "syntax.type")?,
            panel: get("backgroundPanel", "background.raised.base")?,
            added: get("diffAddedBg", "diff.background.added")?,
            removed: get("diffRemovedBg", "diff.background.removed")?,
        })
    }

    /// `None` when the file doesn't say, or leaves it to the terminal.
    fn color(&self, name: &str) -> Result<Option<Rgb>, String> {
        match self.find(name) {
            Some(value) => self.follow(name, value, 0),
            None => Ok(None),
        }
    }

    fn find(&self, path: &str) -> Option<&'a Value> {
        let walk = |layer: &&'a Map<String, Value>| {
            let mut words = path.split('.');
            let mut at = layer.get(words.next()?)?;
            for word in words {
                at = match at.as_str() {
                    // `"accent": "$hue.purple"`: a whole scale under another name.
                    Some(name) => self.find(&format!("{}.{word}", name.trim_start_matches('$')))?,
                    None => at.get(word)?,
                };
            }
            Some(at)
        };
        self.layers.iter().find_map(walk)
    }

    fn follow(&self, name: &str, value: &'a Value, depth: usize) -> Result<Option<Rgb>, String> {
        if depth > DEEPEST {
            return Err(format!("{name} points at itself"));
        }
        let wrong = || format!("{name} is no color: {value}");
        match value {
            Value::String(text) if matches!(text.as_str(), "none" | "transparent") => Ok(None),
            Value::String(text) if text.starts_with('#') => hex(text).map(Some).ok_or_else(wrong),
            Value::String(other) => {
                let other = other.trim_start_matches('$');
                let next = self.names.and_then(|names| names.get(other)).or_else(|| self.find(other));
                let next = next.ok_or_else(|| format!("{name} is \"{other}\", and nothing has this name"))?;
                self.follow(other, next, depth + 1)
            }
            Value::Number(number) => {
                let index = number.as_u64().and_then(|index| u8::try_from(index).ok()).ok_or_else(wrong)?;
                Ok(Some(of_256(index)))
            }
            Value::Object(sides) => match sides.get(self.mode).or_else(|| sides.get("base")) {
                Some(side) => self.follow(name, side, depth + 1),
                None => Err(format!("{name} has no {} side", self.mode)),
            },
            _ => Err(wrong()),
        }
    }
}

/// `#abc`, `#aabbcc` or `#aabbccdd`. How far one shines through can't be drawn in a terminal.
fn hex(text: &str) -> Option<Rgb> {
    let digits = text.trim_start_matches('#');
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize, count: usize| {
        let value = u8::from_str_radix(&digits[at..at + count], 16).ok()?;
        Some(if count == 1 { value * 17 } else { value })
    };
    match digits.len() {
        3 | 4 => Some(Rgb(part(0, 1)?, part(1, 1)?, part(2, 1)?)),
        6 | 8 => Some(Rgb(part(0, 2)?, part(2, 2)?, part(4, 2)?)),
        _ => None,
    }
}

/// What most terminals have under a number.
fn of_256(index: u8) -> Rgb {
    const FIRST: [Rgb; 16] = [
        Rgb(0, 0, 0),
        Rgb(205, 49, 49),
        Rgb(13, 188, 121),
        Rgb(229, 229, 16),
        Rgb(36, 114, 200),
        Rgb(188, 63, 188),
        Rgb(17, 168, 205),
        Rgb(229, 229, 229),
        Rgb(102, 102, 102),
        Rgb(241, 76, 76),
        Rgb(35, 209, 139),
        Rgb(245, 245, 67),
        Rgb(59, 142, 234),
        Rgb(214, 112, 214),
        Rgb(41, 184, 219),
        Rgb(255, 255, 255),
    ];
    let level = |part: u8| if part == 0 { 0 } else { 55 + part * 40 };
    match index {
        0..16 => FIRST[usize::from(index)],
        16..232 => {
            let at = index - 16;
            Rgb(level(at / 36), level(at / 6 % 6), level(at % 6))
        }
        _ => {
            let grey = 8 + (index - 232) * 10;
            Rgb(grey, grey, grey)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<OwnTheme, String> {
        OwnTheme::read(&ThemeFile { name: "mine".into(), text: text.into(), ..ThemeFile::default() })
    }

    /// As they are in the wild: names, sides, numbers, and grounds that belong to the terminal.
    #[test]
    fn the_flat_format_is_read() {
        let theme = read(
            r##"{"$schema": "https://opencode.ai/theme.json",
                "defs": {"night": "#1a1b26", "snow": "#fff", "blue": "#7aa2f7"},
                "theme": {"primary": {"dark": "blue", "light": "#2e7de9"}, "text": "snow", "error": 1,
                    "background": {"dark": "night", "light": "none"}, "textMuted": "accent", "accent": "#565f89"}}"##,
        )
        .unwrap();
        assert_eq!((theme.dark.paper, theme.light.paper), (Some(Rgb(0x1a, 0x1b, 0x26)), None));
        assert_eq!(
            (theme.dark.accent, theme.light.accent),
            (Some(Rgb(0x7a, 0xa2, 0xf7)), Some(Rgb(0x2e, 0x7d, 0xe9)))
        );
        assert_eq!((theme.dark.text, theme.dark.bad), (Some(Rgb(255, 255, 255)), Some(Rgb(205, 49, 49))));
        assert_eq!(theme.dark.soft, Some(Rgb(0x56, 0x5f, 0x89)), "a color of the theme can be a name too");
        assert_eq!(theme.dark.keyword, None, "not said, so it is mixed");
    }

    #[test]
    fn the_newer_format_is_read() {
        let theme = read(
            r##"{"base": {"text": {"base": "$hue.neutral.200", "muted": "$hue.neutral.400"},
                    "background": {"base": "$hue.neutral.800", "raised": {"base": "$hue.neutral.700"}},
                    "syntax": {"keyword": "$hue.accent.200"}},
                "dark": {"hue": {"gray": {"200": "#e0e0e0", "400": "#a0a0a0", "700": "#222222", "800": "#111111"},
                        "purple": {"200": "#9d7cd8", "500": "#5f4688"},
                        "neutral": "$hue.gray", "accent": "$hue.purple"}}}"##,
        )
        .unwrap();
        assert_eq!((theme.dark.text, theme.dark.paper), (Some(Rgb(0xe0, 0xe0, 0xe0)), Some(Rgb(17, 17, 17))));
        assert_eq!(
            (theme.dark.keyword, theme.dark.accent),
            (Some(Rgb(0x9d, 0x7c, 0xd8)), Some(Rgb(0x5f, 0x46, 0x88)))
        );
        assert_eq!(theme.light, theme.dark, "the only side there is");
    }

    #[test]
    fn a_mistake_is_named() {
        for (text, part) in [
            ("{", "EOF"),
            ("{}", "it has no \"theme\""),
            (r##"{"theme": {"text": "#12"}}"##, "text is no color: \"#12\""),
            (r##"{"theme": {"text": "sky"}}"##, "text is \"sky\", and nothing has this name"),
            (r##"{"defs": {"a": "b", "b": "a"}, "theme": {"text": "a"}}"##, "points at itself"),
            (r##"{"theme": {"text": 900}}"##, "text is no color: 900"),
            (r##"{"theme": {"text": "#äöü"}}"##, "is no color"),
        ] {
            let why = read(text).unwrap_err();
            assert!(why.starts_with("The theme mine can't be used: ") && why.contains(part), "{why}");
        }
    }
}
