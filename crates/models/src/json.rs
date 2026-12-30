//! Reading JSON from strangers: a missing field, a null and a wrong type are all "not there".

use serde_json::Value;

pub(crate) trait Read {
    /// A value under a path such as `usage.cost`.
    fn at(&self, path: &str) -> Option<&Value>;
    fn text(&self, path: &str) -> Option<&str>;
    fn list(&self, path: &str) -> Option<&[Value]>;
    /// A count, also when it is written as text or as `1200.0`. Never negative.
    fn count(&self) -> Option<u64>;
}

impl Read for Value {
    fn at(&self, path: &str) -> Option<&Value> {
        let found = path.split('.').try_fold(self, |value, name| value.get(name))?;
        (!found.is_null()).then_some(found)
    }

    fn text(&self, path: &str) -> Option<&str> {
        self.at(path)?.as_str()
    }

    fn list(&self, path: &str) -> Option<&[Value]> {
        self.at(path)?.as_array().map(Vec::as_slice)
    }

    fn count(&self) -> Option<u64> {
        if let Some(count) = self.as_u64() {
            return Some(count);
        }
        let number = self.as_f64().or_else(|| self.as_str()?.trim().parse().ok())?;
        // Beyond this a float can't hold a count, and nothing real is this large.
        (0.0..9e15).contains(&number).then_some(number as u64)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// MODEL-188
    #[test]
    fn odd_numbers_are_read_or_ignored() {
        for (value, count) in [
            (json!(1200), Some(1200)),
            (json!("1200"), Some(1200)),
            (json!(1200.0), Some(1200)),
            (json!(-1), None),
            (json!(null), None),
            (json!("many"), None),
            (json!({}), None),
        ] {
            assert_eq!(value.count(), count, "{value}");
        }
        let huge: Value = serde_json::from_str("18446744073709551616").unwrap();
        assert_eq!(huge.count(), None);
    }

    #[test]
    fn null_is_not_there() {
        let value = json!({"a": {"b": "c"}, "n": null});
        assert_eq!(
            (value.text("a.b"), value.at("n"), value.at("a.x"), value.list("a")),
            (Some("c"), None, None, None)
        );
    }
}
