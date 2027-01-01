//! Which ports of this computer are taken by programs outside the sandbox.

use std::{
    collections::BTreeSet,
    ffi::CStr,
    io,
    net::{TcpListener, UdpSocket},
};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Ports {
    pub tcp: BTreeSet<u16>,
    pub udp: BTreeSet<u16>,
}

/// Kinds of records in the system's list, and where in them we look. They come in groups: one
/// about the address, then one about the socket.
const ADDRESS: u32 = 0x10;
const SOCKET: u32 = 0x01;
const LOCAL_PORT: usize = 18;
const OPTIONS: usize = 20;
const LAST_PROCESS: usize = 68;
/// Every record but the head and the tail is longer.
const HEAD: usize = 24;

struct Taken {
    port: u16,
    listens: bool,
    process: i32,
}

/// Those that no command of these process groups has. `None` when this version of macOS writes
/// its list in a way we don't know.
pub fn ports_of_others(groups: &BTreeSet<i32>) -> io::Result<Option<Ports>> {
    // Two of our own have to be on the list, or we don't read it right.
    let (tcp, udp) = (TcpListener::bind("127.0.0.1:0")?, UdpSocket::bind("127.0.0.1:0")?);
    let (own_tcp, own_udp) = (tcp.local_addr()?.port(), udp.local_addr()?.port());
    let (tcp, udp) = (list(c"net.inet.tcp.pcblist_n")?, list(c"net.inet.udp.pcblist_n")?);
    let me = std::process::id() as i32;
    let is_known = |list: &[Taken], port, listens| {
        list.iter().any(|t| t.port == port && t.process == me && t.listens == listens)
    };
    if !is_known(&tcp, own_tcp, true) || !is_known(&udp, own_udp, false) {
        return Ok(None);
    }
    let others = |taken: Vec<Taken>| -> BTreeSet<u16> {
        // SAFETY: only asks for a number.
        let is_ours = |process| groups.contains(&unsafe { libc::getpgid(process) });
        taken.into_iter().filter(|t| t.port != 0 && !is_ours(t.process)).map(|t| t.port).collect()
    };
    let listening = tcp.into_iter().filter(|taken| taken.listens).collect();
    let mut ports = Ports { tcp: others(listening), udp: others(udp) };
    ports.tcp.remove(&own_tcp);
    ports.udp.remove(&own_udp);
    Ok(Some(ports))
}

/// The process groups of those that listen on a port.
pub fn groups_on(port: u16) -> Vec<i32> {
    let all = list(c"net.inet.tcp.pcblist_n").unwrap_or_default();
    let here = all.into_iter().filter(|taken| taken.listens && taken.port == port);
    // SAFETY: only asks for a number.
    here.map(|taken| unsafe { libc::getpgid(taken.process) }).collect()
}

fn list(name: &CStr) -> io::Result<Vec<Taken>> {
    let bytes = read(name)?;
    let number = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
    let mut taken = Vec::new();
    let (mut at, mut port) = (HEAD, 0);
    while let (Some(length), Some(kind)) = (number(at), number(at + 4)) {
        let length = length as usize;
        if length <= HEAD {
            break;
        }
        if kind == ADDRESS
            && let Some(&[high, low]) = bytes.get(at + LOCAL_PORT..at + LOCAL_PORT + 2)
        {
            port = u16::from_be_bytes([high, low]);
        }
        if kind == SOCKET
            && let (Some(options), Some(process)) = (number(at + OPTIONS), number(at + LAST_PROCESS))
        {
            let listens = options & libc::SO_ACCEPTCONN as u32 != 0;
            taken.push(Taken { port, listens, process: process as i32 });
        }
        at += length.next_multiple_of(8);
    }
    Ok(taken)
}

fn read(name: &CStr) -> io::Result<Vec<u8>> {
    let nothing = std::ptr::null_mut;
    // The list may grow between asking for its length and reading it.
    for _ in 0..5 {
        let mut length = 0;
        // SAFETY: without a buffer the call only writes the length.
        if unsafe { libc::sysctlbyname(name.as_ptr(), nothing(), &raw mut length, nothing(), 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
        length += length / 8 + 4096;
        let mut bytes = vec![0_u8; length];
        // SAFETY: the buffer is as long as we say.
        let result = unsafe {
            libc::sysctlbyname(name.as_ptr(), bytes.as_mut_ptr().cast(), &raw mut length, nothing(), 0)
        };
        if result == 0 {
            bytes.truncate(length);
            return Ok(bytes);
        }
    }
    Err(io::Error::last_os_error())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_listed_unless_it_is_ours() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let others = ports_of_others(&BTreeSet::new()).unwrap().expect("a list we can read");
        assert!(others.tcp.contains(&port));
        // SAFETY: only asks for a number.
        let group = unsafe { libc::getpgrp() };
        let others = ports_of_others(&BTreeSet::from([group])).unwrap().unwrap();
        assert!(!others.tcp.contains(&port));
    }
}
