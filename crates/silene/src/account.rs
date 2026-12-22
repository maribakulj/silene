//! Who is behind a connection. The other accounts of a computer read the
//! command line of the browser, and with it the code that opens the private
//! pages: that code only serves the account Silene runs under.

use std::net::SocketAddr;

/// Whether the program that connected from `peer` to `ours`, on this computer,
/// belongs to the account of Silene. A doubt is a no.
pub fn is_ours(peer: SocketAddr, ours: SocketAddr) -> bool {
    peer.ip().is_loopback() && holds(peer, ours)
}

/// The kernel says to whom each connection belongs.
#[cfg(target_os = "linux")]
fn holds(peer: SocketAddr, ours: SocketAddr) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(me) = std::fs::metadata("/proc/self") else {
        return false;
    };
    // A browser may speak IPv4 through an IPv6 connection.
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|table| {
        std::fs::read_to_string(table)
            .is_ok_and(|table| owner(&table, peer, ours) == Some(me.uid()))
    })
}

/// The account of the connection from `from` to `to`, in a table of
/// `/proc/net`.
#[cfg(target_os = "linux")]
fn owner(table: &str, from: SocketAddr, to: SocketAddr) -> Option<u32> {
    table.lines().skip(1).find_map(|line| {
        let mut columns = line.split_whitespace().skip(1);
        let found = [columns.next()?, columns.next()?].map(address);
        if found != [Some(from), Some(to)] {
            return None;
        }
        // After the state, the queues, the timer and the retries.
        columns.nth(4)?.parse().ok()
    })
}

/// `0100007F:1D1D`: each group of 32 bits in the order of the processor.
#[cfg(target_os = "linux")]
fn address(text: &str) -> Option<SocketAddr> {
    use std::net::IpAddr;
    let (ip, port) = text.split_once(':')?;
    let mut bytes = Vec::with_capacity(16);
    for group in ip.as_bytes().chunks(8) {
        let group = u32::from_str_radix(std::str::from_utf8(group).ok()?, 16).ok()?;
        bytes.extend(group.to_ne_bytes());
    }
    let ip = match <[u8; 4]>::try_from(&bytes[..]) {
        Ok(ip) => IpAddr::from(ip),
        Err(_) => IpAddr::from(<[u8; 16]>::try_from(&bytes[..]).ok()?).to_canonical(),
    };
    Some(SocketAddr::new(ip, u16::from_str_radix(port, 16).ok()?))
}

/// `lsof` shows an account nothing but its own connections.
#[cfg(target_os = "macos")]
fn holds(peer: SocketAddr, ours: SocketAddr) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Some(me) = std::env::var_os("HOME").and_then(|home| std::fs::metadata(home).ok()) else {
        return false;
    };
    std::process::Command::new("/usr/sbin/lsof")
        .args(["-nP", "-a", "-Fn", "-u", &me.uid().to_string()])
        .arg(format!("-iTCP@{}:{}", peer.ip(), peer.port()))
        .output()
        .is_ok_and(|found| {
            String::from_utf8_lossy(&found.stdout)
                .lines()
                .any(|line| line == format!("n{peer}->{ours}"))
        })
}

/// Windows shows the command line of a program to its own account and to the
/// administrators only: there is nobody to keep out.
#[cfg(windows)]
fn holds(_: SocketAddr, _: SocketAddr) -> bool {
    true
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn a_connection_belongs_to_the_account_that_made_it() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let ours = listener.local_addr().unwrap();
        let link = TcpStream::connect(ours).unwrap();
        assert!(is_ours(link.local_addr().unwrap(), ours));
        assert!(!is_ours("127.0.0.1:1".parse().unwrap(), ours), "nobody");

        let (from, to) = ("127.0.0.1:40000", "127.0.0.1:7453");
        let (from, to) = (from.parse().unwrap(), to.parse().unwrap());
        let head =
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid\n";
        let theirs = "   0: 0100007F:9C40 0100007F:1D1D 01 00000000:00000000 00:00000000 00000000  1002        0 1 1\n";
        let wide = "   0: 0000000000000000FFFF00000100007F:9C40 0000000000000000FFFF00000100007F:1D1D 01 00000000:00000000 00:00000000 00000000  1003        0 1 1\n";
        assert_eq!(owner(&format!("{head}{theirs}"), from, to), Some(1002));
        assert_eq!(owner(&format!("{head}{wide}"), from, to), Some(1003));
        assert_eq!(owner(&format!("{head}{theirs}"), to, from), None);
    }
}
