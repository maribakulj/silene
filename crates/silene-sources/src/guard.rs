//! Which machines a source may lead to.
//!
//! An address is public, internal or forbidden. Forbidden ones (cloud
//! metadata, link-local, multicast) are never contacted. Internal ones only
//! when the operator typed that very host, and confirmed it if its name does
//! not say so by itself. The check is made on the addresses actually connected
//! to, so a name cannot pass on one address and connect to another.

use crate::failure::{Code, Failure};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use url::{Host, Url};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Public,
    Internal,
    Forbidden,
}

fn class_v4(ip: Ipv4Addr) -> Class {
    let [a, b, c, _] = ip.octets();
    match (a, b, c) {
        (0, ..) | (169, 254, _) | (192, 0, 0) | (224..=255, ..) => Class::Forbidden,
        (100, 100, 100) if ip == Ipv4Addr::new(100, 100, 100, 200) => Class::Forbidden,
        // What Azure tells its own machines, at an address that looks public.
        (168, 63, 129) if ip == Ipv4Addr::new(168, 63, 129, 16) => Class::Forbidden,
        (127 | 10, ..) | (172, 16..=31, _) | (192, 168, _) => Class::Internal,
        (100, 64..=127, _) | (198, 18..=19, _) => Class::Internal,
        _ => Class::Public,
    }
}

/// The IPv4 addresses an IPv6 one leads to: mapped, compatible, NAT64, 6to4,
/// Teredo.
fn embedded_v4(ip: Ipv6Addr) -> Vec<Ipv4Addr> {
    let s = ip.segments();
    let v4 = |hi: u16, lo: u16| Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo));
    let last = v4(s[6], s[7]);
    match s {
        [0, 0, 0, 0, 0, 0xffff, ..] => vec![last],
        [0, 0, 0, 0, 0, 0, ..] if u128::from(ip) > 1 => vec![last],
        [0x64, 0xff9b, 0 | 1, ..] => vec![last],
        [0x2002, hi, lo, ..] => vec![v4(hi, lo)],
        [0x2001, 0, hi, lo, ..] => vec![v4(hi, lo), v4(!s[6], !s[7])],
        _ => Vec::new(),
    }
}

pub fn class(ip: IpAddr) -> Class {
    match ip {
        IpAddr::V4(ip) => class_v4(ip),
        IpAddr::V6(ip) => {
            let s = ip.segments();
            let own = if ip.is_unspecified()
                || s[0] & 0xffc0 == 0xfe80
                || s[0] & 0xff00 == 0xff00
                || ip == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
            {
                Class::Forbidden
            } else if ip.is_loopback() || s[0] & 0xfe00 == 0xfc00 || s[0] & 0xffc0 == 0xfec0 {
                Class::Internal
            } else {
                Class::Public
            };
            embedded_v4(ip)
                .into_iter()
                .map(class_v4)
                .fold(own, Class::max)
        }
    }
}

/// `localhost`, a name without a dot, a suffix reserved for private use: the
/// name itself says the machine is internal.
fn private_name(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    !host.contains('.')
        || [".localhost", ".local", ".internal", ".home.arpa"]
            .iter()
            .any(|s| host.ends_with(s))
}

const METADATA_NAMES: [&str; 3] = [
    "metadata.google.internal",
    "metadata.goog",
    "instance-data.ec2.internal",
];

/// Whether `url` is on this machine: the only place a password may go without
/// HTTPS.
pub fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// What the operator allowed: one host, the one they typed.
#[derive(Debug, Clone)]
pub struct Perimeter {
    host: String,
    /// They confirmed that this host is on the internal network.
    confirmed: bool,
}

fn bare(host: &str) -> String {
    host.trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

impl Perimeter {
    pub fn new(address: &Url, confirmed_internal: bool) -> Self {
        Self {
            host: bare(address.host_str().unwrap_or_default()),
            confirmed: confirmed_internal,
        }
    }

    /// For a host the operator gave as a machine of theirs.
    pub fn trusting(host: &str) -> Self {
        Self {
            host: bare(host),
            confirmed: true,
        }
    }

    /// Whether `host` may resolve to internal addresses.
    pub fn allows_internal(&self, host: &str) -> bool {
        let host = bare(host);
        host == self.host
            && (self.confirmed || host.parse::<IpAddr>().is_ok() || private_name(&host))
    }

    /// The addresses of an answer that may be connected to. One forbidden
    /// address, or one internal address behind a public name, refuses it all.
    pub fn admit(&self, host: &str, found: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, Failure> {
        let refuse = |code| Err(Failure::new(code, bare(host)));
        let worst = found.iter().map(|a| class(a.ip())).max();
        match worst {
            None => refuse(Code::NameNotFound),
            Some(Class::Forbidden) => refuse(Code::ForbiddenAddress),
            Some(Class::Internal) if !self.allows_internal(host) => refuse(Code::InternalAddress),
            _ => Ok(found),
        }
    }

    /// Resolves and checks, as every new connection does.
    pub fn resolve(&self, host: &str) -> Result<Vec<SocketAddr>, Failure> {
        if METADATA_NAMES.contains(&bare(host).as_str()) {
            return Err(Failure::new(Code::ForbiddenAddress, bare(host)));
        }
        let found = (host, 0)
            .to_socket_addrs()
            .map_err(|_| Failure::new(Code::NameNotFound, bare(host)))?;
        self.admit(host, found.collect())
    }

    /// Before each request and each redirection: scheme, and literal addresses,
    /// which no name resolution will see.
    pub fn check_url(&self, url: &Url) -> Result<(), Failure> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(Failure::new(Code::InvalidAddress, url.scheme()));
        }
        let ip = match url.host() {
            None => return Err(Code::InvalidAddress.into()),
            Some(Host::Domain(name)) if METADATA_NAMES.contains(&bare(name).as_str()) => {
                return Err(Failure::new(Code::ForbiddenAddress, name));
            }
            Some(Host::Domain(_)) => return Ok(()),
            Some(Host::Ipv4(ip)) => IpAddr::V4(ip),
            Some(Host::Ipv6(ip)) => IpAddr::V6(ip),
        };
        self.admit(&ip.to_string(), vec![SocketAddr::new(ip, 0)])
            .map(|_| ())
    }
}

/// What a person typed or pasted, as an address without anything secret.
/// `catalogue.example.org/koha` is given HTTPS; a local name keeps HTTP.
pub fn parse_address(typed: &str) -> Result<Url, Failure> {
    let typed = typed.trim();
    let with_scheme = if typed.contains("://") {
        typed.to_owned()
    } else {
        let guess = Url::parse(&format!("http://{typed}"));
        let local = guess.is_ok_and(|u| {
            let host = u.host_str().unwrap_or_default().to_owned();
            is_loopback(&u) || class_of_literal(&host) == Some(Class::Internal)
        });
        format!("{}://{typed}", if local { "http" } else { "https" })
    };
    let mut url = Url::parse(&with_scheme).map_err(|_| Failure::from(Code::InvalidAddress))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(Code::InvalidAddress.into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Code::SecretInAddress.into());
    }
    url.set_fragment(None);
    Ok(url)
}

fn class_of_literal(host: &str) -> Option<Class> {
    bare(host).parse().ok().map(class)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_of_addresses() {
        use Class::*;
        for (text, expected) in [
            ("8.8.8.8", Public),
            ("2001:4860:4860::8888", Public),
            ("127.0.0.1", Internal),
            ("10.1.2.3", Internal),
            ("172.31.0.1", Internal),
            ("172.32.0.1", Public),
            ("192.168.1.1", Internal),
            ("100.64.0.1", Internal),
            ("fd12::1", Internal),
            ("::1", Internal),
            ("169.254.169.254", Forbidden),
            ("100.100.100.200", Forbidden),
            ("168.63.129.16", Forbidden),
            ("168.63.129.17", Public),
            ("0.0.0.0", Forbidden),
            ("255.255.255.255", Forbidden),
            ("fe80::1", Forbidden),
            ("fec0::1", Internal),
            ("fd00:ec2::254", Forbidden),
            ("::ffff:169.254.169.254", Forbidden),
            ("::ffff:10.0.0.1", Internal),
            ("64:ff9b::a9fe:a9fe", Forbidden),
            ("2002:a9fe:a9fe::1", Forbidden),
            ("2001:0:a9fe:a9fe::1", Forbidden),
        ] {
            assert_eq!(class(text.parse().unwrap()), expected, "{text}");
        }
    }

    fn at(ip: &str) -> Vec<SocketAddr> {
        vec![SocketAddr::new(ip.parse().unwrap(), 0)]
    }

    #[test]
    fn only_the_host_the_operator_gave_may_be_internal() {
        let typed = |a: &str, confirmed| Perimeter::new(&parse_address(a).unwrap(), confirmed);
        let public = typed("catalogue.example.org", false);
        assert!(public.admit("catalogue.example.org", at("8.8.8.8")).is_ok());
        let refused = public.admit("catalogue.example.org", at("10.0.0.5"));
        assert_eq!(refused.unwrap_err().code, Code::InternalAddress);
        let mut mixed = at("8.8.8.8");
        mixed.extend(at("10.0.0.5"));
        assert!(public.admit("catalogue.example.org", mixed).is_err());

        let intranet = typed("catalogue.example.org", true);
        assert!(
            intranet
                .admit("catalogue.example.org", at("10.0.0.5"))
                .is_ok()
        );
        assert!(intranet.admit("other.example.org", at("10.0.0.6")).is_err());
        assert!(intranet.admit("printer", at("10.0.0.6")).is_err());
        let refused = intranet.admit("catalogue.example.org", at("169.254.169.254"));
        assert_eq!(refused.unwrap_err().code, Code::ForbiddenAddress);

        let literal = typed("192.168.1.20:8080", false);
        for (url, ok) in [
            ("http://192.168.1.20:9200/", true),
            ("http://192.168.1.21/", false),
            ("http://169.254.169.254/latest", false),
            ("http://[::ffff:169.254.169.254]/", false),
            ("http://metadata.google.internal/", false),
            ("file:///etc/passwd", false),
            // The browser's odd ways of writing 127.0.0.1.
            ("http://2130706433/", false),
            ("http://0x7f.1/", false),
        ] {
            let got = literal.check_url(&Url::parse(url).unwrap());
            assert_eq!(got.is_ok(), ok, "{url}");
        }
    }

    #[test]
    fn addresses_as_people_type_them() {
        for (typed, expected) in [
            (
                "catalogue.example.org/koha",
                "https://catalogue.example.org/koha",
            ),
            (" http://a.example/x?y=1#z ", "http://a.example/x?y=1"),
            ("localhost:9200", "http://localhost:9200/"),
            ("192.168.0.4", "http://192.168.0.4/"),
        ] {
            assert_eq!(parse_address(typed).unwrap().as_str(), expected);
        }
        for (typed, code) in [
            ("", Code::InvalidAddress),
            ("ftp://a.example", Code::InvalidAddress),
            ("https://admin:pw@a.example", Code::SecretInAddress),
        ] {
            assert_eq!(parse_address(typed).unwrap_err().code, code, "{typed}");
        }
    }
}
