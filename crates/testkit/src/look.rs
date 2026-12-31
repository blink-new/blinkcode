//! What a test has to know about the look of the screen, in one place: whoever changes the look changes it
//! here.

/// The prompt is empty, and nothing is going on.
pub fn is_idle(screen: &str) -> bool {
    screen.contains("What should we work on?") || screen.contains("Ask a follow-up")
}

/// The session of the test's model has begun: its name stands beside the folder, or in the last line.
pub fn has_begun(screen: &str) -> bool {
    let names_it = |row: &str| row.trim_end().ends_with("   model") || row.trim_start().starts_with("model ");
    screen.lines().any(names_it)
}

/// Enter takes the choice with these words, such as `1 Yes`.
pub fn is_chosen(screen: &str, words: &str) -> bool {
    has_choice(&screen.lines().filter(|row| row.contains("  enter")).collect::<Vec<_>>().join("\n"), words)
}

/// There is a choice with these words, such as `1 Yes`.
pub fn has_choice(screen: &str, words: &str) -> bool {
    screen.lines().any(|row| row.split_whitespace().collect::<Vec<_>>().join(" ").contains(words))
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
