//! Settings one by one, for a list a person searches and for `key=value`.

use serde_json::{Value, json};

use crate::{
    Config, Edit, Level, Origin, Settings, WriteError,
    check::{Check, fields_of, nearest},
    jsonc::Node,
    shape::{Field, Shape, Shaped, Who},
};

/// One setting that a line of text can set.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    /// Such as `screen.theme`.
    pub key: String,
    pub help: &'static str,
    /// What it can be, when that is a short list.
    pub choices: Vec<&'static str>,
    /// What counts now, and where it comes from. `None` is the usual.
    pub value: Option<Value>,
    pub origin: Option<Origin>,
}

#[derive(Debug, thiserror::Error)]
pub enum SetError {
    #[error("There is no setting `{key}`.{}", like.as_ref().map(|like| format!(" Did you mean `{like}`?")).unwrap_or_default())]
    Unknown { key: String, like: Option<String> },
    #[error("`{key}` can't be `{value}`. {possible}")]
    Wrong { key: String, value: String, possible: String },
    #[error("Only your company sets `{0}`.")]
    Company(String),
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl Config {
    /// Every setting that is one value or a list of texts, in the order of the documentation.
    pub fn list(&self) -> Vec<Setting> {
        let mut out = Vec::new();
        self.collect("", fields_of(&Settings::SHAPE), &mut out);
        out
    }

    fn collect(&self, above: &str, fields: &[Field], out: &mut Vec<Setting>) {
        for field in fields.iter().filter(|field| field.who != Who::Company) {
            let key = format!("{above}{}", field.key);
            match &field.shape {
                Shape::Object(inner) => self.collect(&format!("{key}."), inner, out),
                Shape::Map(_) | Shape::Names(_) | Shape::Any => {}
                shape => out.push(self.setting(key, field.help, shape)),
            }
        }
    }

    fn setting(&self, key: String, help: &'static str, shape: &Shape) -> Setting {
        let value = self.value_at(&key);
        let origin = value.as_ref().and_then(|_| self.origin(&key));
        Setting { choices: words_of(shape), help, value, origin, key }
    }

    /// One setting by its name.
    pub fn look_up(&self, key: &str) -> Result<Setting, SetError> {
        let field = field_at(key).ok_or_else(|| self.unknown(key))?;
        Ok(self.setting(key.to_owned(), field.help, &field.shape))
    }

    fn unknown(&self, key: &str) -> SetError {
        let all: Vec<String> = self.list().into_iter().map(|setting| setting.key).collect();
        // `theme` is enough to find `screen.theme`.
        let last = |name: &str| name.rsplit('.').next() == Some(key);
        let like = all.iter().find(|name| last(name)).cloned();
        let like = like.or_else(|| nearest(key, all.iter().map(String::as_str)).map(str::to_owned));
        SetError::Unknown { key: key.to_owned(), like }
    }

    /// Sets one setting from what a person typed, at the level they picked. Nothing behind the `=`
    /// takes it out of the file. Lists are written with commas, and `key+` adds to one.
    pub fn set(&self, key: &str, text: &str, level: Level) -> Result<Self, SetError> {
        let (key, adds) = key.strip_suffix('+').map_or((key, false), |key| (key, true));
        let field = field_at(key).ok_or_else(|| self.unknown(key))?;
        if field.who == Who::Company {
            return Err(SetError::Company(key.to_owned()));
        }
        let path: Vec<String> = key.split('.').map(str::to_owned).collect();
        let text = text.trim();
        if text.is_empty() {
            return Ok(self.write(level, &[Edit::Remove(path)])?);
        }
        let wrong = || SetError::Wrong {
            key: key.to_owned(),
            value: text.to_owned(),
            possible: possible(&field.shape),
        };
        let value = read(&field.shape, text).ok_or_else(wrong)?;
        // The same check as for a file, so that nothing is written that isn't read again.
        let whole = path.iter().rev().fold(value.clone(), |inner, key| json!({ key: inner }));
        let mut check = Check::new(Origin { level, ..Origin::default() }, None);
        check.settings(Node::from_value(&whole));
        if !check.problems.is_empty() {
            return Err(wrong());
        }
        let edits = match value {
            Value::Array(parts) if adds => {
                parts.into_iter().map(|part| Edit::Add(path.clone(), part)).collect()
            }
            value => vec![Edit::Set(path, value)],
        };
        Ok(self.write(level, &edits)?)
    }
}

/// The field a name leads to. Below a map any name is fine: `env.PORT`.
fn field_at(key: &str) -> Option<Field> {
    let mut parts = key.split('.');
    let mut fields = fields_of(&Settings::SHAPE);
    loop {
        let part = parts.next()?;
        let field = fields.iter().find(|field| field.key == part)?;
        let mut shape = field.shape;
        if let Shape::Map(inner) | Shape::Names(inner) = shape {
            parts.next().filter(|name| !name.is_empty())?;
            shape = *inner;
        }
        match shape {
            Shape::Object(inner) => fields = inner,
            Shape::Map(_) | Shape::Names(_) | Shape::Any => return None,
            // Something that goes on below a value leads nowhere.
            _ => return parts.next().is_none().then_some(Field { shape, ..*field }),
        }
    }
}

fn words_of(shape: &Shape) -> Vec<&'static str> {
    match shape {
        Shape::Bool => vec!["true", "false"],
        Shape::Choice(choices) => choices.iter().map(|choice| choice.name).collect(),
        _ => Vec::new(),
    }
}

fn possible(shape: &Shape) -> String {
    match shape {
        Shape::Whole(least) => format!("It must be a whole number of at least {least}."),
        Shape::Number => "It must be a number that isn't below zero.".into(),
        Shape::List(_) => "It must be a list, with commas between its parts.".into(),
        shape => {
            let words = words_of(shape);
            if words.is_empty() {
                "It must be text.".into()
            } else {
                format!("It can be {}.", words.join(", "))
            }
        }
    }
}

fn read(shape: &Shape, text: &str) -> Option<Value> {
    match shape {
        Shape::Bool => match text.to_lowercase().as_str() {
            "true" | "on" | "yes" => Some(json!(true)),
            "false" | "off" | "no" => Some(json!(false)),
            _ => None,
        },
        Shape::Whole(least) => {
            text.parse::<u64>().ok().filter(|number| number >= least).map(|number| json!(number))
        }
        Shape::Number => {
            let number = text.trim_start_matches('$').parse::<f64>().ok();
            number.filter(|number| number.is_finite() && *number >= 0.0).map(|number| json!(number))
        }
        Shape::Text => Some(json!(text)),
        Shape::Choice(choices) => {
            let fits = |name: &str| name.eq_ignore_ascii_case(text);
            let found =
                choices.iter().find(|choice| fits(choice.name) || choice.also.iter().any(|name| fits(name)));
            found.map(|choice| json!(choice.name))
        }
        // As JSON too, for a part with a comma in it.
        Shape::List(inner) if text.starts_with('[') => {
            let list: Vec<Value> = serde_json::from_str(text).ok()?;
            matches!(inner, Shape::Text).then(|| Value::Array(list))
        }
        Shape::List(inner) => {
            let parts = text.split(',').map(str::trim).filter(|part| !part.is_empty());
            parts.map(|part| read(inner, part)).collect::<Option<Vec<_>>>().map(Value::Array)
        }
        Shape::Any | Shape::Map(_) | Shape::Names(_) | Shape::Object(_) => None,
    }
}
