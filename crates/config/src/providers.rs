//! Writes one provider into the person's own settings, and changes nothing else there.

use serde_json::{Map, Number, Value};

use crate::{
    Config, Level, Origin, Provider, WriteError,
    check::{Check, clean, fields_of},
    jsonc::{self, Edit, Kind, Node},
    secrets::{has_secret, hide_secrets},
    shape::{Shape, Shaped, Who},
};

/// The gateway of the Blink account. Its address comes with the sign-in.
const BLINK: &str = "blink";
const LONGEST_NAME: usize = 64;

/// Why nobody could use a provider with this name. It stands before a colon in `name:model`.
pub(crate) fn unusable(name: &str) -> Option<String> {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
    let fits = (1..=LONGEST_NAME).contains(&name.len())
        && name.chars().all(is_part)
        && name.starts_with(|first: char| first.is_ascii_alphanumeric());
    (!fits).then(|| {
        format!(
            "`{}` can't be the name of a provider. Use up to {LONGEST_NAME} letters, digits, `-`, `_` and `.`.",
            clean(name)
        )
    })
}

impl Config {
    /// Writes a provider into the person's own file. Only what differs is changed, so that
    /// comments, order and fields we don't know stay. A key itself is refused: it belongs into
    /// the keychain or a variable.
    pub fn save_provider(&self, name: &str, provider: &Provider) -> Result<Self, WriteError> {
        let refused = if name == BLINK {
            Some("`blink` is the gateway of your Blink account. Choose another name.".into())
        } else {
            unusable(name)
        };
        if let Some(message) = refused {
            return Err(WriteError::Refused { file: self.paths().user_settings(), message });
        }
        let new = tidy(serde_json::to_value(provider).unwrap_or_default());
        if holds_key(&new) {
            return Err(WriteError::Key);
        }
        self.write_with(Level::User, |text| {
            let path = vec!["providers".to_owned(), name.to_owned()];
            let root = jsonc::parse(text).root;
            let mut edits = Vec::new();
            match root.as_ref().and_then(|root| root.at(&["providers", name])) {
                Some(old) => differences(path, old, &new, &Provider::SHAPE, &mut edits),
                None => edits.push(Edit::Set(path, written(&new, &Provider::SHAPE))),
            }
            edits
        })
    }

    /// An entry of a settings file as it stands there, comments included, with the file and its
    /// first line. What looks like a key is hidden.
    pub fn shown(&self, path: &[&str]) -> Option<(Origin, String)> {
        let origin = self.origin_at(path)?;
        let text = self.text_of(&origin)?;
        let (key, above) = path.split_last()?;
        let root = jsonc::parse(text).root?;
        let member = root.at(above)?.members().iter().rfind(|member| member.key == *key)?;
        let start = text[..member.start].rfind('\n').map_or(0, |end| end + 1);
        // In a file on one line only the entry itself.
        let start = if text[start..member.start].trim().is_empty() { start } else { member.start };
        let shown = hide_secrets(&text[start..member.value.end]);
        Some((Origin { line: member.line, ..origin }, shown))
    }
}

fn holds_key(value: &Value) -> bool {
    match value {
        // `Bearer ${NAME}` names a variable and holds nothing.
        Value::Object(members) => members.iter().any(|(name, value)| match value {
            Value::String(text) => {
                has_secret(text) || (!text.contains("${") && has_secret(&format!("{name}: {text}")))
            }
            value => holds_key(value),
        }),
        Value::Array(items) => items.iter().any(holds_key),
        Value::String(text) => has_secret(text),
        _ => false,
    }
}

/// `3.0` is written as `3`.
fn tidy(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            Value::Object(members.into_iter().map(|(key, value)| (key, tidy(value))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(tidy).collect()),
        Value::Number(number) => Value::Number(match number.as_f64() {
            Some(float) if number.is_f64() && float.fract() == 0.0 && (0.0..1e15).contains(&float) => {
                Number::from(float as u64)
            }
            _ => number,
        }),
        value => value,
    }
}

/// The value as a person would write it: names alone where there is no more to say.
fn written(value: &Value, shape: &Shape) -> Value {
    match (value, shape) {
        (Value::Object(members), Shape::Names(_)) if members.values().all(is_empty) => {
            members.keys().map(|name| Value::from(name.as_str())).collect()
        }
        (Value::Object(members), Shape::Object(fields)) => {
            let inner = |key: &str| fields.iter().find(|field| field.key == key);
            let members = members.iter().map(|(key, value)| {
                let value = inner(key).map_or_else(|| value.clone(), |field| written(value, &field.shape));
                (key.clone(), value)
            });
            Value::Object(members.collect())
        }
        _ => value.clone(),
    }
}

fn is_empty(value: &Value) -> bool {
    value.as_object().is_some_and(Map::is_empty)
}

/// The changes that make `old` mean the same as `new`.
fn differences(path: Vec<String>, old: &Node, new: &Value, shape: &'static Shape, out: &mut Vec<Edit>) {
    // `"5"` and `5`, or two spellings of one word, are no difference.
    let mut check = Check::new(Origin::default(), None);
    let read = check.value(old.clone(), shape, "", Who::Anyone).map(|node| tidy(node.to_value()));
    if read.as_ref() == Some(new) && same_order(read.as_ref(), new, shape) {
        return;
    }
    let (Kind::Object(members), Value::Object(wanted)) = (&old.kind, new) else {
        out.push(Edit::Set(path, written(new, shape)));
        return;
    };
    let below = |key: &str| path.iter().cloned().chain([key.to_owned()]).collect::<Vec<_>>();
    let inner = |key: &str| match shape {
        Shape::Object(fields) => fields.iter().find(|field| field.key == key).map(|field| &field.shape),
        Shape::Map(item) | Shape::Names(item) => Some(*item),
        _ => Some(&Shape::Any),
    };
    for member in members {
        // A key we don't know may be a note, or belong to a newer version.
        if !wanted.contains_key(&member.key) && inner(&member.key).is_some() {
            out.push(Edit::Remove(below(&member.key)));
        }
    }
    for (key, value) in wanted {
        let Some(shape) = inner(key) else { continue };
        match old.get(key) {
            Some(old) => differences(below(key), old, value, shape, out),
            None => out.push(Edit::Set(below(key), written(value, shape))),
        }
    }
}

/// Whether the names of a list stand in the order that is wanted.
fn same_order(old: Option<&Value>, new: &Value, shape: &Shape) -> bool {
    match (old, new, shape) {
        (Some(Value::Object(old)), Value::Object(new), Shape::Names(_)) => old.keys().eq(new.keys()),
        _ => true,
    }
}
