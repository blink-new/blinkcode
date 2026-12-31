//! Short names for the models people use most.

/// Each is the newest of its maker that was tested here. A newer one takes its place once it is.
const NAMES: [(&str, &str); 3] = [
    ("deepseek", "deepseek/deepseek-v4.1-flash-1214"),
    ("kimi", "moonshotai/kimi-k3.2-flash"),
    ("glm", "zai/glm-5.4"),
];

/// Those worth a look first, and what each is good for by the words of its maker. The newest of each maker
/// that writes code, and one for next to nothing.
pub const RECOMMENDED: [(&str, &str); 8] = [
    ("deepseek/deepseek-v4.1-flash-1214", "cheap"),
    ("moonshotai/kimi-k3.2-flash", "fast, cheap"),
    ("anthropic/claude-opus-5.6", "long tasks"),
    ("anthropic/claude-sonnet-5.6", "everyday work"),
    ("openai/gpt-6.3-astra", "hard problems"),
    ("zai/glm-5.4", "coding"),
    ("google/gemini-4-neon", "fast answers"),
    ("openai/gpt-6-luna", "small tasks"),
];

/// The name the Blink gateway knows a model by, for one of the short names.
pub fn full_name(short: &str) -> Option<&'static str> {
    NAMES.iter().find(|(name, _)| name.eq_ignore_ascii_case(short.trim())).map(|(_, full)| *full)
}

/// Every short name with its full one, for a list to choose from.
pub fn short_names() -> impl Iterator<Item = (&'static str, &'static str)> {
    NAMES.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Catalog;

    #[test]
    fn each_short_name_is_a_model_of_the_list_that_uses_tools() {
        let list = Catalog::new("blink", None);
        for (short, full) in NAMES {
            assert_eq!(full_name(short), Some(full));
            let model = list.get(full);
            assert!(model.tools == Some(true) && !model.window().1, "{full} is not on the list");
        }
        for (id, _) in RECOMMENDED {
            assert_eq!(list.get(id).tools, Some(true), "{id} is not on the list");
        }
        assert_eq!(full_name(" Kimi"), Some("moonshotai/kimi-k3.2-flash"));
        assert_eq!(full_name("kimi-k3.2-flash"), None);
    }
}
