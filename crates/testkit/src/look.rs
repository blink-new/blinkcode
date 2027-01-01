//! What a test has to know about the look of the screen, in one place: whoever changes the look changes it
//! here.

/// The prompt is empty, and nothing is going on.
pub fn is_idle(screen: &str) -> bool {
    // The second one names something of the folder, as soon as it was found.
    ["What should we work on?", "Try \"", "Ask a follow-up"].iter().any(|words| screen.contains(words))
}

/// The session of the test's model has begun: its name stands beside the folder, or in the last line.
pub fn has_begun(screen: &str) -> bool {
    let names_it = |row: &str| row.trim_end().ends_with("   model") || row.trim_start().starts_with("model ");
    screen.lines().any(names_it)
}

/// The turn with this answer is over: how long it took stands below it. A window drawn in pieces can have the answer
/// before the row that says how to stop it.
pub fn is_over(screen: &str, answer: &str) -> bool {
    let below = screen.split_once(answer).map_or("", |(_, below)| below);
    let is_time = |row: &str| {
        row.trim().strip_suffix('s').is_some_and(|time| time.starts_with(|c: char| c.is_ascii_digit()))
    };
    below.lines().any(is_time) && !screen.contains("esc stop")
}

/// There is a choice with these words, such as `1 Yes`, and a key takes one now.
pub fn is_chosen(screen: &str, words: &str) -> bool {
    has_choice(screen, words) && takes_keys(screen)
}

/// An open question or card takes answers: the row with its keys is there only then.
pub fn takes_keys(screen: &str) -> bool {
    // With words in the prompt Enter sends those, and answers nothing.
    !screen.contains("↑↓ answer") && (screen.contains("enter choose") || screen.contains("enter send"))
}

/// There is a choice that begins with these words, such as `1 Yes`, or `1 ` for any with that number.
pub fn has_choice(screen: &str, words: &str) -> bool {
    let close = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ") + " ";
    let wanted = close(words);
    let wanted = if words.ends_with(' ') { &wanted } else { wanted.trim_end() };
    screen.lines().any(|row| close(row).starts_with(wanted))
}

/// Rows as somebody reads them, whatever room the signs at the left edge take.
pub trait Marks {
    /// A row with the sign `›` begins with these words: what is in the prompt, or what Enter takes, or what
    /// was said.
    fn marks(&self, words: &str) -> bool;
}

impl Marks for str {
    fn marks(&self, words: &str) -> bool {
        let after = |row: &str| Some(row.split_once('›')?.1.trim_start().to_owned());
        self.lines().any(|row| after(row).is_some_and(|rest| rest.starts_with(words)))
    }
}
