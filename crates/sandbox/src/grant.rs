/// Opens one point of the sandbox for work that needs it. Only the person gives one, in their
/// settings; none is ever guessed from a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Grant {
    /// The socket of Docker. Whoever can talk to it can do anything on this computer, so this
    /// takes most of the sandbox away.
    Docker,
    /// The SSH agent and the public keys in `~/.ssh`, to sign commits. A command can use the
    /// keys the agent has, and can't read them.
    KeychainGit,
}
