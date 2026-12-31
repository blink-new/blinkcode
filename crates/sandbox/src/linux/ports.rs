//! A port of a program outside, such as a database, for one command that got a yes to it.
//!
//! The sandbox has a `localhost` of its own. So we listen there on the same number, and pass on to the
//! port outside. All commands of a session share that `localhost`, and only some may use the port. So
//! we look up whose connection each one is.

use std::{
    collections::BTreeSet,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinHandle,
    time::timeout,
};

const MOST_CONNECTIONS: usize = 256;
const LONGEST_CONNECT: Duration = Duration::from_secs(10);

/// The first process in the sandbox of each command that may use a port.
type Commands = Arc<Mutex<BTreeSet<i32>>>;

/// Open as long as this is there.
#[derive(Debug)]
pub struct Port {
    task: JoinHandle<()>,
    commands: Commands,
}

impl Drop for Port {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// One command may use it, as long as this is there.
#[derive(Debug)]
pub struct Admitted {
    port: Arc<Port>,
    first: i32,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        self.port.commands.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.first);
    }
}

impl Port {
    /// `listener` is inside.
    pub fn open(listener: TcpListener, port: u16) -> Self {
        let commands = Commands::default();
        let known = Arc::clone(&commands);
        let task = tokio::spawn(async move {
            // Dropped with this task, which ends them all.
            let mut open = tokio::task::JoinSet::new();
            let room = Arc::new(Semaphore::new(MOST_CONNECTIONS));
            loop {
                while open.try_join_next().is_some() {}
                let Ok(place) = Arc::clone(&room).acquire_owned().await else { return };
                match listener.accept().await {
                    Ok((client, from)) => {
                        let commands = Arc::clone(&known);
                        open.spawn(async move {
                            let _place = place;
                            let _ = serve(client, from, port, &commands).await;
                        });
                    }
                    // Out of files, most likely. Some will be closed soon.
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                }
            }
        });
        Self { task, commands }
    }

    pub fn admit(self: &Arc<Self>, first: i32) -> Admitted {
        self.commands.lock().unwrap_or_else(PoisonError::into_inner).insert(first);
        Admitted { port: Arc::clone(self), first }
    }
}

async fn serve(mut client: TcpStream, from: SocketAddr, port: u16, commands: &Commands) -> io::Result<()> {
    let commands = commands.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let is_theirs = move || commands.iter().any(|first| belongs_to(*first, from, port));
    // Whoever can't be told gets nothing.
    if !tokio::task::spawn_blocking(is_theirs).await.unwrap_or(false) {
        return Ok(());
    }
    let places: [SocketAddr; 2] =
        [(IpAddr::V4(Ipv4Addr::LOCALHOST), port).into(), (IpAddr::V6(Ipv6Addr::LOCALHOST), port).into()];
    let mut server = timeout(LONGEST_CONNECT, TcpStream::connect(&places[..])).await??;
    client.set_nodelay(true)?;
    server.set_nodelay(true)?;
    copy_bidirectional(&mut client, &mut server).await.map(|_| ())
}

/// Whether a process of this sandbox holds the other end of a connection to `port`.
fn belongs_to(first: i32, from: SocketAddr, port: u16) -> bool {
    let own = Path::new("/proc").join(first.to_string());
    let Some(socket) =
        tables(&own).iter().find_map(|table| socket_of(table, from.port(), port).map(str::to_owned))
    else {
        return false;
    };
    let Ok(space) = std::fs::read_link(own.join("ns/pid")) else { return false };
    let socket = format!("socket:[{socket}]");
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    processes
        .map(|process| process.path())
        .filter(|process| std::fs::read_link(process.join("ns/pid")).is_ok_and(|own| own == space))
        .any(|process| {
            let files = std::fs::read_dir(process.join("fd")).into_iter().flatten().flatten();
            files
                .into_iter()
                .any(|file| std::fs::read_link(file.path()).is_ok_and(|leads| leads.as_os_str() == &*socket))
        })
}

/// The connections in the network of a process. A program that speaks both versions of IP has its own in
/// the second.
fn tables(process: &Path) -> [String; 2] {
    ["net/tcp", "net/tcp6"].map(|name| std::fs::read_to_string(process.join(name)).unwrap_or_default())
}

const CONNECTED: &str = "01";
const LISTENS: &str = "0A";

/// `sl local_address rem_address st … inode`, where an address is `0100007F:1538`.
fn rows(table: &str) -> impl Iterator<Item = (u16, u16, &str, &str)> {
    let port = |address: &str| u16::from_str_radix(address.rsplit(':').next()?, 16).ok();
    table.lines().skip(1).filter_map(move |line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        Some((port(fields.get(1)?)?, port(fields.get(2)?)?, *fields.get(3)?, *fields.get(9)?))
    })
}

fn socket_of(table: &str, local: u16, remote: u16) -> Option<&str> {
    let fits = |row: &(u16, u16, &str, &str)| (row.0, row.1, row.2) == (local, remote, CONNECTED);
    rows(table).find(fits).map(|(.., socket)| socket)
}

/// Whether anybody listens on it in the network of this process.
pub fn is_taken(process: &Path, port: u16) -> bool {
    tables(process)
        .iter()
        .any(|table| rows(table).any(|(local, _, state, _)| local == port && state == LISTENS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_is_found_in_the_list_of_the_system() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   \
                     0: 0100007F:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 11 1 0\n   \
                     1: 0100007F:1538 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 22 1 0\n   \
                     2: 0100007F:C350 0100007F:1538 01 00000000:00000000 00:00000000 00000000  1000        0 33 1 0\n   \
                     3: 0100007F:C351 0100007F:1538 06 00000000:00000000 00:00000000 00000000  1000        0 0 1 0\n";
        assert_eq!(socket_of(table, 50000, 5432), Some("33"));
        assert_eq!(socket_of(table, 5432, 50000), Some("22"), "our own end");
        assert_eq!(socket_of(table, 50001, 5432), None, "it is closed already");
        assert_eq!(socket_of("", 50000, 5432), None);
    }

    /// Its number can go to a process of another command.
    #[tokio::test]
    async fn nobody_may_use_a_port_after_its_command() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = Arc::new(Port::open(listener, 1));
        let (first, _second) = (port.admit(7), port.admit(8));
        drop(first);
        assert_eq!(*port.commands.lock().unwrap(), BTreeSet::from([8]));
    }

    #[test]
    fn who_listens_is_seen() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(is_taken(Path::new("/proc/self"), port));
        drop(listener);
        assert!(!is_taken(Path::new("/proc/self"), port));
    }
}
