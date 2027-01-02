//! One description of every setting, used for four things: the Rust type, checking what a
//! person wrote, merging the levels, and the JSON Schema editors use.

use std::collections::BTreeMap;

use blinkcode_protocol::{PermissionMode, model::Effort};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};

/// What a value must look like.
#[derive(Debug, Clone, Copy)]
pub enum Shape {
    Any,
    Bool,
    /// A whole number, at least this large.
    Whole(u64),
    /// A number that is zero or more.
    Number,
    Text,
    List(&'static Shape),
    Map(&'static Shape),
    /// A map in the order it was written, or a list of names when there is no more to say.
    Names(&'static Shape),
    Object(&'static [Field]),
    Choice(&'static [Choice]),
}

#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub key: &'static str,
    pub help: &'static str,
    pub shape: Shape,
    pub merge: Merge,
    pub who: Who,
}

/// One allowed word, with other spellings that mean the same.
#[derive(Debug, Clone, Copy)]
pub struct Choice {
    pub name: &'static str,
    pub also: &'static [&'static str],
}

/// What happens when two levels set the same key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Merge {
    /// The stronger level wins.
    Replace,
    /// Lists add up. Maps and objects are joined key by key.
    Join,
    /// `true` at any level wins.
    TrueWins,
    /// The smallest number of all levels wins.
    Smallest,
    /// The stronger level wins, and `false` closes something. From a project it counts before anybody trusts that, and
    /// no project takes back the one of a person.
    FalseCloses,
    /// The same for `true`.
    TrueCloses,
}

impl Merge {
    /// The value with which somebody closes something.
    pub fn closed(self) -> Option<bool> {
        match self {
            Self::FalseCloses => Some(false),
            Self::TrueCloses => Some(true),
            _ => None,
        }
    }
}

/// Who may set a key. A project's files come from whoever wrote the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// Any file. It can't run, open or pay for anything.
    Anyone,
    /// From a project only after the person trusted this very value.
    Trusted,
    /// Never from a project.
    Person,
    /// Only from the company.
    Company,
}

pub trait Shaped {
    const SHAPE: Shape;
}

macro_rules! shaped {
    ($($type:ty => $shape:expr;)*) => {
        $(impl Shaped for $type { const SHAPE: Shape = $shape; })*
    };
}

shaped! {
    Value => Shape::Any;
    bool => Shape::Bool;
    u64 => Shape::Whole(0);
    u32 => Shape::Whole(0);
    f64 => Shape::Number;
    String => Shape::Text;
    PermissionMode => Shape::Choice(&[
        Choice { name: "default", also: &["manual", "ask"] },
        Choice { name: "accept-edits", also: &["acceptEdits"] },
        Choice { name: "plan", also: &[] },
        Choice { name: "auto", also: &[] },
        Choice { name: "dont-ask", also: &["dontAsk"] },
        Choice { name: "bypass", also: &["bypassPermissions"] },
    ]);
    Effort => Shape::Choice(&[
        Choice { name: "off", also: &["none"] },
        Choice { name: "minimal", also: &[] },
        Choice { name: "low", also: &[] },
        Choice { name: "medium", also: &[] },
        Choice { name: "high", also: &[] },
        Choice { name: "xhigh", also: &[] },
        Choice { name: "max", also: &[] },
    ]);
}

impl<T: Shaped> Shaped for Option<T> {
    const SHAPE: Shape = T::SHAPE;
}

impl<T: Shaped + 'static> Shaped for Vec<T> {
    const SHAPE: Shape = Shape::List(&T::SHAPE);
}

impl<T: Shaped + 'static> Shaped for BTreeMap<String, T> {
    const SHAPE: Shape = Shape::Map(&T::SHAPE);
}

impl<T: Shaped + 'static> Shaped for IndexMap<String, T> {
    const SHAPE: Shape = Shape::Names(&T::SHAPE);
}

pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Declares a struct whose fields know their key, their help text, how levels merge and
/// who may set them. The doc comment of a field is what a person reads in the program.
macro_rules! settings {
    ($(
        $(#[doc = $about:literal])*
        $vis:vis struct $name:ident {
            $( $(#[doc = $help:literal])* $field:ident $key:literal: $type:ty = $merge:ident, $from:ident; )*
        }
    )*) => { $(
        $(#[doc = $about])*
        #[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        $vis struct $name { $(
            $(#[doc = $help])*
            #[serde(rename = $key, default, skip_serializing_if = "crate::shape::is_default")]
            pub $field: $type,
        )* }

        impl $crate::shape::Shaped for $name {
            const SHAPE: $crate::shape::Shape = $crate::shape::Shape::Object(&[ $(
                $crate::shape::Field {
                    key: $key,
                    help: concat!($($help),*),
                    shape: <$type as $crate::shape::Shaped>::SHAPE,
                    merge: $crate::shape::Merge::$merge,
                    who: $crate::shape::Who::$from,
                },
            )* ]);
        }
    )* };
}

/// Declares an enum that is one word in a file.
macro_rules! words {
    ($(
        $(#[doc = $about:literal])*
        pub enum $name:ident {
            $( $(#[$meta:meta])* $variant:ident = $word:literal $(| $also:literal)*, )*
        }
    )*) => { $(
        $(#[doc = $about])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        pub enum $name { $( $(#[$meta])* #[serde(rename = $word)] $variant, )* }

        impl $crate::shape::Shaped for $name {
            const SHAPE: $crate::shape::Shape = $crate::shape::Shape::Choice(&[ $(
                $crate::shape::Choice { name: $word, also: &[$($also),*] },
            )* ]);
        }
    )* };
}

pub(crate) use settings;
pub(crate) use words;

/// Where the schema is for everybody. Editors load it from there.
pub(crate) const SCHEMA_ADDRESS: &str =
    "https://raw.githubusercontent.com/blink-new/blinkcode/main/docs/settings.schema.json";

/// The JSON Schema of `settings.json` and `managed.json`. The copy in `docs/` is made from this.
pub fn settings_schema() -> Value {
    let mut schema = schema_of(&crate::Settings::SHAPE);
    if let Some(object) = schema.as_object_mut() {
        let mut head = Map::new();
        head.insert("$schema".into(), json!("https://json-schema.org/draft/2020-12/schema"));
        head.insert("title".into(), json!("Blink Code settings"));
        head.append(object);
        *object = head;
        if let Some(Value::Object(properties)) = object.get_mut("properties") {
            properties.insert("$schema".into(), json!({ "type": "string" }));
        }
    }
    schema
}

fn schema_of(shape: &Shape) -> Value {
    match shape {
        Shape::Any => json!({}),
        Shape::Bool => json!({ "type": "boolean" }),
        Shape::Whole(least) => json!({ "type": "integer", "minimum": least }),
        Shape::Number => json!({ "type": "number", "minimum": 0 }),
        Shape::Text => json!({ "type": "string" }),
        Shape::List(item) => json!({ "type": "array", "items": schema_of(item) }),
        Shape::Map(item) => json!({ "type": "object", "additionalProperties": schema_of(item) }),
        Shape::Names(item) => {
            json!({ "anyOf": [schema_of(&Shape::Map(item)), schema_of(&Shape::List(&Shape::Text))] })
        }
        Shape::Choice(choices) => {
            let mut words: Vec<Value> = choices.iter().map(|choice| json!(choice.name)).collect();
            if choices.iter().any(|choice| choice.name == "on") {
                words.extend([json!(true), json!(false)]);
            }
            json!({ "enum": words })
        }
        Shape::Object(fields) => {
            let properties: Map<String, Value> = fields
                .iter()
                .map(|field| {
                    let mut value = schema_of(&field.shape);
                    if let Some(object) = value.as_object_mut() {
                        object.insert("description".into(), json!(describe(field)));
                    }
                    (field.key.to_owned(), value)
                })
                .collect();
            json!({ "type": "object", "properties": properties, "additionalProperties": false })
        }
    }
}

fn describe(field: &Field) -> String {
    let who = match field.who {
        Who::Anyone => "",
        Who::Trusted => " In a project's file it counts once you trust it.",
        Who::Person => " Ignored in a project's file.",
        Who::Company => " Only for the company's managed.json.",
    };
    let kept = match field.merge.closed() {
        Some(closed) => format!(" A project can't take back your own `{closed}`."),
        None => String::new(),
    };
    format!("{}{who}{kept}", field.help.trim())
}
