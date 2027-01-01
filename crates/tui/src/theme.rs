//! Colors, mixed from the terminal's own.
//!
//! The person has already chosen a background and a text color. Every grey here is a mix of
//! those two, so the screen looks at home in any terminal theme; the accent and the few
//! signal colors are moved towards the text color until they are readable.

use std::sync::Arc;

use crate::{
    app::Look,
    own_theme::OwnTheme,
    style::{Ink, Paper, Style, Tint},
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

/// The colors of Blink, for a dark ground and for a light one.
struct Tones {
    brand: Rgb,
    /// The same blue for words.
    accent: Rgb,
    good: Rgb,
    bad: Rgb,
    warn: Rgb,
    rose: Rgb,
    keyword: Rgb,
    string: Rgb,
    number: Rgb,
    kind: Rgb,
    /// What fills the context window, in the order of [`Tint`]. Blink's blue is the conversation, and greys are what is
    /// ours. Two that stand beside each other differ in lightness too.
    filling: [Rgb; 8],
}

const ON_DARK: Tones = Tones {
    brand: Rgb(0x4c, 0x7d, 0xff),
    accent: Rgb(0x91, 0xb4, 0xff),
    good: Rgb(0x66, 0xdf, 0xb0),
    bad: Rgb(0xff, 0x9b, 0x9e),
    warn: Rgb(0xff, 0xca, 0x7b),
    rose: Rgb(0xff, 0x79, 0x92),
    keyword: Rgb(0xc7, 0xaf, 0xff),
    string: Rgb(0x66, 0xdf, 0xb0),
    number: Rgb(0x85, 0xdb, 0xef),
    kind: Rgb(0x85, 0xdb, 0xef),
    filling: [
        Rgb(0x5d, 0x66, 0x78),
        Rgb(0x98, 0xa2, 0xb6),
        Rgb(0x7a, 0x63, 0xc9),
        Rgb(0xb9, 0xa6, 0xf2),
        Rgb(0x2f, 0x8f, 0x9a),
        Rgb(0x4c, 0x7d, 0xff),
        Rgb(0x8f, 0xd0, 0xf5),
        Rgb(0xc7, 0x7b, 0xd6),
    ],
};
const ON_LIGHT: Tones = Tones {
    brand: Rgb(0x29, 0x5c, 0xe8),
    accent: Rgb(0x20, 0x4f, 0xcf),
    good: Rgb(0x00, 0x69, 0x4a),
    bad: Rgb(0xa0, 0x29, 0x43),
    warn: Rgb(0x8a, 0x4a, 0x00),
    rose: Rgb(0xd6, 0x40, 0x5c),
    keyword: Rgb(0x68, 0x41, 0xb2),
    string: Rgb(0x00, 0x69, 0x4a),
    number: Rgb(0x00, 0x60, 0x81),
    kind: Rgb(0x00, 0x60, 0x81),
    filling: [
        Rgb(0x8a, 0x93, 0xa5),
        Rgb(0x5b, 0x64, 0x75),
        Rgb(0x9d, 0x86, 0xe0),
        Rgb(0x5f, 0x45, 0xad),
        Rgb(0x2f, 0x96, 0xa1),
        Rgb(0x29, 0x5c, 0xe8),
        Rgb(0x4d, 0x9f, 0xdb),
        Rgb(0xa2, 0x4b, 0xb5),
    ],
};

/// The colors of Blink itself, which no theme changes. Where nobody knows the ground, they are those of the text.
#[derive(Debug, Clone, PartialEq)]
struct Ours {
    /// Of the large name: the first color and the last, a letter before it is lit, and the gleam.
    name: [Rgb; 4],
}

const OURS_ON_DARK: Ours =
    Ours { name: [Rgb(255, 255, 255), Rgb(64, 116, 255), Rgb(38, 46, 66), Rgb(255, 255, 255)] };
const OURS_ON_LIGHT: Ours =
    Ours { name: [Rgb(10, 10, 10), Rgb(37, 99, 235), Rgb(222, 228, 240), Rgb(37, 99, 235)] };

/// Words on a badge are one of these, whichever can be read better.
const TAGS: [Rgb; 2] = [Rgb(0x06, 0x11, 0x28), Rgb(0xff, 0xff, 0xff)];

/// Blue and orange, which nearly everybody can tell apart, for a dark ground and for a light one.
const GOOD_FOR_ALL: [Rgb; 2] = [Rgb(0x6c, 0xbd, 0xee), Rgb(0x0b, 0x5f, 0x96)];
const BAD_FOR_ALL: [Rgb; 2] = [Rgb(0xff, 0x9e, 0x57), Rgb(0x9c, 0x42, 0x00)];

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

    /// What the settings say. The colors of the terminal in place of a theme that can't be read.
    pub fn of(look: &Look) -> Self {
        let own = || OwnTheme::read(look.theme_file.as_ref()?).ok().map(|theme| Self::own(Arc::new(theme)));
        Self::named(&look.theme).or_else(own).unwrap_or_default()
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
    badges: Badges,
    ours: Option<Ours>,
}

/// They have their own words on them, so they can be read on any background.
#[derive(Debug, Clone, PartialEq)]
struct Badges {
    brand: Sheet,
    slate: Sheet,
    proved: Sheet,
    asks: Sheet,
    failed: Sheet,
}

impl Badges {
    /// In the colors that the same words have, so that a sign can go on beside its badge.
    fn of(inks: &Inks) -> Self {
        let badge = |color: Rgb| {
            let read = |tag: &Rgb| contrast(*tag, color);
            let tag = TAGS.into_iter().max_by(|a, b| read(a).total_cmp(&read(b))).unwrap_or(TAGS[0]);
            Sheet { color, inks: Inks::only(tag) }
        };
        Self {
            brand: badge(inks.brand),
            slate: badge(inks.past),
            proved: badge(inks.good),
            asks: badge(inks.warn),
            failed: badge(inks.bad),
        }
    }
}

/// Colors for words, readable on one background.
#[derive(Debug, Clone, PartialEq)]
struct Inks {
    soft: Rgb,
    past: Rgb,
    faint: Rgb,
    accent: Rgb,
    good: Rgb,
    bad: Rgb,
    warn: Rgb,
    rose: Rgb,
    keyword: Rgb,
    string: Rgb,
    number: Rgb,
    kind: Rgb,
    brand: Rgb,
    /// Each as it is, and quiet.
    filling: [[Rgb; 2]; 8],
    unfilled: Rgb,
    /// `None` is the text color.
    tag: Option<Rgb>,
}

/// Backgrounds are only used when the terminal's own is known: a guess could hide the text.
#[derive(Debug, Clone, PartialEq)]
struct Papers {
    panel: Sheet,
    added: Sheet,
    added_word: Sheet,
    passed: Sheet,
    removed: Sheet,
    removed_word: Sheet,
    field: Sheet,
    chosen: Sheet,
    careful: Sheet,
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

impl Tones {
    /// What a file names goes before ours.
    fn wanted(is_dark: bool, wish: &Wish, own: &Colors) -> Self {
        let ours = if is_dark { &ON_DARK } else { &ON_LIGHT };
        let for_all = |colors: [Rgb; 2], ours: Rgb| {
            if wish.is_for_all { colors[usize::from(!is_dark)] } else { ours }
        };
        Self {
            brand: own.accent.unwrap_or(ours.brand),
            accent: own.accent.unwrap_or(ours.accent),
            good: own.good.unwrap_or_else(|| for_all(GOOD_FOR_ALL, ours.good)),
            bad: own.bad.unwrap_or_else(|| for_all(BAD_FOR_ALL, ours.bad)),
            warn: own.warn.unwrap_or(ours.warn),
            rose: ours.rose,
            keyword: own.keyword.unwrap_or(ours.keyword),
            string: own.string.unwrap_or(ours.string),
            number: own.number.unwrap_or(ours.number),
            kind: own.kind.unwrap_or(ours.kind),
            filling: {
                let mut filling = ours.filling;
                filling[Tint::Conversation as usize] = own.accent.unwrap_or(ours.brand);
                filling
            },
        }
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

    /// The same inline code in a terminal message before the full screen opens or after it closes.
    pub fn message(&self, words: &str) -> Vec<u8> {
        let line = crate::text::Line::with_code(&crate::text::prose(words), crate::style::TEXT);
        if self.depth == Depth::None {
            return line.text.into_bytes();
        }
        let mut out = Vec::new();
        let mut start = 0;
        for run in line.runs {
            if run.style.ink == Ink::Type {
                self.write(run.style, &mut out);
            }
            out.extend_from_slice(&line.text.as_bytes()[start..run.end]);
            if run.style.ink == Ink::Type {
                out.extend_from_slice(b"\x1b[0m");
            }
            start = run.end;
        }
        out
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
        if is_strong(style.paper) {
            out.extend_from_slice(b";7");
        } else if matches!(style.paper, Paper::Match | Paper::AddedWord | Paper::RemovedWord) {
            out.extend_from_slice(b";4");
        } else if style.ink == Ink::Accent && !style.bold {
            out.extend_from_slice(b";1");
        }
    }

    fn write_mixed(&self, style: Style, out: &mut Vec<u8>) {
        let (own_text, own_paper) = self.paints;
        // Some terminals have a color of its own for bold words, and it may not fit the ground.
        let own_text = own_text.or(self.ground.filter(|_| style.bold).map(|ground| ground.text));
        if let Ink::Ansi(index) = style.ink {
            write_number(b";38;5;", index, out);
        } else if let Some(color) = self.palette.ink(style.ink, style.paper).or(own_text) {
            self.write_color(b'3', color, out);
        }
        match (self.palette.paper(style.paper).or(own_paper), style.paper) {
            (Some(color), _) => self.write_color(b'4', color, out),
            (None, paper) if is_strong(paper) => out.extend_from_slice(b";7"),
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
        let is_dark = ground.is_dark();
        let tones = Tones::wanted(is_dark, wish, own);
        let on = |color: Rgb| Sheet { color, inks: Inks::on(color, text, wish, own, &tones) };
        let sheet = |color: Rgb, amount: f32| on(mix(paper, color, amount));
        // One that a file names comes closer to the background until text can be read on it.
        let named = |color: Option<Rgb>, otherwise: Sheet| {
            let wanted = READABLE.min(contrast(text, paper) * 0.8);
            let steps = (0..=20).map(|step| color.map(|color| mix(color, paper, step as f32 / 20.0)));
            steps.flatten().find(|color| contrast(text, *color) >= wanted).map_or(otherwise, on)
        };
        // The same tint needs less color on white than on black.
        let by_ground = |dark: f32, light: f32| if is_dark { dark } else { light };
        // Pale blue and pale orange need more color to look different than green and red do.
        let (added, removed) = if wish.is_for_all { (0.18, 0.18) } else { (0.14, 0.15) };
        let inks = Inks::on(paper, text, wish, own, &tones);
        Self {
            badges: Badges::of(&inks),
            inks,
            ours: Some(if is_dark { OURS_ON_DARK } else { OURS_ON_LIGHT }),
            papers: Some(Papers {
                panel: named(own.panel, sheet(tones.brand, by_ground(0.115, 0.07))),
                added: named(own.added, sheet(tones.good, added)),
                added_word: sheet(tones.good, 0.32),
                passed: sheet(tones.good, by_ground(0.09, 0.06)),
                removed: named(own.removed, sheet(tones.bad, removed)),
                removed_word: sheet(tones.bad, 0.30),
                field: sheet(tones.brand, by_ground(0.115, 0.07)),
                chosen: sheet(tones.brand, by_ground(0.21, 0.13)),
                careful: sheet(tones.warn, by_ground(0.145, 0.12)),
                selected: sheet(tones.brand, by_ground(0.34, 0.22)),
                found: sheet(tones.warn, 0.25),
                current: sheet(tones.warn, 0.45),
            }),
        }
    }

    /// Readable on black and on white alike, for a terminal that doesn't say which it is.
    fn for_any_ground(wish: &Wish) -> Self {
        let middle = between_black_and_white;
        let tones = Tones::wanted(true, wish, &Colors::default());
        let inks = Inks {
            soft: Rgb(0x76, 0x76, 0x76),
            past: Rgb(0x76, 0x76, 0x76),
            faint: Rgb(0x76, 0x76, 0x76),
            accent: middle(tones.brand),
            good: middle(tones.good),
            bad: middle(tones.bad),
            warn: middle(tones.warn),
            rose: middle(tones.rose),
            keyword: middle(tones.keyword),
            string: middle(tones.string),
            number: middle(tones.number),
            kind: middle(tones.kind),
            brand: tones.brand,
            filling: tones.filling.map(|color| [middle(color), Rgb(0x76, 0x76, 0x76)]),
            unfilled: Rgb(0x76, 0x76, 0x76),
            tag: None,
        };
        Self { badges: Badges::of(&inks), inks, papers: None, ours: None }
    }

    /// The color of words on this background. `None` is the text color itself.
    fn ink(&self, ink: Ink, paper: Paper) -> Option<Rgb> {
        if let Ink::Name(at) = ink {
            let [first, last, ..] = self.ours.as_ref()?.name;
            return Some(mix(first, last, f32::from(at) / 255.0));
        }
        let inks = self.sheet(paper).map_or(&self.inks, |sheet| &sheet.inks);
        Some(match ink {
            Ink::Text | Ink::Name(_) | Ink::Ansi(_) => return None,
            Ink::Soft | Ink::Comment => inks.soft,
            Ink::Past => inks.past,
            Ink::Faint => inks.faint,
            Ink::Accent => inks.accent,
            Ink::Good => inks.good,
            Ink::Bad => inks.bad,
            Ink::Warn => inks.warn,
            Ink::Rose => inks.rose,
            Ink::Keyword => inks.keyword,
            Ink::Str => inks.string,
            Ink::Number => inks.number,
            Ink::Type => inks.kind,
            Ink::Brand => inks.brand,
            Ink::Filled { tint, is_quiet } => inks.filling[tint as usize][usize::from(is_quiet)],
            Ink::Unfilled => inks.unfilled,
            Ink::Tag => return inks.tag,
        })
    }

    fn paper(&self, paper: Paper) -> Option<Rgb> {
        match paper {
            Paper::Name { at, lit, hot } => {
                let part = |byte: u8| f32::from(byte) / 255.0;
                let [first, last, dark, gleam] = self.ours.as_ref()?.name;
                Some(mix(mix(dark, mix(first, last, part(at)), part(lit)), gleam, part(hot)))
            }
            _ => self.sheet(paper).map(|sheet| sheet.color),
        }
    }

    fn sheet(&self, paper: Paper) -> Option<&Sheet> {
        match paper {
            Paper::Brand => return Some(&self.badges.brand),
            Paper::Slate => return Some(&self.badges.slate),
            Paper::Proved => return Some(&self.badges.proved),
            Paper::Asks => return Some(&self.badges.asks),
            Paper::Failed => return Some(&self.badges.failed),
            _ => {}
        }
        let papers = self.papers.as_ref()?;
        Some(match paper {
            Paper::None
            | Paper::Brand
            | Paper::Slate
            | Paper::Proved
            | Paper::Asks
            | Paper::Failed
            | Paper::Name { .. } => {
                return None;
            }
            Paper::Field => &papers.field,
            Paper::Chosen => &papers.chosen,
            Paper::Careful => &papers.careful,
            Paper::Panel => &papers.panel,
            Paper::Added => &papers.added,
            Paper::AddedWord => &papers.added_word,
            Paper::Passed => &papers.passed,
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
    fn on(paper: Rgb, text: Rgb, wish: &Wish, own: &Colors, tones: &Tones) -> Self {
        let wanted = if wish.is_strong { STRONG } else { READABLE };
        let readable = |color: Rgb| until_readable(color, text, paper, wanted);
        // A color from a file is taken as it is, as long as it can be read at all.
        let or = |own: Option<Rgb>, mixed: Rgb| match own {
            Some(own) if contrast(own, paper) >= FAINTEST => own,
            Some(own) => readable(own),
            None => mixed,
        };
        Self {
            // A little of the blue, so that it doesn't look like something that is switched off.
            soft: or(own.soft, readable(mix(mix(paper, text, 0.76), tones.brand, 0.12))),
            past: readable(mix(mix(paper, text, 0.62), tones.brand, 0.12)),
            faint: own.faint.unwrap_or_else(|| mix(paper, text, if wish.is_strong { 0.5 } else { 0.22 })),
            accent: or(own.accent, readable(tones.accent)),
            good: or(own.good, readable(tones.good)),
            bad: or(own.bad, readable(tones.bad)),
            warn: or(own.warn, readable(tones.warn)),
            rose: readable(tones.rose),
            keyword: or(own.keyword, readable(tones.keyword)),
            string: or(own.string, readable(tones.string)),
            number: or(own.number, readable(tones.number)),
            kind: or(own.kind, readable(tones.kind)),
            brand: tones.brand,
            filling: tones.filling.map(|color| {
                let color =
                    until_readable(color, text, paper, if wish.is_strong { READABLE } else { FAINTEST });
                [color, mix(paper, color, 0.3)]
            }),
            unfilled: mix(paper, text, if wish.is_strong { 0.2 } else { 0.1 }),
            tag: None,
        }
    }

    /// One color for everything.
    fn only(tag: Rgb) -> Self {
        Self {
            soft: tag,
            past: tag,
            faint: tag,
            accent: tag,
            good: tag,
            bad: tag,
            warn: tag,
            rose: tag,
            keyword: tag,
            string: tag,
            number: tag,
            kind: tag,
            brand: tag,
            filling: [[tag; 2]; 8],
            unfilled: tag,
            tag: Some(tag),
        }
    }
}

/// Without tints it stands out by changing places with the text.
fn is_strong(paper: Paper) -> bool {
    matches!(
        paper,
        Paper::Selected
            | Paper::CurrentMatch
            | Paper::Chosen
            | Paper::Brand
            | Paper::Slate
            | Paper::Proved
            | Paper::Asks
            | Paper::Failed
            | Paper::Name { .. }
    )
}

/// The terminal's own 16 colors. Bright black is never used: many themes hide it.
fn write_sixteen(style: Style, out: &mut Vec<u8>) {
    // A row that changes places with the text has one color, or it would be a patchwork.
    let badge: &[u8] = match style.paper {
        Paper::Brand => b";97;44",
        Paper::Proved => b";30;42",
        Paper::Asks => b";30;43",
        Paper::Failed => b";97;41",
        // Three steps towards the blue.
        Paper::Name { at: 86..=170, .. } => b";104",
        Paper::Name { at: 171.., .. } => b";44",
        Paper::Chosen | Paper::Slate | Paper::Name { .. } => b";7",
        _ => b"",
    };
    if !badge.is_empty() {
        return out.extend_from_slice(badge);
    }
    let code: &[u8] = match style.ink {
        Ink::Name(171..) | Ink::Accent | Ink::Brand => b";34",
        Ink::Name(86..) => b";94",
        Ink::Text | Ink::Soft | Ink::Past | Ink::Faint | Ink::Comment | Ink::Tag => b"",
        Ink::Name(_) | Ink::Ansi(_) => b"",
        Ink::Good | Ink::Str => b";32",
        Ink::Bad => b";31",
        Ink::Warn | Ink::Number => b";33",
        Ink::Keyword | Ink::Rose => b";35",
        Ink::Type => b";36",
        Ink::Unfilled => b"",
        Ink::Filled { tint, .. } => match tint {
            Tint::Program => b"",
            Tint::Tools => b";33",
            Tint::Servers => b";35",
            Tint::Instructions => b";32",
            Tint::Skills => b";95",
            Tint::Conversation => b";34",
            Tint::Results => b";36",
            Tint::Pictures => b";31",
        },
    };
    out.extend_from_slice(code);
    if let Ink::Ansi(index @ 0..=7) = style.ink {
        out.extend_from_slice(&[b';', b'3', b'0' + index]);
    }
    match style.paper {
        Paper::Selected | Paper::CurrentMatch => out.extend_from_slice(b";7"),
        Paper::Match | Paper::AddedWord | Paper::RemovedWord => out.extend_from_slice(b";4"),
        _ => {}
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

    #[test]
    fn code_in_a_terminal_message_resets_the_color_after_the_command() {
        let message = |depth| Theme::new(depth, None).message("Run `blinkcode` again");
        assert_eq!(message(Depth::Sixteen), b"Run \x1b[0;36mblinkcode\x1b[0m again");
        assert_eq!(message(Depth::None), b"Run blinkcode again");
    }

    const GROUNDS: [(&str, Rgb, Rgb); 6] = [
        ("dark", Ground::DARK.text, Ground::DARK.paper),
        ("light", Ground::LIGHT.text, Ground::LIGHT.paper),
        ("black", Rgb(255, 255, 255), Rgb(0, 0, 0)),
        ("solarized dark", Rgb(0x83, 0x94, 0x96), Rgb(0x00, 0x2b, 0x36)),
        ("solarized light", Rgb(0x65, 0x7b, 0x83), Rgb(0xfd, 0xf6, 0xe3)),
        ("dracula", Rgb(0xf8, 0xf8, 0xf2), Rgb(0x28, 0x2a, 0x36)),
    ];

    const WORDS: [Ink; 11] = [
        Ink::Past,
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
            for paper in [Paper::Panel, Paper::Added, Paper::Passed, Paper::Removed, Paper::Selected] {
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

    /// F-0644: the colors of a file count as they are, and none of them can hide a word.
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

    /// How different two colors look: the distance in Oklab, times 100. 2 can just be told apart side by side.
    fn distance(a: Rgb, b: Rgb) -> f32 {
        let lab = |color: Rgb| {
            let [r, g, b] = [color.0, color.1, color.2].map(|value| {
                let value = f32::from(value) / 255.0;
                if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
            });
            let l = (0.412_221 * r + 0.536_333 * g + 0.051_446 * b).cbrt();
            let m = (0.211_903 * r + 0.680_700 * g + 0.107_397 * b).cbrt();
            let s = (0.088_302 * r + 0.281_719 * g + 0.629_979 * b).cbrt();
            [
                0.210_454 * l + 0.793_618 * m - 0.004_072 * s,
                1.977_998 * l - 2.428_592 * m + 0.450_594 * s,
                0.025_904 * l + 0.782_772 * m - 0.808_676 * s,
            ]
        };
        let (a, b) = (lab(a), lab(b));
        a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt() * 100.0
    }

    /// The map of the context: each kind can be seen on the ground, and told apart from the one beside it. The quiet ones
    /// are quieter than the marked one, and what is free is the quietest.
    #[test]
    fn what_fills_the_context_can_be_told_apart() {
        for (name, text, paper) in GROUNDS {
            let theme = Theme::new(Depth::True, Some(Ground { text, paper }));
            let color = |tint, is_quiet| theme.colors(Style::ink(Ink::Filled { tint, is_quiet })).0;
            let free = theme.colors(Style::ink(Ink::Unfilled)).0;
            for tint in Tint::ALL {
                let found = contrast(color(tint, false), paper);
                assert!(found >= 3f32.min(contrast(text, paper) * 0.8) - 0.01, "{name}: {tint:?} {found}");
                let quiet = contrast(color(tint, true), paper);
                assert!(quiet < found && quiet > 1.08, "{name}: {tint:?} {quiet}");
                assert!(contrast(free, paper) < found, "{name}: {tint:?}");
            }
            for pair in Tint::ALL.windows(2) {
                let found = distance(color(pair[0], false), color(pair[1], false));
                assert!(found >= 10.0, "{name}: {pair:?} {found}");
            }
        }
        // Where there are 16 colors, the same holds for their codes.
        let code = |tint| codes(Depth::Sixteen, Style::ink(Ink::Filled { tint, is_quiet: false }));
        assert!(Tint::ALL.windows(2).all(|pair| code(pair[0]) != code(pair[1])));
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
        assert_eq!(codes(Depth::True, style::ACCENT), "\x1b[0;38;2;145;180;255m");
        assert_eq!(codes(Depth::Many, style::ACCENT), "\x1b[0;38;5;111m");
        assert_eq!(codes(Depth::Sixteen, style::ACCENT.bold()), "\x1b[0;1;34m");
        assert_eq!(codes(Depth::None, style::ACCENT), "\x1b[0;1m");
        assert_eq!(codes(Depth::None, TEXT.on(Paper::Selected)), "\x1b[0;7m");
        assert_eq!(codes(Depth::None, style::BAD), "\x1b[0m");
    }
}
