//! Asks a provider whether a key works, which costs nothing, and which model to begin with.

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

/// Why a key was not taken, in words without any key.
pub struct Problem {
    pub words: String,
    /// The provider doesn't know it. Else nobody can say whether it works.
    pub is_refused: bool,
}

/// The models that can work, as the provider lists them. None where it doesn't say.
pub async fn models_with(endpoint: &Endpoint, key: &Secret) -> Result<Vec<String>, Problem> {
    let title = endpoint.title();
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
        // What the provider says about it often has a part of the key in it.
        Err(trouble) if trouble.kind == Kind::WrongKey => {
            return Err(Problem { words: format!("{title} refused this key"), is_refused: true });
        }
        Err(trouble) => return Err(unknown(format!("{title}: {}", trouble.message))),
    };
    let can_work = models.into_iter().filter(|model| model.tools != Some(false) && !model.decides);
    Ok(can_work.map(|model| model.id).collect())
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
