//! Short names for the models people use most.

/// Each is the newest of its maker that was tested here. A newer one takes its place once it is.
const NAMES: [(&str, &str); 3] = [
    ("deepseek", "deepseek/deepseek-v4.1-flash-1214"),
    ("kimi", "moonshotai/kimi-k3.2-flash"),
    ("glm", "zai/glm-5.4"),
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
            assert!(model.tools == Some(true) && model.prices.is_some(), "{full} is not on the list");
        }
        assert_eq!(full_name(" Kimi"), Some("moonshotai/kimi-k3.2-flash"));
        assert_eq!(full_name("kimi-k3.2-flash"), None);
    }
}
