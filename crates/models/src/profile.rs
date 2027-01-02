//! What each model family wants. One file per family in `profiles/`, all of it data.
//!
//! To add a family, copy `profiles/default.json`, change what differs, and name the file in
//! [`FILES`]. `variants` hold what differs for some models of the family; the last one that
//! matches wins, field by field. Say in `sources` where each fact comes from.

use std::sync::OnceLock;

use blinkcode_protocol::model::Effort;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::Format;

/// Tried in this order; the last one matches everything.
const FILES: &[&str] = &[
    include_str!("profiles/deepseek.json"),
    include_str!("profiles/kimi.json"),
    include_str!("profiles/glm.json"),
    include_str!("profiles/qwen.json"),
    include_str!("profiles/minimax.json"),
    include_str!("profiles/claude.json"),
    include_str!("profiles/gpt-oss.json"),
    include_str!("profiles/gpt.json"),
    include_str!("profiles/gemini.json"),
    include_str!("profiles/default.json"),
];

/// How to work with one model.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub family: String,
    /// The forms this family works best in, best first.
    pub formats: Vec<Format>,
    pub effort: Efforts,
    pub thinking: Thinking,
    pub temperature: Temperature,
    pub replay: Replay,
    /// Whether the model is good at several calls in one answer.
    pub parallel_tool_calls: bool,
    pub edit: EditForm,
    /// What to ask for when nobody set a limit. Absent, the provider decides.
    #[serde(default)]
    pub output_tokens: Option<u32>,
    /// Whether an instruction may come later in the conversation as a system message. If not,
    /// it is sent as a user message.
    pub system_midway: bool,
    /// Compact at this size, though the window is larger.
    #[serde(default)]
    pub compact_at: Option<u64>,
    /// A few words for the system prompt that help this family. Only what a measurement proved.
    #[serde(default)]
    pub prompt: Option<String>,
    /// Whether a fresh reviewer with the same model should check changed files once.
    pub review: bool,
    /// Whether to tell the model after a change that nothing has checked it yet.
    #[serde(default = "yes")]
    pub remind_to_check: bool,
    /// Marks this family writes when it puts a tool call into its text by mistake.
    #[serde(default)]
    pub tool_call_marks: Vec<String>,
    /// The model writes `<think>…</think>` into its text on servers that don't take it out.
    #[serde(default)]
    pub think_tags: bool,
    /// In Chat Completions this family caches at marks. Only a server that knows them gets some, see
    /// [`crate::Marks`].
    #[serde(default)]
    pub chat_cache_marks: bool,
    /// The form in which this family takes tools that come in the middle of a conversation, in its
    /// maker's own way. Only a server that hands it on gets them so.
    #[serde(default)]
    pub late_tools: Option<Format>,
    /// With more pictures than this in a request, none may be larger than 3,000 pixels.
    #[serde(default)]
    pub large_pictures: Option<usize>,
}

fn yes() -> bool {
    true
}

/// The words this family knows for how hard to think, weakest first.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Efforts {
    pub values: Vec<String>,
    /// Where a level we offer is missing, the one the maker says it means.
    #[serde(default)]
    pub instead: std::collections::BTreeMap<String, String>,
    /// What a person who chose nothing should get. Absent, the provider decides.
    #[serde(default)]
    pub default: Option<Effort>,
}

/// How thinking is asked for in the Messages form, and whether it can be switched off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Thinking {
    /// The model decides, and effort steers it. It can't be switched off.
    Always,
    /// The same, and it can be switched off.
    Optional,
    /// An older model that wants a number of tokens for it.
    Budget,
    /// The model doesn't think.
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Temperature {
    /// Sent when the person set one.
    Send,
    /// The maker fixed it. Sending one is an error or does nothing.
    Fixed,
}

/// What happens to earlier reasoning in the next request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Replay {
    /// Every assistant message needs the field, even when it is empty. Without it: 400.
    Required,
    /// Sent back as it came.
    Keep,
    /// Left out.
    Drop,
}

/// Which way of editing files this family gets right most often.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditForm {
    /// Replace an exact piece of text, one or several in a call.
    Replace,
    /// A patch, as GPT models are trained on.
    Patch,
}

/// The effort that is really sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChosenEffort {
    /// Nothing was asked for, or the model has no such setting.
    Unset,
    /// Thinking is switched off.
    Off,
    /// This word is sent. It can differ from what was asked for.
    Level(String),
}

impl ChosenEffort {
    /// For the screen, so that a person sees what is really used.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Unset => None,
            Self::Off => Some("off"),
            Self::Level(word) => Some(word),
        }
    }

    /// The same as one of the levels a person can choose.
    pub fn level(&self) -> Option<Effort> {
        match self {
            Self::Unset => None,
            Self::Off => Some(Effort::Off),
            Self::Level(word) => level(word),
        }
    }
}

/// Why no level can be sent at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoLevel {
    /// The list of models isn't here yet.
    NotKnownYet,
    /// The list says that the model has none.
    HasNone,
    /// Nobody can tell how this provider wants to hear it.
    NoWord,
}

/// Tells the person when a model works at another effort than they asked for. `why` counts when none was sent.
pub(crate) fn other_effort(
    model: &str,
    asked: Effort,
    chosen: &ChosenEffort,
    why: NoLevel,
) -> Option<String> {
    let asked_word = name(asked);
    match chosen {
        ChosenEffort::Off => None,
        ChosenEffort::Level(word) if word == asked_word => None,
        ChosenEffort::Level(word) if asked == Effort::Off => {
            Some(format!("{model} requires thinking, so it uses the lowest effort level ({word})"))
        }
        ChosenEffort::Level(word) => {
            Some(format!("{model} doesn't support {asked_word} effort, so it uses {word}"))
        }
        ChosenEffort::Unset => Some(match why {
            NoLevel::NotKnownYet => {
                format!(
                    "{model} thinks at its own level for now, because the list of its levels isn't here yet"
                )
            }
            NoLevel::HasNone => format!("{model} has no effort levels, so {asked_word} has no effect"),
            NoLevel::NoWord => {
                format!(
                    "Blink Code doesn't know how to set effort for {model}, so {asked_word} has no effect"
                )
            }
        }),
    }
}

struct Family {
    patterns: Vec<String>,
    base: Map<String, Value>,
    variants: Vec<(Vec<String>, Map<String, Value>)>,
}

fn families() -> &'static [Family] {
    static LIST: OnceLock<Vec<Family>> = OnceLock::new();
    // A test reads every file, so a broken one never ships.
    LIST.get_or_init(|| FILES.iter().filter_map(|text| read_family(text).ok()).collect())
}

fn read_family(text: &str) -> Result<Family, String> {
    #[derive(Deserialize)]
    struct File {
        #[serde(rename = "match")]
        patterns: Vec<String>,
        #[serde(default)]
        variants: Vec<Map<String, Value>>,
        #[serde(flatten)]
        base: Map<String, Value>,
    }
    let mut file: File = serde_json::from_str(text).map_err(|e| e.to_string())?;
    // For people who read the file.
    file.base.remove("sources");
    file.base.remove("notes");
    let mut variants = Vec::new();
    for mut variant in file.variants {
        let patterns = variant.remove("match").ok_or("a variant needs `match`")?;
        variant.remove("notes");
        variants.push((serde_json::from_value(patterns).map_err(|e| e.to_string())?, variant));
    }
    Ok(Family { patterns: file.patterns, base: file.base, variants })
}

/// `Claude-Haiku-4.5` and `claude-haiku-4-5` are one model. A maker before the slash is kept,
/// because a private name such as `zai/my-model` says no more than that.
fn plain(model: &str) -> String {
    model.to_lowercase().replace(['.', '_', ' '], "-")
}

fn matches(patterns: &[String], model: &str) -> bool {
    patterns.iter().any(|pattern| {
        pattern.is_empty()
            || model.match_indices(pattern.as_str()).any(|(at, _)| {
                // `o3` must not match `foo3`, and `4-5` must not match `4-50`.
                let before = model[..at].chars().next_back();
                let after = model[at + pattern.len()..].chars().next();
                let last = pattern.chars().next_back();
                !before.is_some_and(char::is_alphanumeric)
                    && !(last.is_some_and(|c| c.is_ascii_digit())
                        && after.is_some_and(|c| c.is_ascii_digit()))
            })
    })
}

fn build(family: &Family, model: &str) -> Option<Profile> {
    let mut fields = family.base.clone();
    for (patterns, changes) in &family.variants {
        if matches(patterns, model) {
            fields.extend(changes.clone());
        }
    }
    serde_json::from_value(Value::Object(fields)).ok()
}

impl Profile {
    /// The profile for a model name in any provider's spelling. An unknown name gets the
    /// careful default.
    pub fn of(model: &str) -> Self {
        let model = plain(model);
        families()
            .iter()
            .filter(|family| matches(&family.patterns, &model))
            .find_map(|family| build(family, &model))
            .unwrap_or_else(Self::careful)
    }

    fn careful() -> Self {
        Self {
            family: "default".into(),
            formats: vec![Format::Chat, Format::Messages, Format::Responses],
            effort: Efforts::default(),
            thinking: Thinking::Never,
            temperature: Temperature::Send,
            replay: Replay::Keep,
            parallel_tool_calls: false,
            edit: EditForm::Replace,
            output_tokens: None,
            system_midway: false,
            compact_at: None,
            prompt: None,
            review: false,
            remind_to_check: true,
            tool_call_marks: Vec::new(),
            think_tags: true,
            chat_cache_marks: false,
            late_tools: None,
            large_pictures: None,
        }
    }

    /// Maps what a person asked for to a word this model knows. `listed` are the words the
    /// provider lists for exactly this model; they win over the family's.
    ///
    /// A missing level becomes the one its maker says it means, else the next lower one, so
    /// that nobody pays for more than they asked for. Where there is none below, and for `Off`
    /// where thinking can't be switched off, it is the weakest one.
    pub fn choose_effort(&self, asked: Option<Effort>, listed: Option<&[String]>) -> ChosenEffort {
        let Some(asked) = asked.or(self.effort.default) else { return ChosenEffort::Unset };
        let words = listed.unwrap_or(&self.effort.values);
        let levels: Vec<(Effort, &str)> =
            words.iter().filter_map(|word| Some((level(word)?, word.as_str()))).collect();
        let can_stop = levels.iter().any(|(level, _)| *level == Effort::Off)
            || (listed.is_none() && self.thinking != Thinking::Always);
        if asked == Effort::Off && can_stop {
            return ChosenEffort::Off;
        }
        let mut levels: Vec<_> = levels.into_iter().filter(|(level, _)| *level != Effort::Off).collect();
        levels.sort_by_key(|(level, _)| *level);
        let named = |wanted: &str| levels.iter().find(|(_, word)| *word == wanted).map(|(_, word)| *word);
        let instead = self.effort.instead.get(name(asked)).and_then(|word| named(word));
        let word = named(name(asked))
            .or(instead)
            .or_else(|| levels.iter().rfind(|(level, _)| *level < asked).map(|(_, word)| *word))
            .or_else(|| levels.first().map(|(_, word)| *word));
        word.map_or(ChosenEffort::Unset, |word| ChosenEffort::Level(word.to_owned()))
    }

    /// Whether this text holds a tool call that was written as text, so it never ran.
    pub fn has_tool_call_in_text(&self, text: &str) -> bool {
        self.tool_call_marks.iter().any(|mark| text.contains(mark.as_str()))
    }
}

pub(crate) fn name(effort: Effort) -> &'static str {
    match effort {
        Effort::Off => "off",
        Effort::Minimal => "minimal",
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "xhigh",
        Effort::Max => "max",
    }
}

fn level(word: &str) -> Option<Effort> {
    Some(match word {
        "none" | "off" => Effort::Off,
        "minimal" => Effort::Minimal,
        "low" => Effort::Low,
        "medium" => Effort::Medium,
        "high" => Effort::High,
        "xhigh" => Effort::Xhigh,
        "max" => Effort::Max,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: [Effort; 7] =
        [Effort::Off, Effort::Minimal, Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh, Effort::Max];

    #[test]
    fn every_file_and_every_variant_can_be_read() {
        for text in FILES {
            let family = read_family(text).unwrap();
            let read = |fields: &Map<String, Value>| {
                serde_json::from_value::<Profile>(Value::Object(fields.clone())).unwrap()
            };
            let name = read(&family.base).family;
            for (patterns, changes) in &family.variants {
                assert!(!patterns.is_empty(), "{name}");
                let mut fields = family.base.clone();
                fields.extend(changes.clone());
                read(&fields);
            }
        }
        assert_eq!(families().len(), FILES.len());
        assert_eq!(Profile::of("some/unknown-model"), Profile::careful());
    }

    #[test]
    fn names_find_their_family_in_every_spelling() {
        for (model, family) in [
            ("deepseek/deepseek-v4.1-flash-1214", "deepseek"),
            ("deepseek-r1:14b", "deepseek"),
            ("moonshotai/Kimi-K3.1-Pro", "kimi"),
            ("zai/glm-5.4", "glm"),
            ("~zai/glm-latest", "glm"),
            ("Qwen/Qwen4-35B-A3B", "qwen"),
            ("MiniMax-M4", "minimax"),
            ("us.anthropic.claude-opus-5-6-v1:0", "claude"),
            ("openai/gpt-6.2-sol", "gpt"),
            ("o3", "gpt"),
            ("openai/gpt-oss-120b", "gpt-oss"),
            ("google/gemini-4-neon", "gemini"),
            ("mistral/devstral-2", "default"),
            ("foo3", "default"),
            ("", "default"),
        ] {
            assert_eq!(Profile::of(model).family, family, "{model}");
        }
    }

    #[test]
    fn older_claude_models_have_their_own_rules() {
        assert_eq!(Profile::of("claude-opus-5.6").thinking, Thinking::Always);
        assert_eq!(Profile::of("claude-haiku-4-5-20251001").thinking, Thinking::Budget);
        assert_eq!(Profile::of("anthropic/claude-sonnet-4.6").temperature, Temperature::Send);
        assert_eq!(Profile::of("anthropic/claude-opus-5.6").temperature, Temperature::Fixed);
    }

    /// MODEL-155
    #[test]
    fn effort_becomes_a_word_the_model_knows() {
        let sent = |model: &str, effort| Profile::of(model).choose_effort(Some(effort), None);
        let is = |word: &str| ChosenEffort::Level(word.into());
        assert_eq!(sent("zai/glm-5.4", Effort::Medium), is("low"));
        assert_eq!(sent("zai/glm-5.4", Effort::Minimal), is("low"));
        assert_eq!(sent("zai/glm-5.4", Effort::Xhigh), is("high"));
        // Its maker documents both: medium and xhigh mean high.
        assert_eq!(sent("deepseek-v4.1-flash", Effort::Medium), is("high"));
        assert_eq!(sent("deepseek-v4.1-flash", Effort::Xhigh), is("high"));
        assert_eq!(sent("deepseek-v4.1-flash", Effort::Off), ChosenEffort::Off);
        assert_eq!(sent("kimi-k3.2-flash", Effort::Off), is("low"));
        assert_eq!(sent("kimi-k3.2-flash", Effort::Medium), is("medium"));
        assert_eq!(sent("kimi-k3.1-pro", Effort::Medium), is("low"));
        assert_eq!(sent("gemini-4-neon", Effort::Max), is("xhigh"));
        assert_eq!(sent("my-model", Effort::High), ChosenEffort::Unset);
    }

    /// MODEL-155: whatever is asked, the word sent is on the provider's list.
    #[test]
    fn a_listed_word_is_always_chosen() {
        let lists: [&[&str]; 5] = [
            &["none", "low", "high", "max"],
            &["low", "medium", "high"],
            &["minimal", "low"],
            &["high", "xhigh", "max"],
            &["none", "high", "ultra"],
        ];
        for model in ["deepseek-v4", "claude-opus-5.6", "gpt-6", "glm-5.4", "unknown"] {
            for list in lists {
                let list: Vec<String> = list.iter().map(ToString::to_string).collect();
                for effort in EVERY {
                    match Profile::of(model).choose_effort(Some(effort), Some(&list)) {
                        ChosenEffort::Level(word) => assert!(list.contains(&word) && word != "none"),
                        ChosenEffort::Off => assert!(list.contains(&"none".to_owned())),
                        ChosenEffort::Unset => panic!("{model} {effort:?} {list:?}"),
                    }
                }
            }
        }
    }

    /// MODEL-118, MODEL-119, MODEL-124
    #[test]
    fn a_tool_call_written_as_text_is_noticed() {
        for (model, text) in [
            ("qwen4-max", "<tool_call>{\"name\":\"Bash\"}</tool_call>"),
            ("deepseek-v4.1-flash", "<｜DSML｜tool_calls>"),
            ("minimax-m4", "<minimax:tool_call><invoke name=\"Read\">"),
            ("kimi-k3", "<|tool_calls_section_begin|>"),
            ("claude-opus-5", "court\n<invoke name=\"Bash\">"),
        ] {
            assert!(Profile::of(model).has_tool_call_in_text(text), "{model}");
        }
        assert!(!Profile::of("qwen4-max").has_tool_call_in_text("All done."));
    }
}
