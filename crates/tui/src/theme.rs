//! Colors, mixed from the terminal's own.
//!
//! The person has already chosen a background and a text color. Every grey here is a mix of
//! those two, so the screen looks at home in any terminal theme; the accent and the few
//! signal colors are moved towards the text color until they are readable.

use std::sync::Arc;

use crate::{
    own_theme::OwnTheme,
    style::{Ink, Paper, Style},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// How many colors the terminal can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Depth {
    /// `NO_COLOR`, or a terminal without colors: weight and signs carry the meaning.
    None,
    Sixteen,
    #[default]
    Many,
    True,
}

/// The accent of Blink.
const ACCENT: Rgb = Rgb(0x4c, 0x7d, 0xff);
const GOOD: Rgb = Rgb(0x3f, 0xb0, 0x6b);
const BAD: Rgb = Rgb(0xe5, 0x53, 0x4b);
const WARN: Rgb = Rgb(0xd0, 0x8b, 0x1d);
const KEYWORD: Rgb = Rgb(0x9a, 0x7c, 0xf0);
const STRING: Rgb = Rgb(0x4f, 0xa8, 0x7a);
const NUMBER: Rgb = Rgb(0xc9, 0x8a, 0x4b);
const TYPE: Rgb = Rgb(0x3e, 0xa3, 0xb8);

/// Blue and orange, which nearly everybody can tell apart.
const GOOD_FOR_ALL: Rgb = Rgb(0x4f, 0xa9, 0xe0);
const BAD_FOR_ALL: Rgb = Rgb(0xdd, 0x6b, 0x1a);

/// Contrast that text needs to be read with ease (WCAG AA), and what the strong theme gives (AAA).
const READABLE: f32 = 4.5;
/// Below this a color of somebody's own theme can't be read (WCAG, for large text), and is changed.
const FAINTEST: f32 = 3.0;
const STRONG: f32 = 7.0;

/// What the person wants the colors to be. By default those of the terminal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Wish {
    /// Paint this ground, whatever the terminal has.
    ground: Option<Ground>,
    is_for_all: bool,
    is_strong: bool,
    is_sixteen: bool,
    own: Option<Arc<OwnTheme>>,
}

/// Colors that a theme of somebody's own names. What it doesn't say is mixed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Colors {
    pub text: Option<Rgb>,
    pub paper: Option<Rgb>,
    pub soft: Option<Rgb>,
    pub faint: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub good: Option<Rgb>,
    pub bad: Option<Rgb>,
    pub warn: Option<Rgb>,
    pub keyword: Option<Rgb>,
    pub string: Option<Rgb>,
    pub number: Option<Rgb>,
    pub kind: Option<Rgb>,
    pub panel: Option<Rgb>,
    pub added: Option<Rgb>,
    pub removed: Option<Rgb>,
}

impl Colors {
    /// Those for words that nobody could read on this ground, with their contrast.
    pub fn unreadable(&self, ground: Option<Ground>) -> Vec<(&'static str, f32)> {
        let Some(paper) = self.paper.or(ground.map(|ground| ground.paper)) else { return Vec::new() };
        let all = [
            ("text", self.text),
            ("muted text", self.soft),
            ("the accent", self.accent),
            ("success", self.good),
            ("errors", self.bad),
            ("warnings", self.warn),
            ("keywords", self.keyword),
            ("strings", self.string),
            ("numbers", self.number),
            ("types", self.kind),
        ];
        let contrasts = all.into_iter().filter_map(|(name, color)| Some((name, contrast(color?, paper))));
        contrasts.filter(|(_, found)| *found < FAINTEST).collect()
    }
}

/// The themes to choose from, and what each is like.
pub const THEMES: &[(&str, &str)] = &[
    ("auto", "The colors of your terminal"),
    ("dark", "Light text on a dark ground"),
    ("light", "Dark text on a white ground"),
    ("colorblind", "Blue and orange in place of green and red"),
    ("contrast", "Stronger greys and colors"),
    ("ansi", "Only the 16 colors of your terminal"),
];

impl Wish {
    pub fn own(theme: Arc<OwnTheme>) -> Self {
        Self { own: Some(theme), ..Self::default() }
    }

    /// `auto`, or words of the list joined, such as `dark-colorblind`. Names of other agents'
    /// themes mean the same here.
    pub fn named(name: &str) -> Option<Self> {
        let mut wish = Self::default();
        for word in name.split('-') {
            match word {
                "auto" | "system" => {}
                "dark" => wish.ground = Some(Ground::DARK),
                "light" => wish.ground = Some(Ground::LIGHT),
                "colorblind" | "daltonized" => wish.is_for_all = true,
                "contrast" => wish.is_strong = true,
                "ansi" => wish.is_sixteen = true,
                _ => return None,
            }
        }
        if wish.is_sixteen {
            // Those colors belong to the terminal's own ground.
            wish.ground = None;
        }
        Some(wish)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub depth: Depth,
    /// `None` until the terminal said what they are.
    ground: Option<Ground>,
    /// Text and background when they aren't the terminal's own. Then every cell needs them.
    paints: (Option<Rgb>, Option<Rgb>),
    palette: Palette,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ground {
    pub text: Rgb,
    pub paper: Rgb,
}

#[derive(Debug, Clone, PartialEq)]
struct Palette {
    inks: Inks,
    papers: Option<Papers>,
}

/// Colors for words, readable on one background.
#[derive(Debug, Clone, PartialEq)]
struct Inks {
    soft: Rgb,
    faint: Rgb,
    accent: Rgb,
    good: Rgb,
    bad: Rgb,
    warn: Rgb,
    keyword: Rgb,
    string: Rgb,
    number: Rgb,
    kind: Rgb,
}

/// Backgrounds are only used when the terminal's own is known: a guess could hide the text.
#[derive(Debug, Clone, PartialEq)]
struct Papers {
    panel: Sheet,
    added: Sheet,
    added_word: Sheet,
    removed: Sheet,
    removed_word: Sheet,
    selected: Sheet,
    found: Sheet,
    current: Sheet,
}

/// A background, with the colors that can be read on it.
#[derive(Debug, Clone, PartialEq)]
struct Sheet {
    color: Rgb,
    inks: Inks,
}

impl Ground {
    pub const DARK: Self = Self { text: Rgb(0xd9, 0xdc, 0xe3), paper: Rgb(0x0e, 0x10, 0x15) };
    pub const LIGHT: Self = Self { text: Rgb(0x1f, 0x23, 0x2b), paper: Rgb(0xff, 0xff, 0xff) };

    pub fn is_dark(self) -> bool {
        luminance(self.paper) < luminance(self.text)
    }
}

impl Wish {
    fn good_and_bad(&self) -> (Rgb, Rgb) {
        if self.is_for_all { (GOOD_FOR_ALL, BAD_FOR_ALL) } else { (GOOD, BAD) }
    }
}

impl Theme {
    pub fn new(depth: Depth, ground: Option<Ground>) -> Self {
        Self::wanted(&Wish::default(), depth, ground)
    }

    /// The colors the person wants, on a terminal that can show `depth` and has `ground`.
    pub fn wanted(wish: &Wish, depth: Depth, ground: Option<Ground>) -> Self {
        if let Some(own) = wish.own.as_ref().filter(|_| matches!(depth, Depth::Many | Depth::True)) {
            return Self::from_file(own, wish, depth, ground);
        }
        let depth = if wish.is_sixteen && depth != Depth::None { Depth::Sixteen } else { depth };
        // A ground of our own needs colors that aren't the person's to change.
        let own = wish.ground.filter(|_| matches!(depth, Depth::Many | Depth::True));
        // Text and background too close to tell apart: the answer can't be right.
        let ground = own.or(ground).filter(|ground| contrast(ground.text, ground.paper) >= 3.0);
        let palette = ground.map_or_else(
            || Palette::for_any_ground(wish),
            |ground| Palette::mixed(ground, wish, &Colors::default()),
        );
        Self { depth, ground, paints: (own.map(|own| own.text), own.map(|own| own.paper)), palette }
    }

    fn from_file(theme: &OwnTheme, wish: &Wish, depth: Depth, ground: Option<Ground>) -> Self {
        let colors = theme.for_ground(ground);
        let Some(paper) = colors.paper.or(ground.map(|ground| ground.paper)) else {
            // It leaves the background to the terminal, and that one doesn't say what it is.
            return Self {
                depth,
                ground: None,
                paints: (None, None),
                palette: Palette::for_any_ground(wish),
            };
        };
        let usual = if luminance(paper) < 0.18 { Ground::DARK.text } else { Ground::LIGHT.text };
        let text = colors.text.or(ground.filter(|_| colors.paper.is_none()).map(|ground| ground.text));
        // Whatever a file says: a question about a command can always be read.
        let farthest = if luminance(paper) < 0.18 { Rgb(255, 255, 255) } else { Rgb(0, 0, 0) };
        let text = until_readable(text.unwrap_or(usual), farthest, paper, READABLE);
        let ground = Ground { text, paper };
        let paints = (Some(text), colors.paper);
        Self { depth, ground: Some(ground), paints, palette: Palette::mixed(ground, wish, colors) }
    }

    /// Does an empty cell need a color too?
    pub fn paints(&self) -> bool {
        self.paints.1.is_some()
    }

    pub fn ground(&self) -> Option<Ground> {
        self.ground
    }

    /// Write the codes that turn on `style`, starting from a reset.
    pub fn write(&self, style: Style, out: &mut Vec<u8>) {
        out.extend_from_slice(b"\x1b[0");
        for (on, code) in
            [(style.bold, b"1"), (style.italic, b"3"), (style.underline, b"4"), (style.strike, b"9")]
        {
            if on {
                out.push(b';');
                out.extend_from_slice(code);
            }
        }
        match self.depth {
            Depth::None => self.write_plain(style, out),
            Depth::Sixteen => write_sixteen(style, out),
            Depth::Many | Depth::True => self.write_mixed(style, out),
        }
        out.push(b'm');
    }

    fn write_plain(&self, style: Style, out: &mut Vec<u8>) {
        if matches!(style.paper, Paper::Selected | Paper::CurrentMatch) {
            out.extend_from_slice(b";7");
        } else if matches!(style.paper, Paper::Match | Paper::AddedWord | Paper::RemovedWord) {
            out.extend_from_slice(b";4");
        } else if style.ink == Ink::Accent && !style.bold {
            out.extend_from_slice(b";1");
        }
    }

    fn write_mixed(&self, style: Style, out: &mut Vec<u8>) {
        let (own_text, own_paper) = self.paints;
        if let Ink::Ansi(index) = style.ink {
            write_number(b";38;5;", index, out);
        } else if let Some(color) = self.palette.ink(style.ink, style.paper).or(own_text) {
            self.write_color(b'3', color, out);
        }
        match (self.palette.paper(style.paper).or(own_paper), style.paper) {
            (Some(color), _) => self.write_color(b'4', color, out),
            (None, Paper::Selected | Paper::CurrentMatch) => out.extend_from_slice(b";7"),
            (None, Paper::Match | Paper::AddedWord | Paper::RemovedWord) => out.extend_from_slice(b";4"),
            (None, _) => {}
        }
    }

    fn write_color(&self, layer: u8, color: Rgb, out: &mut Vec<u8>) {
        out.extend_from_slice(&[b';', layer, b'8']);
        if self.depth == Depth::True {
            out.extend_from_slice(b";2");
            for part in [color.0, color.1, color.2] {
                write_number(b";", part, out);
            }
        } else {
            write_number(b";5;", nearest_of_256(color), out);
        }
    }

    /// The colors of `style` for a picture: text, background.
    pub fn colors(&self, style: Style) -> (Rgb, Option<Rgb>) {
        let ground = self.ground.unwrap_or(Ground::DARK);
        (self.palette.ink(style.ink, style.paper).unwrap_or(ground.text), self.palette.paper(style.paper))
    }
}

impl Palette {
    fn mixed(ground: Ground, wish: &Wish, own: &Colors) -> Self {
        let Ground { text, paper } = ground;
        let (good, bad) = wish.good_and_bad();
        let (good, bad) = (own.good.unwrap_or(good), own.bad.unwrap_or(bad));
        let (accent, warn) = (own.accent.unwrap_or(ACCENT), own.warn.unwrap_or(WARN));
        let on = |color: Rgb| Sheet { color, inks: Inks::on(color, text, wish, own) };
        let sheet = |color: Rgb, amount: f32| on(mix(paper, color, amount));
        // One that a file names comes closer to the background until text can be read on it.
        let named = |color: Option<Rgb>, otherwise: Sheet| {
            let wanted = READABLE.min(contrast(text, paper) * 0.8);
            let steps = (0..=20).map(|step| color.map(|color| mix(color, paper, step as f32 / 20.0)));
            steps.flatten().find(|color| contrast(text, *color) >= wanted).map_or(otherwise, on)
        };
        // Pale blue and pale orange need more color to look different than green and red do.
        let (added, removed) = if wish.is_for_all { (0.18, 0.18) } else { (0.13, 0.12) };
        Self {
            inks: Inks::on(paper, text, wish, own),
            papers: Some(Papers {
                panel: named(own.panel, sheet(text, if ground.is_dark() { 0.055 } else { 0.04 })),
                added: named(own.added, sheet(good, added)),
                added_word: sheet(good, 0.32),
                removed: named(own.removed, sheet(bad, removed)),
                removed_word: sheet(bad, 0.30),
                selected: sheet(accent, 0.28),
                found: sheet(warn, 0.25),
                current: sheet(warn, 0.55),
            }),
        }
    }

    /// Readable on black and on white alike, for a terminal that doesn't say which it is.
    fn for_any_ground(wish: &Wish) -> Self {
        let middle = between_black_and_white;
        let (good, bad) = wish.good_and_bad();
        let inks = Inks {
            soft: Rgb(0x76, 0x76, 0x76),
            faint: Rgb(0x76, 0x76, 0x76),
            accent: middle(ACCENT),
            good: middle(good),
            bad: middle(bad),
            warn: middle(WARN),
            keyword: middle(KEYWORD),
            string: middle(STRING),
            number: middle(NUMBER),
            kind: middle(TYPE),
        };
        Self { inks, papers: None }
    }

    /// The color of words on this background. `None` is the text color itself.
    fn ink(&self, ink: Ink, paper: Paper) -> Option<Rgb> {
        let inks = self.sheet(paper).map_or(&self.inks, |sheet| &sheet.inks);
        Some(match ink {
            Ink::Text | Ink::Ansi(_) => return None,
            Ink::Soft | Ink::Comment => inks.soft,
            Ink::Faint => inks.faint,
            Ink::Accent => inks.accent,
            Ink::Good => inks.good,
            Ink::Bad => inks.bad,
            Ink::Warn => inks.warn,
            Ink::Keyword => inks.keyword,
            Ink::Str => inks.string,
            Ink::Number => inks.number,
            Ink::Type => inks.kind,
        })
    }

    fn paper(&self, paper: Paper) -> Option<Rgb> {
        self.sheet(paper).map(|sheet| sheet.color)
    }

    fn sheet(&self, paper: Paper) -> Option<&Sheet> {
        let papers = self.papers.as_ref()?;
        Some(match paper {
            Paper::None => return None,
            Paper::Panel => &papers.panel,
            Paper::Added => &papers.added,
            Paper::AddedWord => &papers.added_word,
            Paper::Removed => &papers.removed,
            Paper::RemovedWord => &papers.removed_word,
            Paper::Selected => &papers.selected,
            Paper::Match => &papers.found,
            Paper::CurrentMatch => &papers.current,
        })
    }
}

impl Inks {
    /// Mixed so that each can be read on `paper`.
    fn on(paper: Rgb, text: Rgb, wish: &Wish, own: &Colors) -> Self {
        let (good, bad) = wish.good_and_bad();
        let wanted = if wish.is_strong { STRONG } else { READABLE };
        let readable = |color: Rgb| until_readable(color, text, paper, wanted);
        // Colored code sits closer to the text color, so a page of it stays quiet.
        let quiet = |color: Rgb| readable(mix(color, text, 0.22));
        // A color from a file is taken as it is, as long as it can be read at all.
        let or = |own: Option<Rgb>, mixed: Rgb| match own {
            Some(own) if contrast(own, paper) >= FAINTEST => own,
            Some(own) => readable(own),
            None => mixed,
        };
        Self {
            soft: or(own.soft, readable(mix(paper, text, 0.56))),
            faint: own.faint.unwrap_or_else(|| mix(paper, text, if wish.is_strong { 0.5 } else { 0.22 })),
            accent: or(own.accent, readable(ACCENT)),
            good: or(own.good, readable(good)),
            bad: or(own.bad, readable(bad)),
            warn: or(own.warn, readable(WARN)),
            keyword: or(own.keyword, quiet(KEYWORD)),
            string: or(own.string, quiet(STRING)),
            number: or(own.number, quiet(NUMBER)),
            kind: or(own.kind, quiet(TYPE)),
        }
    }
}

/// The terminal's own 16 colors. Bright black is never used: many themes hide it.
fn write_sixteen(style: Style, out: &mut Vec<u8>) {
    let code: &[u8] = match style.ink {
        Ink::Text | Ink::Soft | Ink::Faint | Ink::Comment | Ink::Ansi(_) => b"",
        Ink::Accent => b";34",
        Ink::Good | Ink::Str => b";32",
        Ink::Bad => b";31",
        Ink::Warn | Ink::Number => b";33",
        Ink::Keyword => b";35",
        Ink::Type => b";36",
    };
    out.extend_from_slice(code);
    if let Ink::Ansi(index @ 0..=7) = style.ink {
        out.extend_from_slice(&[b';', b'3', b'0' + index]);
    }
    match style.paper {
        Paper::Selected | Paper::CurrentMatch => out.extend_from_slice(b";7"),
        Paper::Match | Paper::AddedWord | Paper::RemovedWord => out.extend_from_slice(b";4"),
        Paper::None | Paper::Panel | Paper::Added | Paper::Removed => {}
    }
}

fn write_number(before: &[u8], number: u8, out: &mut Vec<u8>) {
    out.extend_from_slice(before);
    if number >= 100 {
        out.push(b'0' + number / 100);
    }
    if number >= 10 {
        out.push(b'0' + number / 10 % 10);
    }
    out.push(b'0' + number % 10);
}

/// `amount` of `b` in `a`.
fn mix(a: Rgb, b: Rgb, amount: f32) -> Rgb {
    let part = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    Rgb(part(a.0, b.0), part(a.1, b.1), part(a.2, b.2))
}

fn luminance(color: Rgb) -> f32 {
    let part = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(color.0) + 0.7152 * part(color.1) + 0.0722 * part(color.2)
}

pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn until_readable(color: Rgb, text: Rgb, paper: Rgb, wanted: f32) -> Rgb {
    // As much as the text itself has, when the person's own colors have less than we ask for.
    let wanted = wanted.min(contrast(text, paper) * 0.8);
    (0..=20)
        .map(|step| mix(color, text, step as f32 / 20.0))
        .find(|color| contrast(*color, paper) >= wanted)
        .unwrap_or(text)
}

fn between_black_and_white(color: Rgb) -> Rgb {
    let (black, white) = (Rgb(0, 0, 0), Rgb(255, 255, 255));
    let balance = |color: Rgb| contrast(color, black) - contrast(color, white);
    let towards = if balance(color) > 0.0 { black } else { white };
    (0..=100)
        .map(|step| mix(color, towards, step as f32 / 100.0))
        .min_by(|a, b| balance(*a).abs().total_cmp(&balance(*b).abs()))
        .unwrap_or(color)
}

pub fn nearest_of_256(color: Rgb) -> u8 {
    let level = |value: u8| match value {
        0..48 => 0u8,
        48..115 => 1,
        _ => (value - 35) / 40,
    };
    let value = |level: u8| if level == 0 { 0u8 } else { 55 + level * 40 };
    let cube = [level(color.0), level(color.1), level(color.2)];
    let in_cube = Rgb(value(cube[0]), value(cube[1]), value(cube[2]));
    let mean = (u16::from(color.0) + u16::from(color.1) + u16::from(color.2)) / 3;
    let step = (mean.saturating_sub(3) / 10).min(23) as u8;
    let grey = Rgb(8 + step * 10, 8 + step * 10, 8 + step * 10);
    let distance = |other: Rgb| {
        [(color.0, other.0), (color.1, other.1), (color.2, other.2)]
            .iter()
            .map(|(a, b)| u32::from(a.abs_diff(*b)).pow(2))
            .sum::<u32>()
    };
    if distance(grey) < distance(in_cube) { 232 + step } else { 16 + 36 * cube[0] + 6 * cube[1] + cube[2] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{self, TEXT};

    const GROUNDS: [(&str, Rgb, Rgb); 6] = [
        ("dark", Ground::DARK.text, Ground::DARK.paper),
        ("light", Ground::LIGHT.text, Ground::LIGHT.paper),
        ("black", Rgb(255, 255, 255), Rgb(0, 0, 0)),
        ("solarized dark", Rgb(0x83, 0x94, 0x96), Rgb(0x00, 0x2b, 0x36)),
        ("solarized light", Rgb(0x65, 0x7b, 0x83), Rgb(0xfd, 0xf6, 0xe3)),
        ("dracula", Rgb(0xf8, 0xf8, 0xf2), Rgb(0x28, 0x2a, 0x36)),
    ];

    const WORDS: [Ink; 10] = [
        Ink::Soft,
        Ink::Accent,
        Ink::Good,
        Ink::Bad,
        Ink::Warn,
        Ink::Keyword,
        Ink::Str,
        Ink::Number,
        Ink::Type,
        Ink::Comment,
    ];

    /// TUI-161, TUI-162, TUI-167
    #[test]
    fn everything_with_words_is_readable_in_every_theme() {
        for (name, text, paper) in GROUNDS {
            let theme = Theme::new(Depth::True, Some(Ground { text, paper }));
            let wanted = 4.5f32.min(contrast(text, paper) * 0.8);
            for ink in WORDS {
                let (color, _) = theme.colors(Style::ink(ink));
                assert!(contrast(color, paper) >= wanted - 0.01, "{name}: {ink:?} {color:?}");
            }
            for paper in [Paper::Panel, Paper::Added, Paper::Removed, Paper::Selected] {
                let (color, behind) = theme.colors(TEXT.on(paper));
                let most = contrast(color, behind.unwrap());
                assert!(most >= wanted * 0.75, "{name}: {paper:?}");
                // On a colored row as well, such as the numbers of the lines of a change.
                for ink in WORDS {
                    let (color, behind) = theme.colors(Style::ink(ink).on(paper));
                    let found = contrast(color, behind.unwrap());
                    assert!(found >= 4.5f32.min(most * 0.8) - 0.01, "{name}: {ink:?} on {paper:?} {found}");
                }
            }
        }
    }

    /// TUI-157
    #[test]
    fn without_an_answer_the_colors_work_on_black_and_on_white() {
        for ground in [None, Some(Ground { text: Rgb(9, 9, 9), paper: Rgb(0, 0, 0) })] {
            let theme = Theme::new(Depth::True, ground);
            for ink in WORDS {
                let (color, _) = theme.colors(Style::ink(ink));
                assert!(contrast(color, Rgb(0, 0, 0)) >= 4.4, "{ink:?} on black");
                assert!(contrast(color, Rgb(255, 255, 255)) >= 4.4, "{ink:?} on white");
            }
            assert_eq!(theme.colors(TEXT.on(Paper::Added)).1, None);
        }
    }

    /// CC-868, TUI-162: a ground of our own is painted with its text, wherever something stands.
    #[test]
    fn a_chosen_theme_paints_its_own_ground() {
        let light = Theme::wanted(&Wish::named("light").unwrap(), Depth::True, Some(Ground::DARK));
        let mut out = Vec::new();
        light.write(TEXT, &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), "\x1b[0;38;2;31;35;43;48;2;255;255;255m");
        let ansi = Theme::wanted(&Wish::named("dark-ansi").unwrap(), Depth::True, Some(Ground::LIGHT));
        assert_eq!((ansi.depth, ansi.paints()), (Depth::Sixteen, false));
        assert_eq!(Wish::named("custom:mine"), None);
        assert!(THEMES.iter().all(|(name, _)| Wish::named(name).is_some()));
    }

    /// F-0699: the colors of a file count as they are, and none of them can hide a word.
    #[test]
    fn a_theme_from_a_file_is_used_and_always_readable() {
        let night = Rgb(0x1a, 0x1b, 0x26);
        let own = |text, soft, panel| {
            let dark = Colors {
                text,
                paper: Some(night),
                soft,
                panel,
                keyword: Some(Rgb(0x9d, 0x7c, 0xd8)),
                ..Colors::default()
            };
            let theme = OwnTheme { name: "mine".into(), light: dark.clone(), dark };
            Theme::wanted(&Wish::own(Arc::new(theme)), Depth::True, Some(Ground::LIGHT))
        };
        let good = own(Some(Rgb(0xc0, 0xca, 0xf5)), Some(Rgb(0x7a, 0x82, 0xad)), None);
        assert_eq!(good.colors(Style::ink(Ink::Keyword)).0, Rgb(0x9d, 0x7c, 0xd8));
        assert_eq!(good.colors(Style::ink(Ink::Soft)).0, Rgb(0x7a, 0x82, 0xad));
        assert_eq!((good.paints(), good.ground().unwrap().paper), (true, night));
        // Text in the color of the background, and a panel in the color of the text.
        let bad = own(Some(night), Some(night), Some(Rgb(255, 255, 255)));
        for (style, wanted) in [(TEXT, 4.5), (Style::ink(Ink::Soft), 3.0), (TEXT.on(Paper::Panel), 3.0)] {
            let (ink, paper) = bad.colors(style);
            let ink = if style.ink == Ink::Text { bad.ground().unwrap().text } else { ink };
            assert!(contrast(ink, paper.unwrap_or(night)) >= wanted, "{style:?}");
        }
    }

    /// Seen by somebody without red or green receptors the two must still differ, by their blue.
    #[test]
    fn good_and_bad_can_be_told_apart_by_everybody() {
        for ground in [Ground::DARK, Ground::LIGHT] {
            let theme = Theme::wanted(&Wish::named("colorblind").unwrap(), Depth::True, Some(ground));
            for (a, b) in [(style::GOOD, style::BAD), (TEXT.on(Paper::Added), TEXT.on(Paper::Removed))] {
                let blue = |style: Style| {
                    let (ink, paper) = theme.colors(style);
                    i32::from(paper.unwrap_or(ink).2)
                };
                assert!((blue(a) - blue(b)).abs() >= 24, "{ground:?} {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn the_strong_theme_is_stronger() {
        for ground in [Ground::DARK, Ground::LIGHT] {
            let theme = Theme::wanted(&Wish::named("contrast").unwrap(), Depth::True, Some(ground));
            for ink in WORDS {
                assert!(contrast(theme.colors(Style::ink(ink)).0, ground.paper) >= 6.99, "{ink:?}");
            }
        }
    }

    fn codes(depth: Depth, style: Style) -> String {
        let mut out = Vec::new();
        Theme::new(depth, Some(Ground::DARK)).write(style, &mut out);
        String::from_utf8(out).unwrap()
    }

    /// TUI-160, TUI-163
    #[test]
    fn only_codes_the_terminal_knows_are_sent() {
        assert_eq!(codes(Depth::True, style::ACCENT), "\x1b[0;38;2;76;125;255m");
        assert_eq!(codes(Depth::Many, style::ACCENT), "\x1b[0;38;5;69m");
        assert_eq!(codes(Depth::Sixteen, style::ACCENT.bold()), "\x1b[0;1;34m");
        assert_eq!(codes(Depth::None, style::ACCENT), "\x1b[0;1m");
        assert_eq!(codes(Depth::None, TEXT.on(Paper::Selected)), "\x1b[0;7m");
        assert_eq!(codes(Depth::None, style::BAD), "\x1b[0m");
    }
}
