use std::{collections::BTreeSet, sync::Arc};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, RunningCommand};
use blinkcode_protocol::Secret;

use crate::{Grant, NetworkPolicy};

/// What the person's settings open in the sandbox.
#[derive(Debug, Clone, Default)]
pub struct SandboxOptions {
    pub grants: BTreeSet<Grant>,
    /// The hosts for commands that may use the network. Without any, each host is refused.
    pub network_policy: Option<NetworkPolicy>,
}

/// Runs the commands of one session. Copies share what belongs to it, such as the temporary
/// folder, which goes with the last of them.
#[derive(Debug, Clone, Default)]
pub struct SandboxRunner {
    #[cfg_attr(not(unix), allow(dead_code, reason = "nothing can be confined there"))]
    session: Arc<Session>,
}

#[derive(Debug, Default)]
struct Session {
    #[cfg_attr(not(unix), allow(dead_code, reason = "nothing can be confined there"))]
    options: SandboxOptions,
    #[cfg(unix)]
    temporary: std::sync::OnceLock<Arc<crate::folders::Temporary>>,
    #[cfg(unix)]
    here: crate::system::Session,
    #[cfg(unix)]
    network: crate::proxy::Policy,
}

/// Who answers on a port of this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listener {
    /// A server that this session started, and that the command may talk to. It goes before a program
    /// outside.
    Inside,
    /// A program that isn't of this session. Only `local_ports` opens the way to it.
    Outside,
    Nobody,
}

impl SandboxRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_options(options: SandboxOptions) -> Self {
        #[cfg_attr(not(unix), allow(clippy::needless_update, reason = "it has more fields elsewhere"))]
        let session = Session { options, ..Session::default() };
        #[cfg(unix)]
        session.network.set(session.options.network_policy.clone().unwrap_or_default());
        Self { session: Arc::new(session) }
    }

    /// Counts from now on, for commands that run already too. Nothing holds to it on Windows,
    /// where no command is confined.
    #[cfg_attr(not(unix), allow(unused_variables, reason = "no command is confined there"))]
    pub fn set_network_policy(&self, policy: NetworkPolicy) {
        #[cfg(unix)]
        self.session.network.set(policy);
    }

    /// Who answers a command with these walls on that port of this computer. It only reads lists of the
    /// system, so it can be asked before each decision.
    pub fn listener(&self, port: u16, confinement: &blinkcode_api::Confinement) -> Listener {
        #[cfg(unix)]
        {
            let view = unix::View::of(confinement);
            if view.is_some_and(|view| self.session.here.serves(&view, port)) {
                return Listener::Inside;
            }
            if crate::system::is_taken(port) {
                return Listener::Outside;
            }
        }
        #[cfg(not(unix))]
        let _ = (port, confinement);
        Listener::Nobody
    }

    #[cfg(all(test, unix))]
    pub(crate) fn hosts(&self) -> &crate::proxy::Policy {
        &self.session.network
    }

    /// Why no command can be confined on this computer, as one sentence for the person. `None`
    /// when it can. The first call tries it out, which takes a few milliseconds.
    pub fn why_unconfined(&self) -> Option<&'static str> {
        #[cfg(unix)]
        return unix::why_unconfined();
        #[cfg(not(unix))]
        Some("Blink Code has no sandbox on Windows, so each command needs approval.")
    }
}

#[async_trait::async_trait]
impl CommandRunner for SandboxRunner {
    async fn start(&self, request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        let refuse = |why: &str| Err(CommandError::Start(why.into()));
        if request.command.contains('\0')
            || request.env.iter().any(|(n, v)| n.contains('\0') || v.contains('\0'))
        {
            return refuse("it has a NUL character, and the system would cut it off there");
        }
        if request.env.iter().any(|(name, _)| name.is_empty() || name.contains('=')) {
            return refuse("the name of a variable is empty or has an equals sign");
        }
        if !request.cwd.is_absolute() || !request.cwd.is_dir() {
            return refuse(&format!("there is no folder {}", request.cwd.display()));
        }
        #[cfg(unix)]
        return Ok(Box::new(self.run(request).await?));
        #[cfg(windows)]
        return crate::windows::run(&request, self.why_unconfined()).map(|running| Box::new(running) as _);
        #[cfg(not(any(unix, windows)))]
        refuse("this version can't run commands on this system")
    }

    async fn start_with_secrets(
        &self,
        mut request: CommandRequest,
        secrets: Vec<(String, Secret)>,
    ) -> Result<Box<dyn RunningCommand>, CommandError> {
        // From here the request goes to nobody but the system: into the variables of the command, by a file
        // that has no name, and never into the arguments of a program.
        request.env.extend(secrets.iter().map(|(name, value)| (name.clone(), value.expose().to_owned())));
        self.start(request).await
    }

    fn can_confine(&self) -> bool {
        self.why_unconfined().is_none()
    }

    /// Programs would run what somebody puts in one of these. Git and what copies a project leave empty folders alone.
    #[cfg(target_os = "linux")]
    fn kept_empty(
        &self,
        project: &std::path::Path,
        confinement: &blinkcode_api::Confinement,
    ) -> Vec<&'static str> {
        use crate::plan::{missing_in, real};
        let blinkcode_api::Confinement::Sandbox { writable, .. } = confinement else { return Vec::new() };
        let root = real(project);
        // Where commands can't write, nothing has to stand.
        let is_open = writable.iter().any(|place| real(&project.join(place)) == root);
        if is_open { missing_in(&root) } else { Vec::new() }
    }
}

#[cfg(unix)]
pub(crate) use unix::{Confined, View};

#[cfg(unix)]
mod unix {
    use std::{
        ffi::{OsStr, OsString},
        fs::File,
        os::{
            fd::OwnedFd,
            unix::{ffi::OsStrExt, fs::FileTypeExt},
        },
        path::{Path, PathBuf},
        sync::OnceLock,
        time::Duration,
    };

    use blinkcode_api::Confinement;
    use tokio::{io::AsyncReadExt, net::unix::pipe, time::timeout};

    use super::*;
    use crate::{
        environment::{environment, shell, without_retries},
        folders::{self, Temporary},
        guard::{Ticket, Unready},
        plan::{self, real},
        private,
        proxy::{Pass, Policy},
        running::{Ends, Running},
        spawn::{self, Launch, STATUS},
        system,
    };

    /// Far more than it takes on a computer that is busy with other things.
    const LONGEST_SETUP: Duration = Duration::from_secs(30);
    /// A socket or a folder that a wall was to cover can go away while the walls are built.
    const TRIES: usize = 5;

    /// Everything about files in the walls of a command. Who shares a `localhost` can hand on what it
    /// sees and do what it is asked to, so only commands with the same view share one.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct View([std::collections::BTreeSet<PathBuf>; 5]);

    impl View {
        /// `None` for a command that shares its `localhost` with nobody, or has no walls.
        pub fn of(confinement: &Confinement) -> Option<Self> {
            let Confinement::Sandbox {
                writable,
                read_only,
                unreadable,
                readable,
                unix_sockets,
                alone: false,
                ..
            } = confinement
            else {
                return None;
            };
            let places = [writable, read_only, unreadable, readable, unix_sockets];
            Some(Self(places.map(|places| places.iter().cloned().collect())))
        }
    }

    /// All that a system needs to know to build the walls around one command.
    pub struct Confined<'a> {
        pub command: Vec<OsString>,
        pub environment: Vec<(OsString, OsString)>,
        pub cwd: &'a Path,
        pub writable: &'a [PathBuf],
        pub read_only: &'a [PathBuf],
        pub hidden: &'a [PathBuf],
        pub shown: &'a [PathBuf],
        pub ours: &'a [PathBuf],
        pub at_home: &'a [plan::AtHome],
        pub on_path: &'a [PathBuf],
        pub kept: &'a [plan::Kept],
        /// Sockets of programs outside that the person opened.
        pub sockets: &'a [PathBuf],
        /// The terminal of the command, if it has one.
        pub terminal: Option<&'a OwnedFd>,
        #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "mounts and namespaces do it there"))]
        pub temporary: &'a Temporary,
        #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "mounts and namespaces do it there"))]
        pub session: &'a system::Session,
        /// Whether it may use the network.
        pub network: bool,
        /// The hosts it may reach. Without a network there are none, and the names are only noted.
        pub hosts: Policy,
        /// Whoever has the same shares its `localhost`. `None` shares it with nobody.
        pub view: Option<View>,
        /// Of programs outside.
        pub local_ports: &'a [u16],
        /// Its way through the proxy, once there is one.
        pub pass: Option<Pass>,
    }

    impl Confined<'_> {
        /// Programs find the proxy through these. One that doesn't look finds no way out. Its own
        /// servers are on this side of it.
        pub fn reach_through(&mut self, pass: Pass) {
            let proxy = OsString::from(pass.address());
            self.pass = Some(pass);
            let mut local = OsString::from("localhost,.localhost,127.0.0.1,0.0.0.0,::1,::");
            // Its own servers answer to this name too.
            if let Some(name) = name_of_this_computer() {
                local.push(",");
                local.push(name);
            }
            self.environment.retain(|(name, _)| !is_about_proxies(name));
            // Yarn since version 2 reads only its own.
            for name in ["http_proxy", "https_proxy", "all_proxy", "yarn_http_proxy", "yarn_https_proxy"] {
                self.environment.push((name.into(), proxy.clone()));
                self.environment.push((name.to_uppercase().into(), proxy.clone()));
            }
            self.environment.extend(["no_proxy", "NO_PROXY"].map(|name| (name.into(), local.clone())));
            // Node looks at the others only when it is told to.
            self.environment.push(("NODE_USE_ENV_PROXY".into(), "1".into()));
        }
    }

    fn name_of_this_computer() -> Option<OsString> {
        let mut name = [0_u8; 256];
        // SAFETY: the system writes no more than there is room for.
        let done = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) };
        let name = name.split(|byte| *byte == 0).next().filter(|name| done == 0 && !name.is_empty())?;
        Some(OsStr::from_bytes(name).to_owned())
    }

    fn is_about_proxies(name: &OsStr) -> bool {
        let name = name.to_string_lossy().to_lowercase();
        [
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "no_proxy",
            "node_use_env_proxy",
            "yarn_http_proxy",
            "yarn_https_proxy",
        ]
        .contains(&&*name)
    }

    pub fn why_unconfined() -> Option<&'static str> {
        static ANSWER: OnceLock<Option<String>> = OnceLock::new();
        let find = || {
            // On a thread of its own, because this may be called from anywhere.
            let tried = std::thread::spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
                let runtime = runtime.map_err(|error| error.to_string())?;
                runtime.block_on(try_out())
            });
            let answer = tried.join().unwrap_or_else(|_| Err("trying it out failed".into()));
            answer.err().map(|why| {
                format!("The sandbox is unavailable on this computer, so each command needs approval: {why}.")
            })
        };
        ANSWER.get_or_init(find).as_deref()
    }

    /// The only sure sign that commands can be confined here is one that was.
    async fn try_out() -> Result<(), String> {
        let runner = SandboxRunner::new();
        let nothing = Confinement::Sandbox {
            writable: vec![],
            read_only: vec![],
            unreadable: vec![],
            readable: vec![],
            without_variables: vec![],
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
            alone: false,
            local_ports: vec![],
        };
        let request = CommandRequest {
            command: "exit 7".into(),
            cwd: PathBuf::from("/"),
            env: vec![],
            confinement: nothing,
            terminal: None,
        };
        let mut command = runner.confine(&request).await?;
        match command.wait().await {
            Ok(7) => Ok(()),
            other => Err(format!("a test command ended with {other:?}")),
        }
    }

    impl SandboxRunner {
        pub(super) async fn run(&self, request: CommandRequest) -> Result<Running, CommandError> {
            match &request.confinement {
                Confinement::None => plain(&request).map_err(|error| CommandError::Start(error.to_string())),
                Confinement::Sandbox { .. } => {
                    if let Some(why) = why_unconfined() {
                        return Err(CommandError::Sandbox(why.into()));
                    }
                    self.confine(&request).await.map_err(CommandError::Sandbox)
                }
            }
        }

        async fn confine(&self, request: &CommandRequest) -> Result<Running, String> {
            let Confinement::Sandbox {
                writable,
                read_only,
                unreadable,
                readable,
                without_variables,
                unix_sockets,
                network,
                only_hosts,
                alone,
                local_ports,
            } = &request.confinement
            else {
                return Err("it was to run without a sandbox".into());
            };
            let temporary = self.temporary()?;
            let cwd = real(&request.cwd);
            let project = writable.iter().map(|root| real(root)).find(|root| cwd.starts_with(root));
            let project = project.unwrap_or(cwd);
            let (cache, mut variables) = folders::caches(&project)
                .or_else(|_| folders::caches_in(&temporary.own.join("cache")))
                .map_err(|error| format!("there is no place for its caches: {error}"))?;
            variables.extend(crate::java::variables(&project, &cache, request));
            for name in ["TMPDIR", "TMP", "TEMP"] {
                variables.push((name.into(), temporary.short.clone().into_os_string()));
            }
            // Zsh puts here-documents beside this name, which is in `/tmp` otherwise.
            variables.push(("TMPPREFIX".into(), temporary.short.join("zsh").into_os_string()));
            let view = View::of(&request.confinement);
            // Whoever listens at a socket outside can send things on, and Docker anything.
            let none = std::collections::BTreeSet::new();
            let grants = if *alone { &none } else { &self.session.options.grants };
            let unix_sockets = if *alone { &[][..] } else { unix_sockets };
            let mut sockets = Vec::new();
            if grants.contains(&Grant::Docker) {
                sockets.push(real(Path::new("/var/run/docker.sock")));
            }
            if grants.contains(&Grant::KeychainGit)
                && let Some(agent) = private::ssh_agent()
            {
                variables.push(("SSH_AUTH_SOCK".into(), agent.clone().into_os_string()));
                sockets.push(agent);
            }
            // What the person named, and nothing that a command has made of it since.
            let allowed: Vec<_> = writable.iter().map(|root| real(root)).collect();
            let settle = |paths: &[PathBuf]| -> Result<Vec<_>, String> {
                paths.iter().map(|path| plan::settled(path, &allowed)).collect()
            };
            // One that isn't there may still come, and on macOS it is open then. Naming a file or a
            // folder opens nothing.
            let is_socket =
                |path: &PathBuf| path.metadata().map_or(true, |about| about.file_type().is_socket());
            sockets.extend(settle(unix_sockets)?.into_iter().filter(is_socket));
            let (at_home, on_path, kept) = (plan::at_home(), plan::on_path(), private::kept());
            let mut hidden = private::private_places();
            let opened = private::open(&mut hidden, &settle(readable)?, unreadable);
            hidden.extend_from_slice(unreadable);
            // No session can look into the folder of another.
            hidden.push(temporary.shared.clone());
            let mut shown = private::shown(grants);
            // One that may be written to as well needs no rule that says less.
            shown.extend(opened.into_iter().filter(|path| !writable.iter().any(|root| real(root) == *path)));
            shown.extend(sockets.iter().filter(|socket| socket.exists()).cloned());
            let ours = [temporary.own.clone(), cache];
            let mut environment = environment(&request.env, &request.cwd, Some(variables));
            environment.retain(|(name, _)| !without_variables.iter().any(|without| name == without.as_str()));
            if !*network {
                without_retries(&mut environment);
            }
            let hosts = &self.session.network;
            let own = hosts.for_one(if *network { only_hosts.as_deref() } else { Some(&[]) });

            let mut why = String::new();
            for _ in 0..TRIES {
                let (ends, theirs) = Ends::new(request.terminal).map_err(|error| error.to_string())?;
                let mut confined = Confined {
                    command: shell_command(&request.command),
                    environment: environment.clone(),
                    cwd: &request.cwd,
                    writable,
                    read_only,
                    hidden: &hidden,
                    shown: &shown,
                    ours: &ours,
                    at_home: &at_home,
                    on_path: &on_path,
                    kept: &kept,
                    sockets: &sockets,
                    terminal: request.terminal.is_some().then_some(&theirs[0]),
                    temporary: &temporary,
                    session: &self.session.here,
                    network: *network,
                    hosts: own.clone(),
                    view: view.clone(),
                    local_ports,
                    pass: None,
                };
                let (launch, setup) = system::launch(&mut confined).await?;
                let pass = confined.pass.take();
                let ticket = Ticket::new();
                match enter(launch, setup, theirs, ticket.as_ref()).await {
                    Ok((child, walls)) => {
                        return Ok(Running::new(child, ends, Some((walls, temporary)), pass, ticket));
                    }
                    Err(error) => why = error,
                }
            }
            Err(why)
        }

        fn temporary(&self) -> Result<Arc<Temporary>, String> {
            if let Some(temporary) = self.session.temporary.get() {
                return Ok(Arc::clone(temporary));
            }
            let new = Temporary::new().map_err(|error| format!("there is no temporary folder: {error}"))?;
            Ok(Arc::clone(self.session.temporary.get_or_init(|| Arc::new(new))))
        }
    }

    fn shell_command(command: &str) -> Vec<OsString> {
        let (shell, options) = shell();
        let options = options.iter().map(OsString::from);
        std::iter::once(shell.into_os_string()).chain(options).chain([command.into()]).collect()
    }

    /// Without walls.
    fn plain(request: &CommandRequest) -> std::io::Result<Running> {
        let (ends, theirs) = Ends::new(request.terminal)?;
        let mut command = shell_command(&request.command).into_iter();
        let ticket = Ticket::new();
        let launch = Launch {
            program: command.next().unwrap_or_default().into(),
            args: command.collect(),
            environment: environment(&request.env, &request.cwd, None),
            folder: request.cwd.clone(),
            terminal: request.terminal.map(|_| 0),
            noted: ticket.as_ref().map(Ticket::in_child),
            ..Launch::default()
        };
        Ok(Running::new(launch.start(theirs)?, ends, None, None, ticket))
    }

    /// Builds the walls and waits until the command starts behind them. What goes wrong before
    /// that is told as a failure of the sandbox, and the command has not run.
    async fn enter(
        mut launch: Launch,
        mut setup: system::Setup,
        theirs: [OwnedFd; 3],
        ticket: Option<&Ticket>,
    ) -> Result<(tokio::process::Child, system::Walls), String> {
        let system = |error: std::io::Error| error.to_string();
        let (ready, ready_theirs) = spawn::pipe().map_err(system)?;
        let (said, said_theirs) = spawn::pipe().map_err(system)?;
        let numbers = STATUS..;
        launch.keep.extend(std::iter::once(ready_theirs).chain(theirs).zip(numbers));
        launch.noted = ticket.map(Ticket::in_child);
        let nothing = File::options().read(true).write(true).open("/dev/null").map_err(system)?;
        let stdio = [nothing.try_clone().map_err(system)?.into(), nothing.into(), said_theirs];
        let mut ready = pipe::Receiver::from_owned_fd(ready).map_err(system)?;
        let mut said = pipe::Receiver::from_owned_fd(said).map_err(system)?;

        let child = launch.start(stdio).map_err(system)?;
        let unready = Unready::new(&child);
        let slow = |_| Err(std::io::Error::other("it was not ready in time"));
        let entered = timeout(LONGEST_SETUP, setup.enter(unready.group(), ticket)).await.unwrap_or_else(slow);
        let failure = match entered {
            Ok(Some(walls)) => match timeout(LONGEST_SETUP, ready.read_u8()).await {
                Ok(Ok(_)) => {
                    unready.done();
                    return Ok((child, walls));
                }
                _ => {
                    walls.kill();
                    None
                }
            },
            Ok(None) => None,
            Err(error) => Some(error.to_string()),
        };
        drop(unready);
        // Not earlier: this lets go of a command that waits behind walls we don't watch.
        drop(setup);
        let mut words = Vec::new();
        // Nothing holds this pipe once all of them are dead.
        let _ = timeout(Duration::from_secs(1), said.read_to_end(&mut words)).await;
        Err(failure.unwrap_or_else(|| system::explain(&String::from_utf8_lossy(&words))))
    }
}
