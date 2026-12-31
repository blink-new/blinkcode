/// What went wrong, in words for the person. Never holds a token, a header or an environment value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("No MCP server named {name:?}{}", and_there_are(.known))]
    UnknownServer { name: String, known: Vec<String> },
    /// The entry in a settings file, or the arguments of `mcp add`, can't be used as they are.
    #[error("{0}")]
    Invalid(String),
    /// Reading or writing the settings failed.
    #[error("{0}")]
    Settings(String),
    /// The key in an entry, which no settings file may hold.
    #[error(
        "Couldn't save the server key: {0}. Try again or store the key in an environment variable and use `${{NAME}}`."
    )]
    KeyNotKept(String),
    /// Switched off, blocked by the company, or waiting for the person to trust or approve it.
    #[error("MCP server {server:?} can't run: {reason}")]
    NotAllowed { server: String, reason: String },
    #[error("MCP server {server:?} requires sign-in. Run `blinkcode mcp login {server}`.")]
    NeedsSignIn { server: String },
    /// It did not start, hung, crashed, or broke the protocol.
    #[error("MCP server {server:?} failed: {reason}")]
    Unavailable { server: String, reason: String },
    #[error("Sign-in failed for MCP server {server:?}: {reason}")]
    SignIn { server: String, reason: String },
}

fn and_there_are(names: &[String]) -> String {
    if names.is_empty() { String::new() } else { format!(". Available servers: {}.", names.join(", ")) }
}
