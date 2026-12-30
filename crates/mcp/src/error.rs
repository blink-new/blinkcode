/// What went wrong, in words for the person. Never holds a token, a header or an environment value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("there is no MCP server named {name:?}{}", and_there_are(.known))]
    UnknownServer { name: String, known: Vec<String> },
    /// The entry in a settings file, or the arguments of `mcp add`, can't be used as they are.
    #[error("{0}")]
    Invalid(String),
    /// Reading or writing the settings failed.
    #[error("{0}")]
    Settings(String),
    /// Switched off, blocked by the company, or waiting for the person to trust or approve it.
    #[error("the MCP server {server:?} may not run: {reason}")]
    NotAllowed { server: String, reason: String },
    #[error("the MCP server {server:?} needs a sign-in. Run `blinkcode mcp login {server}`")]
    NeedsSignIn { server: String },
    /// It did not start, hung, crashed, or broke the protocol.
    #[error("the MCP server {server:?} is not working: {reason}")]
    Unavailable { server: String, reason: String },
    #[error("signing in to the MCP server {server:?} failed: {reason}")]
    SignIn { server: String, reason: String },
}

fn and_there_are(names: &[String]) -> String {
    if names.is_empty() { String::new() } else { format!(". There are: {}", names.join(", ")) }
}
