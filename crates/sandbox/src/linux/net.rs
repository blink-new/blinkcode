//! The network of a session: a namespace with nothing in it but `localhost`. All commands of the
//! session are in the same one, so a server that one started answers the next.

use std::{
    fs::File,
    io::{self, Error},
    net::{Ipv4Addr, SocketAddrV4},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{fs::FileExt, net::UnixDatagram, process::CommandExt},
    },
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use blinkcode_api::Start as _;
use tokio::{io::AsyncReadExt, net::unix::pipe, time::timeout};

use crate::{
    guard::{Ticket, Unready},
    proxy::{Policy, Proxy},
    spawn::{self, Launch, STATUS},
};

const LONGEST_SETUP: Duration = Duration::from_secs(30);

/// Commands that may use the network are in another namespace than those that may not, because
/// `localhost` leads to the proxy there.
#[derive(Debug, Default)]
pub struct Session {
    closed: tokio::sync::Mutex<Option<Arc<Net>>>,
    open: tokio::sync::Mutex<Option<Arc<Net>>>,
}

#[derive(Debug)]
pub struct Net {
    /// The user namespace that owns the other one. Whoever wants to join has to join it first.
    user: File,
    net: File,
    /// What the system counts in there, for both kinds of addresses.
    counts: Vec<File>,
    proxy: Option<Proxy>,
}

impl Session {
    /// `policy` is there for a command that may use the network.
    pub async fn net(&self, bwrap: &str, policy: Option<&Policy>) -> Result<Arc<Net>, String> {
        // One with hosts of its own is alone in a network, so nobody uses its way out, and it
        // finds no other. The network goes with it.
        if policy.is_some_and(Policy::is_for_one) {
            return Net::new(bwrap, policy).await.map(Arc::new);
        }
        let mut place = if policy.is_some() { &self.open } else { &self.closed }.lock().await;
        if let Some(net) = &*place {
            return Ok(Arc::clone(net));
        }
        let net = Arc::new(Net::new(bwrap, policy).await?);
        Ok(Arc::clone(place.insert(net)))
    }
}

impl Net {
    async fn new(bwrap: &str, policy: Option<&Policy>) -> Result<Self, String> {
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
        let open = |kind: &str| File::open(format!("/proc/{pid}/ns/{kind}")).map_err(system);
        let counts = ["snmp", "snmp6"].map(|name| File::open(format!("/proc/{pid}/net/{name}")));
        let counts = counts.into_iter().flatten().collect();
        let mut net = Self { user: open("user")?, net: open("net")?, counts, proxy: None };
        if let Some(policy) = policy {
            let listener = net.listener().map_err(system)?;
            net.proxy = Some(Proxy::start(listener, policy.clone()).map_err(system)?);
        }
        // From here on it ends by itself.
        unready.done();
        drop(go);
        child.wait().await.map_err(system)?;
        Ok(net)
    }

    pub fn proxy(&self) -> Option<&Proxy> {
        self.proxy.as_ref()
    }

    /// How often something in here wanted to reach another computer and found no way. `None`: nobody counts, or there is a
    /// way, and then the proxy knows more.
    pub fn lost(&self) -> Option<u64> {
        if self.proxy.is_some() || self.counts.is_empty() {
            return None;
        }
        let read = |file: &File| {
            let (mut text, mut part) = (Vec::new(), [0; 4096]);
            while let Ok(count @ 1..) = file.read_at(&mut part, text.len() as u64) {
                text.extend_from_slice(&part[..count]);
            }
            String::from_utf8_lossy(&text).into_owned()
        };
        Some(self.counts.iter().map(|file| no_way(&read(file))).sum())
    }

    /// In the order they have to be joined in.
    pub fn namespaces(&self) -> io::Result<Vec<OwnedFd>> {
        Ok(vec![self.user.try_clone()?.into(), self.net.try_clone()?.into()])
    }

    /// A socket that listens inside, while whoever accepts from it is outside. A process has to
    /// go in to make it, since a socket belongs to the namespace it was made in.
    fn listener(&self) -> io::Result<tokio::net::TcpListener> {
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
                send(theirs.as_raw_fd(), listen()?)
            });
        }
        errand.start()?.wait()?;
        ours.set_nonblocking(true)?;
        let listener = std::net::TcpListener::from(receive(ours.as_raw_fd())?);
        listener.set_nonblocking(true)?;
        tokio::net::TcpListener::from_std(listener)
    }
}

/// Adds up what had no route. Where the system asks a server for names on this computer, nobody listens there, and that
/// counts too.
fn no_way(counts: &str) -> u64 {
    const WANTED: [&str; 4] = ["OutNoRoutes", "Ip6OutNoRoutes", "NoPorts", "Udp6NoPorts"];
    let mut found = 0;
    let mut lines = counts.lines().peekable();
    while let Some(line) = lines.next() {
        let words: Vec<&str> = line.split_whitespace().collect();
        // `Ip: Forwarding DefaultTTL …`, and the numbers for them in the next line. The newer file has a pair in each.
        if let (Some(kind), Some(next)) = (words.first().filter(|kind| kind.ends_with(':')), lines.peek())
            && next.starts_with(*kind)
        {
            let numbers = next.split_whitespace();
            let wanted = words.iter().zip(numbers).filter(|(name, _)| WANTED.contains(name));
            found += wanted.filter_map(|(_, number)| number.parse::<u64>().ok()).sum::<u64>();
            lines.next();
        } else if let [name, number] = words.as_slice()
            && WANTED.contains(name)
        {
            found += number.parse::<u64>().unwrap_or_default();
        }
    }
    found
}

/// Room for one file number in a message, as the system lays it out.
#[repr(C)]
union Control {
    _aligned: libc::cmsghdr,
    bytes: [u8; 64],
}

/// SAFETY: only makes calls that are allowed after a fork.
unsafe fn listen() -> io::Result<RawFd> {
    let any = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
    // SAFETY: plain numbers, and an address as long as we say.
    unsafe {
        let mut address: libc::sockaddr_in = std::mem::zeroed();
        address.sin_family = libc::AF_INET as libc::sa_family_t;
        address.sin_addr.s_addr = u32::from_ne_bytes(any.ip().octets());
        let size = size_of_val(&address) as libc::socklen_t;
        let socket = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        spawn::check(socket)?;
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
