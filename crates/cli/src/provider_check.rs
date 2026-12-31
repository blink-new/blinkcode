//! Asks a provider whether a key works, which costs nothing, and which model to begin with.

use blinkcode_account::ProviderKeyError;
use blinkcode_models::{
    Endpoint,
    look::{Asked, Kind, look_at},
};
use blinkcode_net::Net;
use blinkcode_protocol::Secret;

/// The model at each provider to begin with, by a part of its name, the best guess first. All of
/// them are good at calling tools.
const TO_BEGIN: [(&str, &[&str]); 9] = [
    ("anthropic", &["claude-sonnet-5", "claude-sonnet", "claude-haiku", "claude"]),
    ("openai", &["gpt-6.2-sol", "gpt-6-luna", "gpt-6", "gpt-5"]),
    ("openrouter", &["deepseek/deepseek-v4.1-flash", "deepseek/deepseek-v4", "z-ai/glm-5"]),
    ("vercel", &["deepseek/deepseek-v4.1-flash", "deepseek/deepseek-v4", "zai/glm-5"]),
    ("deepseek", &["deepseek-v4.1-flash", "deepseek-v4", "deepseek-chat", "deepseek"]),
    ("moonshot", &["kimi-k3.2-flash", "kimi-k3", "kimi"]),
    ("zai", &["glm-5.4", "glm-5", "glm"]),
    ("google", &["gemini-4", "gemini-3", "gemini"]),
    ("minimax", &["minimax-m4", "minimax-m"]),
];

/// As many letters of a key in a row may be a word by themselves.
const MOST_OF_KEY: usize = 4;
/// A longer one is for nobody who only wants to paste a key.
const LONGEST_REASON: usize = 100;

/// Why a key was not taken, in words without any key.
pub struct Problem {
    pub words: String,
    /// The provider doesn't know it. Else nobody can say whether it works.
    pub is_refused: bool,
}

/// The models that can work, as the provider lists them. None where it doesn't say.
pub async fn models_with(endpoint: &Endpoint, key: &Secret) -> Result<Vec<String>, Problem> {
    let title = endpoint.title();
    // It opens the whole account at Blink, and goes nowhere else.
    if key.expose().trim().starts_with("blnk_") {
        let words = ProviderKeyError::BlinkKey(title.to_owned()).to_string();
        return Err(Problem { words, is_refused: true });
    }
    let unknown = |words: String| Problem { words, is_refused: false };
    let base_url = endpoint
        .base_url
        .parse()
        .map_err(|error| unknown(format!("The address of {title} can't be used: {error}")))?;
    let asked = Asked {
        base_url,
        key: Some(key.clone()),
        key_header: None,
        headers: endpoint.headers.clone(),
        query: endpoint.query.clone(),
        format: endpoint.formats.first().copied(),
    };
    let seen = look_at(&asked, &Net::new(blinkcode_net::Settings::from_env())).await;
    let models = match seen {
        Ok(seen) => seen.models,
        Err(trouble) if matches!(trouble.kind, Kind::NoList) => Vec::new(),
        Err(trouble) if trouble.kind == Kind::WrongKey => {
            let why = reason(&trouble.message, key).map(|why| format!(": {why}")).unwrap_or_default();
            let page = endpoint.keys_page.as_ref();
            let page = page.map(|page| format!(". Get one at {page}")).unwrap_or_default();
            return Err(Problem { words: format!("{title} refused this key{why}{page}"), is_refused: true });
        }
        Err(trouble) => return Err(unknown(format!("{title}: {}", trouble.message))),
    };
    let can_work = models.into_iter().filter(|model| model.tools != Some(false) && !model.decides);
    Ok(can_work.map(|model| model.id).collect())
}

/// The first sentence of what the provider says, which often has a part of the key in it.
fn reason(message: &str, key: &Secret) -> Option<String> {
    let (_, says) = message.split_once(": ")?;
    let first = says.lines().next()?.split(". ").next()?.split(" (").next()?;
    let key = key.expose().to_lowercase();
    let is_of_key = |word: &str| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        word.len() >= MOST_OF_KEY && key.contains(&word)
    };
    let hides = |word: &&str| word.contains(['*', '•', '…', '[']) || word.contains("..") || is_of_key(word);
    let mut words = String::new();
    for word in first.split_whitespace() {
        if hides(&word) {
            words.truncate(words.trim_end_matches(':').len());
        } else {
            words.push_str(if words.is_empty() { "" } else { " " });
            words.push_str(word);
        }
    }
    let words = words.trim_end_matches([':', '.', ',']);
    (!words.is_empty() && words.chars().count() <= LONGEST_REASON).then(|| words.to_owned())
}

/// Of those that are there. Routes such as `:batch` answer much later, and are never meant.
pub fn to_begin(provider: &str, names: &[String]) -> Option<String> {
    let (_, wanted) = TO_BEGIN.iter().find(|(name, _)| *name == provider)?;
    wanted.iter().find_map(|part| {
        let fits = |name: &&String| {
            let name = name.to_lowercase();
            name.contains(part) && !name.contains(':') && !name.contains("vision") && !name.contains("embed")
        };
        // The shortest is the plain one, without a date or a variant behind it.
        names.iter().filter(fits).min_by_key(|name| name.len()).cloned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the providers answered on December 31, 2026, when they were asked with this made-up key.
    #[test]
    fn a_reason_holds_nothing_of_the_key() {
        let key = Secret::new("sk-proj-hello0123456789hello");
        for (says, reason_is) in [
            (
                "Incorrect API key provided: sk-proj-****************ello. You can find your API key at \
                 https://platform.openai.com/account/api-keys.",
                Some("Incorrect API key provided"),
            ),
            (
                "Authentication Fails, Your api key: ****ello is invalid (request_id: 97b91d87-acf7-41f8)",
                Some("Authentication Fails, Your api key is invalid"),
            ),
            (
                "Invalid API key: this is not an OpenRouter API key. OpenRouter keys start with \"sk-or-\".",
                Some("Invalid API key: this is not an OpenRouter API key"),
            ),
            ("invalid x-api-key", Some("invalid x-api-key")),
            ("token expired or incorrect", Some("token expired or incorrect")),
            // Made up, for whoever writes more of it.
            ("The key hello0123456789 is unknown", Some("The key is unknown")),
            ("[hidden]", None),
        ] {
            let found = reason(&format!("The server rejected this key: {says}"), &key);
            assert_eq!(found.as_deref(), reason_is, "{says}");
        }
        assert_eq!(reason("The server rejected this key", &key), None);
    }

    #[test]
    fn the_first_model_is_the_plain_one_that_is_there() {
        let names = |all: &[&str]| all.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        let router = names(&[
            "deepseek/deepseek-v4.1-flash-1214:batch",
            "deepseek/deepseek-v4.1-flash-1214",
            "deepseek/deepseek-v4.1-flash",
            "z-ai/glm-5.4",
        ]);
        assert_eq!(to_begin("openrouter", &router).as_deref(), Some("deepseek/deepseek-v4.1-flash"));
        assert_eq!(to_begin("openrouter", &names(&["z-ai/glm-5.4"])).as_deref(), Some("z-ai/glm-5.4"));
        assert_eq!(to_begin("openrouter", &names(&["other/one"])), None);
        assert_eq!(to_begin("bedrock", &names(&["claude"])), None, "nobody guesses there");
    }
}
