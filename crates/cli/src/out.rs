//! Words for the person who runs a command. Results go to standard output, so they can be piped;
//! everything else goes to standard error.

use std::io::{self, Write};

/// A line of the result.
pub fn line(text: &str) {
    // A reader that closed the pipe, such as `head`, has what it wants.
    let _ = writeln!(io::stdout(), "{text}");
}

/// A failure, in one or two sentences: what happened, and what to do.
pub fn error(text: &str) {
    // Nobody reads it any more when this fails.
    let _ = writeln!(io::stderr(), "{text}");
}

/// Something worth knowing while the work goes on.
pub fn note(text: &str) {
    error(text);
}
