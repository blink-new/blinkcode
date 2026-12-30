//! The other tabs of a documentation page: a few lines of Python or JavaScript, or variables.

use super::{Address, Key, Wish, curl, key_from};
use blinkcode_config::Protocol;

/// `None` when no address stands in it.
pub fn read(text: &str) -> Option<Result<Wish, String>> {
    if let Some(found) = curl::from_exports(text) {
        return Some(found);
    }
    let address =
        ["base_url", "baseURL", "baseUrl", "api_base"].iter().find_map(|name| value_of(text, name))?;
    let mut wish = Wish::default();
    match Address::read(address) {
        Ok(address) => address.put_into(&mut wish),
        Err(problem) => return Some(Err(problem)),
    }
    wish.protocol = wish.protocol.or(if text.to_lowercase().contains("anthropic") {
        Some(Protocol::Messages)
    } else if text.contains("responses.create") {
        Some(Protocol::Responses)
    } else {
        Some(Protocol::Chat)
    });
    wish.key = variable_in(text)
        .or_else(|| {
            let names = ["api_key", "apiKey", "auth_token", "authToken"];
            names.iter().find_map(|name| value_of(text, name)).map(key_from)
        })
        .unwrap_or_default();
    if let Some(model) = value_of(text, "model") {
        wish.model(model);
    }
    Some(Ok(wish))
}

/// The text in quotes after `name=` or `name:`, also `"name":`.
fn value_of<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.match_indices(name).find_map(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].trim_start_matches(['"', '\'']).trim_start();
        let value = after.strip_prefix([':', '='])?.trim_start();
        let quote = value.chars().next().filter(|c| ['"', '\'', '`'].contains(c))?;
        let whole = before.is_none_or(|c| !c.is_alphanumeric() && c != '_');
        whole.then(|| value[1..].split(quote).next().unwrap_or_default())
    })
}

/// `os.environ["NAME"]`, `os.getenv("NAME")` or `process.env.NAME`.
fn variable_in(text: &str) -> Option<Key> {
    let after = ["process.env.", "os.environ[", "os.environ.get(", "os.getenv(", "process.env["]
        .iter()
        .find_map(|start| text.split_once(start).map(|(_, rest)| rest))?;
    let name = super::name_at(after.trim_start_matches(['"', '\'']));
    (!name.is_empty()).then(|| Key::Variable(name.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_example_in_python_or_javascript_is_enough() {
        let python = "client = OpenAI(\n    api_key=os.environ.get(\"DEEPSEEK_API_KEY\"),\n    \
                      base_url=\"https://api.deepseek.com\")\nclient.chat.completions.create(\n    model=\"deepseek-flash\",";
        let read_python = read(python).unwrap().unwrap();
        assert_eq!(read_python.address, "https://api.deepseek.com");
        assert_eq!(read_python.key, Key::Variable("DEEPSEEK_API_KEY".into()));
        assert_eq!(read_python.models, ["deepseek-flash"]);
        assert_eq!(read_python.protocol, Some(Protocol::Chat));

        let script =
            "const c = new Anthropic({ baseURL: 'https://x.example/inference', apiKey: process.env.X_KEY })";
        let read_script = read(script).unwrap().unwrap();
        assert_eq!(read_script.protocol, Some(Protocol::Messages));
        assert_eq!(read_script.key, Key::Variable("X_KEY".into()));
        assert!(read("print('hello')").is_none());
    }
}
