//! What a piece of text means. The theme decides how that looks, when it is drawn, so
//! nothing has to be laid out again when the colors change.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Ink {
    #[default]
    Text,
    /// Second to the text beside it, and still easy to read.
    Soft,
    /// Lines and marks that carry no words.
    Faint,
    /// The one accent: what is alive, and where the keyboard is.
    Accent,
    Good,
    Bad,
    Warn,
    Keyword,
    Str,
    Number,
    Comment,
    Type,
    /// A color a command chose for its own output.
    Ansi(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Paper {
    #[default]
    None,
    /// Text that is quoted exactly: code, commands.
    Panel,
    Added,
    AddedWord,
    Removed,
    RemovedWord,
    Selected,
    Match,
    CurrentMatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Style {
    pub ink: Ink,
    pub paper: Paper,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

impl Style {
    pub const fn ink(ink: Ink) -> Self {
        Self { ink, paper: Paper::None, bold: false, italic: false, underline: false, strike: false }
    }

    pub const fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    pub const fn italic(self) -> Self {
        Self { italic: true, ..self }
    }

    pub const fn underline(self) -> Self {
        Self { underline: true, ..self }
    }

    pub const fn on(self, paper: Paper) -> Self {
        Self { paper, ..self }
    }
}

pub const TEXT: Style = Style::ink(Ink::Text);
pub const SOFT: Style = Style::ink(Ink::Soft);
pub const FAINT: Style = Style::ink(Ink::Faint);
pub const ACCENT: Style = Style::ink(Ink::Accent);
pub const GOOD: Style = Style::ink(Ink::Good);
pub const BAD: Style = Style::ink(Ink::Bad);
pub const WARN: Style = Style::ink(Ink::Warn);
/// What the person runs themselves.
pub const OWN: Style = Style::ink(Ink::Keyword);
