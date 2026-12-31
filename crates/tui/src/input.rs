//! Keys, pastes and clicks, after the terminal's codes have been read.

/// One thing the person did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Key(Key),
    Paste(String),
    /// Lines that came at once, without the marks of a paste: pasted in an old terminal, or typed while a
    /// slow line stood still.
    Burst(String),
    /// The paste key, in a terminal that leaves the clipboard to the program.
    PasteKey,
    Mouse(Mouse),
    /// The window came to the front, or left it.
    Focus(bool),
}

/// Cells are counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mouse {
    pub kind: MouseKind,
    pub col: usize,
    pub row: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseKind {
    Press,
    Drag,
    Release,
    Middle,
    WheelUp,
    WheelDown,
    /// Without a button.
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub code: Code,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Held down, not pressed again.
    pub repeat: bool,
    /// Came in one burst with other keys, as dictation, a paste or a macro sends them. It is
    /// text; it never answers a question.
    pub burst: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Char(char),
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Function(u8),
}

impl Key {
    pub const fn new(code: Code) -> Self {
        Self { code, ctrl: false, alt: false, shift: false, repeat: false, burst: false }
    }

    /// Pressed by itself: with no modifier, not held down, and not in one piece with others. Only such a key
    /// answers a question. A sign that needs Shift is still that sign, as the numbers of a French keyboard are.
    pub fn is_alone(&self) -> bool {
        let is_shifted = self.shift && !matches!(self.code, Code::Char(_));
        !(self.ctrl || self.alt || is_shifted || self.repeat || self.burst)
    }
}

impl From<Code> for Key {
    fn from(code: Code) -> Self {
        Self::new(code)
    }
}
