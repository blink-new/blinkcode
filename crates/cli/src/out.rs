//! Words for the person who runs a command. Results go to standard output, so they can be piped;
//! everything else goes to standard error.

use std::io::{self, Write};

/// A line of the result.
pub fn line(text: &str) {
    // A reader that closed the pipe, such as `head`, has what it wants.
    let _ = writeln!(io::stdout(), "{text}");
}

/// Something beside the result.
pub fn note(text: &str) {
    let _ = writeln!(io::stderr(), "{text}");
}

/// Progress on one line, in place of what the last call wrote there. Only for a terminal.
pub fn over(text: &str) {
    let _ = write!(io::stderr(), "\r\x1b[K{text}").and_then(|()| io::stderr().flush());
}

/// A failure, in one or two sentences: what happened, and what to do.
pub fn error(text: &str) {
    // Nobody reads it any more when this fails.
    let _ = writeln!(io::stderr(), "{text}");
}
