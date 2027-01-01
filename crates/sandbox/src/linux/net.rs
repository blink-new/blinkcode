//! The network of a session: a namespace with nothing in it but `localhost`. All commands of the
//! session are in the same one, so a server that one started answers the next.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Error},
    net::Ipv4Addr,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{net::UnixDatagram, process::CommandExt},
    },
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use tokio::{io::AsyncReadExt, net::unix::pipe, time::timeout};

use super::ports::{self, Port};
use crate::{
    guard::{Ticket, Unready},
    proxy::Proxy,
    runner::View,
    spawn::{self, Launch, STATUS},
};

const LONGEST_SETUP: Duration = Duration::from_secs(30);

/// The networks of a session, each for the commands with one view of the files. What a command may reach
/// from there hangs on its password at the proxy.
#[derive(Debug, Default)]
pub struct Session {
    nets: Mutex<Vec<(View, Arc<Net>)>>,
    /// One at a time makes a new one, or two commands that start together would get one each.
    making: tokio::sync::Mutex<()>,
}

/// That nobody uses at the moment. The next command with that view starts a little faster with it.
const MOST_IDLE: usize = 4;

#[derive(Debug)]
pub struct Net {
    /// The user namespace that owns the other one. Whoever wants to join has to join it first.
    user: File,
    net: File,
    proxy: Option<Proxy>,
    /// The first process of each command that runs in there.
    commands: Mutex<BTreeSet<i32>>,
    /// Ports of programs outside that some of them may use.
    ports: Mutex<BTreeMap<u16, Weak<Port>>>,
}

/// A command runs in there, as long as this is there.
#[derive(Debug)]
pub struct Present(Arc<Net>, i32);

impl Drop for Present {
    fn drop(&mut self) {
        lock(&self.0.commands).remove(&self.1);
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Session {
    /// `open`: for a command that may use the network. Without a view it shares it with nobody: nobody
    /// finds a server of it, and it finds none. The network goes with it.
    pub async fn net(&self, bwrap: &str, open: bool, view: Option<&View>) -> Result<Arc<Net>, String> {
        let Some(view) = view else { return Net::new(bwrap, open).await.map(Arc::new) };
        let _one = self.making.lock().await;
        if let Some(net) = self.find(view).filter(|net| net.proxy.is_some() || !open) {
            return Ok(net);
        }
        let net = Arc::new(Net::new(bwrap, open).await?);
        let mut all = lock(&self.nets);
        let mut idle = 0;
        // From the newest on.
        for at in (0..all.len()).rev() {
            idle += usize::from(Arc::strong_count(&all[at].1) == 1);
            if idle >= MOST_IDLE && Arc::strong_count(&all[at].1) == 1 {
                all.remove(at);
            }
        }
        all.push((view.clone(), Arc::clone(&net)));
        Ok(net)
    }

    /// The newest with this view.
    fn find(&self, view: &View) -> Option<Arc<Net>> {
        lock(&self.nets).iter().rev().find(|(own, _)| own == view).map(|(_, net)| Arc::clone(net))
    }

    /// Whether a command with this view would reach a server of this session on that port.
    pub fn serves(&self, view: &View, port: u16) -> bool {
        self.find(view).is_some_and(|net| net.is_taken(port))
    }
}

impl Net {
    /// `open`: it has to have a proxy. Without a network a command does without one, if it must. Then only
    /// the names of the hosts are missing that it asks for.
    async fn new(bwrap: &str, open: bool) -> Result<Self, String> {
        let system = |error: Error| error.to_string();
        let (info, info_theirs) = spawn::pipe().map_err(system)?;
        let (ready, ready_theirs) = spawn::pipe().map_err(system)?;
        let (said, said_theirs) = spawn::pipe().map_err(system)?;
        let (wait, go) = spawn::pipe().map_err(system)?;
        let number = STATUS.to_string();
        let made = ["--unshare-user", "--unshare-net", "--cap-drop", "ALL", "--ro-bind", "/", "/"];
        // Says when `localhost` is there, and stays until we have hold of the namespaces.
        let holder = ["--info-fd", &number, "--", "/bin/sh", "-c", "echo; read go"];
        let ticket = Ticket::new();
        let launch = Launch {
            program: bwrap.into(),
            args: made.iter().chain(&holder).map(Into::into).collect(),
            folder: "/".into(),
            keep: vec![(info_theirs, STATUS)],
            noted: ticket.as_ref().map(Ticket::in_child),
            ..Launch::default()
        };
        let mut child = launch.start([wait, ready_theirs, said_theirs]).map_err(system)?;
        let unready = Unready::new(&child);
        let mut info = pipe::Receiver::from_owned_fd(info).map_err(system)?;
        let mut ready = pipe::Receiver::from_owned_fd(ready).map_err(system)?;
        let entered = timeout(LONGEST_SETUP, async {
            let pid = super::read_pid(&mut info).await?;
            ready.read_u8().await?;
            Ok::<_, Error>(pid)
        });
        let Ok(Ok(Some(pid))) = entered.await else {
            drop((go, unready));
            let mut words = Vec::new();
            let mut said = pipe::Receiver::from_owned_fd(said).map_err(system)?;
            let _ = timeout(Duration::from_secs(1), said.read_to_end(&mut words)).await;
            return Err(super::explain(&String::from_utf8_lossy(&words)));
        };
        let space = |kind: &str| File::open(format!("/proc/{pid}/ns/{kind}")).map_err(system);
        let mut net = Self {
            user: space("user")?,
            net: space("net")?,
            proxy: None,
            commands: Mutex::default(),
            ports: Mutex::default(),
        };
        net.proxy = match net.listener(0).and_then(Proxy::start) {
            Err(error) if open => return Err(system(error)),
            proxy => proxy.ok(),
        };
        // From here on it ends by itself.
        unready.done();
        drop(go);
        child.wait().await.map_err(system)?;
        Ok(net)
    }

    pub fn proxy(&self) -> Option<&Proxy> {
        self.proxy.as_ref()
    }

    pub fn enter(self: &Arc<Self>, first: i32) -> Present {
        lock(&self.commands).insert(first);
        Present(Arc::clone(self), first)
    }

    /// Opens a port of a program outside. Who may use it is said later.
    pub fn open_port(&self, port: u16) -> Result<Arc<Port>, String> {
        let mut ports = lock(&self.ports);
        if let Some(open) = ports.get(&port).and_then(Weak::upgrade) {
            return Ok(open);
        }
        let listener = self.listener(port).map_err(|error| match error.kind() {
            io::ErrorKind::AddrInUse => {
                format!("port {port} is taken in the sandbox by a server that this session started, so the program outside can't be reached there")
            }
            _ => format!("port {port} can't be opened: {error}"),
        })?;
        let open = Arc::new(Port::open(listener, port));
        ports.insert(port, Arc::downgrade(&open));
        Ok(open)
    }

    fn is_taken(&self, port: u16) -> bool {
        // Then it is us who listen, for a program outside.
        if lock(&self.ports).get(&port).is_some_and(|open| open.strong_count() > 0) {
            return false;
        }
        // Whoever listens there is alive, and all of them see the same network.
        let commands = lock(&self.commands).clone();
        commands.iter().any(|first| ports::is_taken(&Path::new("/proc").join(first.to_string()), port))
    }

    /// In the order they have to be joined in.
    pub fn namespaces(&self) -> io::Result<Vec<OwnedFd>> {
        Ok(vec![self.user.try_clone()?.into(), self.net.try_clone()?.into()])
    }

    /// A socket that listens inside, while whoever accepts from it is outside. A process has to
    /// go in to make it, since a socket belongs to the namespace it was made in.
    fn listener(&self, port: u16) -> io::Result<tokio::net::TcpListener> {
        let (ours, theirs) = UnixDatagram::pair()?;
        let (user, net) = (self.user.as_raw_fd(), self.net.as_raw_fd());
        // The one program that is at the same place on every system.
        let mut errand = Command::new("/bin/sh");
        errand.args(["-c", ":"]).env_clear().stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: between fork and exec only calls that are allowed there, and no allocation.
        unsafe {
            errand.pre_exec(move || {
                spawn::join(user)?;
                spawn::join(net)?;
                send(theirs.as_raw_fd(), listen(port)?)
            });
        }
        errand.status()?;
        ours.set_nonblocking(true)?;
        let listener = std::net::TcpListener::from(receive(ours.as_raw_fd())?);
        listener.set_nonblocking(true)?;
        tokio::net::TcpListener::from_std(listener)
    }
}

/// Room for one file number in a message, as the system lays it out.
#[repr(C)]
union Control {
    _aligned: libc::cmsghdr,
    bytes: [u8; 64],
}

/// SAFETY: only makes calls that are allowed after a fork.
unsafe fn listen(port: u16) -> io::Result<RawFd> {
    // SAFETY: plain numbers, and an address as long as we say.
    unsafe {
        let mut address: libc::sockaddr_in = std::mem::zeroed();
        address.sin_family = libc::AF_INET as libc::sa_family_t;
        address.sin_addr.s_addr = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
        address.sin_port = port.to_be();
        let size = size_of_val(&address) as libc::socklen_t;
        let socket = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        spawn::check(socket)?;
        // A connection that ended a moment ago would keep the port otherwise.
        let yes: libc::c_int = 1;
        let length = size_of_val(&yes) as libc::socklen_t;
        let (level, what) = (libc::SOL_SOCKET, libc::SO_REUSEADDR);
        spawn::check(libc::setsockopt(socket, level, what, (&raw const yes).cast(), length))?;
        spawn::check(libc::bind(socket, (&raw const address).cast(), size))?;
        spawn::check(libc::listen(socket, 128))?;
        Ok(socket)
    }
}

/// SAFETY: only makes calls that are allowed after a fork.
unsafe fn send(to: RawFd, file: RawFd) -> io::Result<()> {
    message(|message| {
        // SAFETY: the message has room for one number.
        unsafe {
            let head = libc::CMSG_FIRSTHDR(message);
            (*head).cmsg_level = libc::SOL_SOCKET;
            (*head).cmsg_type = libc::SCM_RIGHTS;
            (*head).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as u32) as _;
            libc::CMSG_DATA(head).cast::<RawFd>().write_unaligned(file);
            spawn::check(libc::sendmsg(to, message, 0) as i32)
        }
    })
}

fn receive(from: RawFd) -> io::Result<OwnedFd> {
    message(|message| {
        // SAFETY: the head is there only when the message has one, and the number is ours alone.
        unsafe {
            spawn::check(libc::recvmsg(from, message, libc::MSG_CMSG_CLOEXEC) as i32)?;
            let head = libc::CMSG_FIRSTHDR(message);
            if head.is_null() || (*head).cmsg_type != libc::SCM_RIGHTS {
                return Err(Error::other("the socket for the proxy did not arrive"));
            }
            Ok(OwnedFd::from_raw_fd(libc::CMSG_DATA(head).cast::<RawFd>().read_unaligned()))
        }
    })
}

fn message<T>(with: impl FnOnce(&mut libc::msghdr) -> io::Result<T>) -> io::Result<T> {
    let mut byte = [0_u8; 1];
    let mut part = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
    let mut control = Control { bytes: [0; 64] };
    // SAFETY: everything the message points to outlives the call.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &raw mut part;
    message.msg_iovlen = 1;
    message.msg_control = (&raw mut control).cast();
    // SAFETY: only computes a number.
    message.msg_controllen = unsafe { libc::CMSG_SPACE(size_of::<RawFd>() as u32) } as _;
    with(&mut message)
}
