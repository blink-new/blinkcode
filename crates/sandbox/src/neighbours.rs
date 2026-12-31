//! The networks this computer is part of. Their addresses can look like any on the internet: a
//! rented server has a public one of its own, and at home every device has one of IPv6.

use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

/// An address of this computer, and how many of its bits all in that network share.
pub type Network = (IpAddr, u32);

pub fn networks() -> io::Result<Vec<Network>> {
    let mut all = Vec::new();
    let mut first = std::ptr::null_mut();
    // SAFETY: the list is ours until it is freed, and each entry is read as what it says it is.
    unsafe {
        if libc::getifaddrs(&raw mut first) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut next = first;
        while let Some(entry) = next.as_ref() {
            if let Some(address) = address(entry.ifa_addr) {
                let own = if address.is_ipv4() { 32 } else { 128 };
                all.push((address, bits(entry.ifa_netmask, address).unwrap_or(own)));
            }
            next = entry.ifa_next;
        }
        libc::freeifaddrs(first);
    }
    Ok(all)
}

/// SAFETY: it is null, or an address that is whole for its family.
unsafe fn address(address: *const libc::sockaddr) -> Option<IpAddr> {
    // SAFETY: the family says which of the two it is.
    unsafe {
        match i32::from(address.as_ref()?.sa_family) {
            libc::AF_INET => {
                let address = address.cast::<libc::sockaddr_in>().read_unaligned();
                Some(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr)).into())
            }
            libc::AF_INET6 => {
                let address = address.cast::<libc::sockaddr_in6>().read_unaligned();
                Some(Ipv6Addr::from(address.sin6_addr.s6_addr).into())
            }
            _ => None,
        }
    }
}

/// How many bits are set at the start of the mask. macOS leaves out its family and its last
/// zeros, so it is read as one of the address beside it.
///
/// SAFETY: it is null, or a mask for this address.
unsafe fn bits(mask: *const libc::sockaddr, of: IpAddr) -> Option<u32> {
    if mask.is_null() {
        return None;
    }
    let start = if of.is_ipv4() {
        std::mem::offset_of!(libc::sockaddr_in, sin_addr)
    } else {
        std::mem::offset_of!(libc::sockaddr_in6, sin6_addr)
    };
    let length = if of.is_ipv4() { 4 } else { 16 };
    #[cfg(target_os = "macos")]
    // SAFETY: the first byte says how long the whole is.
    let there = usize::from(unsafe { (*mask).sa_len }).saturating_sub(start).min(length);
    #[cfg(not(target_os = "macos"))]
    let there = length;
    // SAFETY: that many bytes are there.
    let bytes = unsafe { std::slice::from_raw_parts(mask.cast::<u8>().add(start), there) };
    let set = bytes.iter().take_while(|byte| **byte == 0xff).count();
    Some(set as u32 * 8 + bytes.get(set).map_or(0, |byte| byte.leading_ones()))
}

/// Whether the address is one of this computer, or a neighbour's.
pub fn is_near(address: IpAddr, networks: &[Network]) -> bool {
    networks.iter().any(|(own, shared)| {
        let (length, differs) = match (address.to_canonical(), own.to_canonical()) {
            (IpAddr::V4(a), IpAddr::V4(b)) => (32, u128::from(u32::from(a) ^ u32::from(b)) << 96),
            (IpAddr::V6(a), IpAddr::V6(b)) => (128, u128::from(a) ^ u128::from(b)),
            _ => return false,
        };
        // A tunnel to everywhere can say that all of the internet is its network.
        let shared = if *shared == 0 { length } else { *shared };
        differs.leading_zeros() >= shared
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_are_those_in_the_same_network() {
        let network = |own: &str, shared| (own.parse().unwrap(), shared);
        let networks = [
            network("203.0.113.9", 28),
            network("2001:db8:1:2::9", 64),
            network("198.51.100.7", 32),
            network("192.0.2.1", 0),
        ];
        for near in [
            "203.0.113.9",
            "203.0.113.1",
            "::ffff:203.0.113.1",
            "2001:db8:1:2:3:4:5:6",
            "198.51.100.7",
            "192.0.2.1",
        ] {
            assert!(is_near(near.parse().unwrap(), &networks), "{near}");
        }
        for far in ["203.0.113.16", "1.1.1.1", "2001:db8:1:3::9", "198.51.100.8", "192.0.2.2", "::"] {
            assert!(!is_near(far.parse().unwrap(), &networks), "{far}");
        }
    }

    /// The system's own list, read as it is written here.
    #[test]
    fn this_computer_is_on_its_own_list() {
        let networks = networks().unwrap();
        assert!(networks.contains(&("127.0.0.1".parse().unwrap(), 8)), "{networks:?}");
        let probe = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        // Sends nothing: only asks which address would be used.
        probe.connect("192.0.2.1:9").unwrap();
        let here = probe.local_addr().unwrap().ip();
        assert!(networks.iter().any(|(own, shared)| *own == here && *shared > 0), "{here}: {networks:?}");
        assert!(is_near(here, &networks) && is_near("127.9.9.9".parse().unwrap(), &networks));
    }
}
