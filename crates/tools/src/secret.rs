//! Asks the person for a key or a password. The answer says that it is there, never what it is.

use std::sync::Arc;

use blinkcode_api::{SecretWish, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::Access;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    args::{parse, refusal},
    paths::printable,
    tool::{Form, Shared, from_spec, quiet, shown, spec},
};

const LONGEST_NAME: usize = 64;
const LONGEST_TEXT: usize = 500;

/// Variables that decide which program runs, or what it does before it reads its arguments.
const STEERING: &[&str] = &[
    "CDPATH",
    "EDITOR",
    "ENV",
    "GLOBIGNORE",
    "HOME",
    "IFS",
    "LOGNAME",
    "OLDPWD",
    "PAGER",
    "PATH",
    "PS1",
    "PS2",
    "PS4",
    "PWD",
    "SHELL",
    "SHELLOPTS",
    "TEMP",
    "TERM",
    "TMP",
    "TMPDIR",
    "USER",
    "VISUAL",
    "ZDOTDIR",
];
const STEERING_STARTS: &[&str] = &["BASH", "BLINK", "DYLD_", "GIT_", "LC_", "LD_", "XDG_"];
const STEERING_ENDS: &[&str] = &["_OPTIONS", "_OPTS", "_PROXY", "OPT", "PATH", "STARTUP", "_COMMAND"];

pub struct RequestSecret {
    spec: Form,
    shared: Arc<Shared>,
}

#[derive(Deserialize)]
struct Args {
    name: String,
    label: String,
    why: String,
    page: Option<String>,
    command: Option<String>,
    unconfined_reason: Option<String>,
    #[serde(default)]
    replace: bool,
}

impl RequestSecret {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            spec: spec(
                "RequestSecret",
                "Ask the person for a key or password. Never ask for one in the chat. They type it into a hidden \
                 field and you never see it: a Bash call with `secrets: [\"STRIPE_KEY\"]` finds it in \
                 $STRIPE_KEY. With `command`, the exact one you will run, they are asked only once.",
                json!({
                    "name": {"type": "string", "description": "Of the variable, such as STRIPE_KEY"},
                    "label": {"type": "string", "description": "What it is, for the person"},
                    "why": {"type": "string"},
                    "page": {"type": "string", "description": "https address where they find it"},
                    "command": {"type": "string"},
                    "unconfined_reason": {"type": "string", "description": "As in Bash, if the command needs it"},
                    "replace": quiet(json!({"type": "boolean"})),
                }),
                &["name", "label", "why"],
            ),
            shared,
        }
    }
}

#[async_trait::async_trait]
impl Tool for RequestSecret {
    from_spec!();

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "name")
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: Args = parse(&self.spec, input)?;
        let problems: Vec<String> = [name_problem(&args.name), args.page.as_deref().and_then(page_problem)]
            .into_iter()
            .flatten()
            .collect();
        if !problems.is_empty() {
            return Err(refusal(&self.spec, &problems));
        }
        let command = args.command.filter(|command| !command.trim().is_empty());
        let command = command.map(|command| Access::Execute {
            command: command.replace("\r\n", "\n"),
            cwd: self.shared.folder(&context),
            unconfined_reason: args.unconfined_reason.filter(|reason| !reason.trim().is_empty()),
            hosts: Vec::new(),
        });
        let wish = SecretWish {
            name: args.name,
            label: one_line(&args.label),
            why: one_line(&args.why),
            page: args.page,
            command,
            replace: args.replace,
        };
        context.session.request_secret(wish).await
    }
}

/// For the card: nothing in it moves the cursor or hides a part.
fn one_line(text: &str) -> String {
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.len() > LONGEST_TEXT {
        text.truncate(crate::tool::floor(&text, LONGEST_TEXT));
        text.push('…');
    }
    printable(&text)
}

/// Why a secret can't have this name.
pub fn name_problem(name: &str) -> Option<String> {
    let is_plain = name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.len() <= LONGEST_NAME
        && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !is_plain {
        return Some(
            "`name` is that of a variable: capital letters, digits and `_`, such as STRIPE_KEY".into(),
        );
    }
    let steers = STEERING.contains(&name)
        || STEERING_STARTS.iter().any(|start| name.starts_with(start))
        || STEERING_ENDS.iter().any(|end| name.ends_with(end));
    // Those of Git's hosts are keys, and nothing of Git itself reads them.
    let is_key = ["_TOKEN", "_KEY", "_PASSWORD", "_SECRET"].iter().any(|end| name.ends_with(end));
    (steers && !(is_key && name.starts_with("GIT")))
        .then(|| format!("`name` can't be {name}: programs do something else when it is set"))
}

fn page_problem(page: &str) -> Option<String> {
    let is_plain = url::Url::parse(page).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
    });
    (!is_plain || page.chars().any(char::is_control) || page.len() > LONGEST_TEXT)
        .then(|| "`page` is a whole https address without a name or password in it".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_has_a_name_that_means_nothing_else() {
        for name in ["STRIPE_KEY", "DATABASE_URL", "PGPASSWORD", "GITHUB_TOKEN", "GIT_TOKEN", "A1"] {
            assert_eq!(name_problem(name), None, "{name}");
        }
        for name in [
            "",
            "stripe",
            "1A",
            "A-B",
            "A B",
            "A=B",
            "Ä",
            "PATH",
            "LD_PRELOAD",
            "BASH_ENV",
            "NODE_OPTIONS",
            "PERL5OPT",
            "PYTHONPATH",
            "PYTHONSTARTUP",
            "PROMPT_COMMAND",
            "GIT_SSH_COMMAND",
            "GIT_ASKPASS",
            "HTTPS_PROXY",
            "BLINK_API_KEY",
            "LD_KEY",
            "HOME",
        ] {
            assert!(name_problem(name).is_some(), "{name}");
        }
        assert!(name_problem(&"A".repeat(65)).is_some());
    }

    #[test]
    fn the_page_is_a_plain_address() {
        assert_eq!(page_problem("https://dashboard.stripe.com/apikeys"), None);
        for page in ["http://x.com", "file:///etc", "https://stripe.com@evil.com/", "javascript:1", "x", ""] {
            assert!(page_problem(page).is_some(), "{page}");
        }
    }
}
