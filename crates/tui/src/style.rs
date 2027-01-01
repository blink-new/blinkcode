//! What a piece of text means. The theme decides how that looks, when it is drawn, so
//! nothing has to be laid out again when the colors change.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Ink {
    #[default]
    Text,
    /// Second to the text beside it, and still easy to read.
    Soft,
    /// What was said before a question, while that is open.
    Past,
    /// Lines and marks that carry no words.
    Faint,
    /// The one accent: what is alive, and where the keyboard is.
    Accent,
    Good,
    Bad,
    Warn,
    /// The one mode that asks nothing: seen at once, and no alarm.
    Rose,
    /// The blue of Blink itself, for large letters. As text it is [`Ink::Accent`].
    Brand,
    /// A letter of its name, where the large one has no room: how far it lies between the first color and the last.
    Name(u8),
    /// Whatever can be read on a badge.
    Tag,
    Keyword,
    Str,
    Number,
    Comment,
    Type,
    /// A color a command chose for its own output.
    Ansi(u8),
    /// A cell of the context window, by what fills it. It is quiet while another one is marked.
    Filled {
        tint: Tint,
        is_quiet: bool,
    },
    /// A cell that nothing fills.
    Unfilled,
}

/// What fills the context window, in the order in which the model reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tint {
    Program,
    Tools,
    Servers,
    Instructions,
    Skills,
    Conversation,
    Results,
    Pictures,
}

impl Tint {
    pub const ALL: [Self; 8] = [
        Self::Program,
        Self::Tools,
        Self::Servers,
        Self::Instructions,
        Self::Skills,
        Self::Conversation,
        Self::Results,
        Self::Pictures,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Paper {
    #[default]
    None,
    /// Text that is quoted exactly: code, commands.
    Panel,
    Added,
    AddedWord,
    /// Behind the row that says what was proved.
    Passed,
    Removed,
    RemovedWord,
    /// Where the person writes, and what they have said.
    Field,
    /// The row that Enter takes.
    Chosen,
    /// A command that can do harm.
    Careful,
    /// A cell of its large name: where it lies between the first color and the last, how far it is lit, and
    /// how much of the gleam is on it.
    Name {
        at: u8,
        lit: u8,
        hot: u8,
    },
    /// Badges: Blink itself, who has spoken, that something was proved, that somebody is asked, and that it went wrong.
    Brand,
    Slate,
    Proved,
    Asks,
    Failed,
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
pub const ROSE: Style = Style::ink(Ink::Rose);
