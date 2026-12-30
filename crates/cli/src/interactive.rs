//! What runs when no command is given: the screen.

use crate::{exit::Exit, out};

pub fn run() -> Exit {
    out::error("The screen is not part of this version yet. Run `blinkcode --help` to see what is.");
    Exit::Failed
}
