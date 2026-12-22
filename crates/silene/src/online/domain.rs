//! Where a name leads, before anyone is asked for anything.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

use axum::{Router, routing::get};
use silene_server::admin::{DomainReport, Finding};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use url::Host;

use super::{Front, finding, listen, lock};
use crate::access::secret;
use crate::say;

const PATIENCE: Duration = Duration::from_secs(5);
/// Names that exist only inside a building.
const INSIDE: [&str; 8] = [
    "local",
    "localhost",
    "lan",
    "home",
    "internal",
    "intranet",
    "corp",
    "arpa",
];

fn ask_it() -> String {
    say!(
        "Envoyez la demande préparée par Silene à votre service informatique.",
        "Send the request prepared by Silene to your IT department."
    )
}

fn is_written_well(name: &str) -> bool {
    name.len() <= 253
        && name.contains('.')
        && name.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

/// `https://Catalogue.Musée.example/` is `catalogue.xn--muse-dpa.example`.
pub fn normal(name: &str) -> Result<String, Finding> {
    let name = name.trim();
    let name = name.split_once("://").map_or(name, |(_, rest)| rest);
    let name = name.split(['/', '?', '#']).next().unwrap_or_default();
    match Host::parse(name.trim_end_matches('.')) {
        Ok(Host::Domain(name)) if is_written_well(&name) => {
            let last = name.rsplit('.').next().unwrap_or_default();
            if INSIDE.contains(&last) {
                return Err(finding(
                    "name_inside_only",
                    true,
                    say!(
                        "Le nom {name} n'existe que dans votre réseau.",
                        "The name {name} exists only in your network."
                    ),
                    say!(
                        "Pour Internet, demandez à votre service informatique un nom comme catalogue.votre-etablissement.fr.",
                        "For the Internet, ask your IT department for a name such as catalogue.your-institution.org."
                    ),
                ));
            }
            Ok(name)
        }
        _ => Err(finding(
            "not_a_name",
            true,
            say!(
                "« {name} » n'est pas un nom de domaine.",
                "\"{name}\" is not a domain name."
            ),
            say!(
                "Écrivez un nom comme catalogue.votre-etablissement.fr, sans espace ni port.",
                "Write a name such as catalogue.your-institution.org, without spaces or port."
            ),
        )),
    }
}

/// Not reachable from the Internet.
fn is_inside(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
        }
    }
}

/// Any address this computer can listen on is one of its own.
fn is_ours(address: IpAddr) -> bool {
    !address.is_unspecified() && UdpSocket::bind((address, 0)).is_ok()
}

fn list(addresses: &[IpAddr]) -> String {
    let words: Vec<String> = addresses.iter().map(ToString::to_string).collect();
    words.join(", ")
}

pub async fn check(front: &Front, name: &str) -> DomainReport {
    let mut report = DomainReport::default();
    report.domain = match normal(name) {
        Ok(domain) => domain,
        Err(problem) => {
            report.domain = name.trim().to_owned();
            report.findings.push(problem);
            return report;
        }
    };
    let ports = &front.settings;
    // Told after what the name lacks: that is what takes days to change.
    let mut taken = Vec::new();
    if let Err(error) = front.open_plain() {
        taken.push(cannot_listen(ports.http_port, &error));
    }
    let port_80_is_ours = taken.is_empty();
    // Free, or already ours.
    let secure = lock(&front.doors)
        .secure
        .is_none()
        .then(|| listen(ports.https_port));
    let secure = match secure {
        Some(Err(error)) => {
            taken.push(cannot_listen(ports.https_port, &error));
            None
        }
        Some(Ok(listener)) => Some(listener),
        None => None,
    };
    let addresses = tokio::net::lookup_host((report.domain.as_str(), 0)).await;
    let addresses: BTreeSet<IpAddr> = addresses
        .into_iter()
        .flatten()
        .map(|address| address.ip().to_canonical())
        .collect();
    report.addresses = addresses.into_iter().collect();
    let domain = &report.domain;
    if report.addresses.is_empty() {
        report.findings.push(finding(
            "name_unknown",
            true,
            say!(
                "Le nom {domain} ne mène nulle part.",
                "The name {domain} leads nowhere."
            ),
            say!(
                "Vérifiez qu'il est bien écrit. S'il est nouveau, attendez une heure. Sinon, envoyez la demande préparée par Silene à votre service informatique.",
                "Check the spelling. If it is new, wait an hour. Otherwise, send the request prepared by Silene to your IT department."
            ),
        ));
        report.findings.extend(taken);
        return report;
    }
    if ports.is_public_authority() && report.addresses.iter().all(|ip| is_inside(*ip)) {
        let found = list(&report.addresses);
        report.findings.push(finding(
            "address_inside_only",
            true,
            say!(
                "Le nom {domain} mène à une adresse de votre réseau ({found}), qu'on n'atteint pas depuis Internet.",
                "The name {domain} leads to an address of your network ({found}), out of reach from the Internet."
            ),
            ask_it(),
        ));
    }
    // Whoever else holds port 80 would answer in our place.
    if report.findings.is_empty() && port_80_is_ours {
        let found = try_ports(front, &report, secure).await;
        report.findings.extend(found);
    }
    report.findings.extend(taken);
    report
}

pub fn cannot_listen(port: u16, error: &anyhow::Error) -> Finding {
    let kind = error.root_cause().downcast_ref::<std::io::Error>();
    match kind.map(std::io::Error::kind) {
        Some(ErrorKind::PermissionDenied) => finding(
            &format!("port_{port}_refused"),
            true,
            say!(
                "Cet ordinateur ne laisse pas Silene utiliser le port {port}.",
                "This computer does not let Silene use port {port}."
            ),
            say!(
                "Installez Silene comme un service, avec le paquet de votre système.",
                "Install Silene as a service, with the package for your system."
            ),
        ),
        _ => finding(
            &format!("port_{port}_busy"),
            true,
            say!(
                "Un autre programme utilise déjà le port {port} de cet ordinateur : {error:#}.",
                "Another program already uses port {port} of this computer: {error:#}."
            ),
            say!(
                "C'est souvent un serveur web : arrêtez-le, ou faites-lui transmettre l'adresse à Silene.",
                "It is often a web server: stop it, or have it pass the address on to Silene."
            ),
        ),
    }
}

/// What an address answered on a port.
#[derive(Clone, Copy, PartialEq)]
enum Heard {
    Us,
    SomeoneElse,
    Nobody,
}

/// Asks for a page that only this Silene knows, by the public name. A network
/// may keep its own computers from coming back in that way: silence is not a
/// proof, unless the address is one of ours.
async fn try_ports(
    front: &Front,
    report: &DomainReport,
    secure: Option<TcpListener>,
) -> Vec<Finding> {
    let (Ok(token), Ok(word)) = (secret(), secret()) else {
        return Vec::new();
    };
    let ports = &front.settings;
    lock(&front.answers).insert(token.clone(), word.clone());
    let close = CancellationToken::new();
    let _until_the_end = close.clone().drop_guard();
    // Before there is a certificate, port 443 answers without one.
    let tries_443 = secure.is_some();
    if let Some(listener) = secure {
        let word: Arc<str> = word.as_str().into();
        let page = Router::new().route(
            &format!("/.well-known/silene/{token}"),
            get(move || async move { word.to_string() }),
        );
        tokio::spawn(async move { silene_server::serve(listener, page, close.cancelled()).await });
    }
    let mut findings = Vec::new();
    let (mut elsewhere, mut silent) = (Vec::new(), Vec::new());
    for address in &report.addresses {
        let on_80 = ask(&report.domain, *address, ports.http_port, &token, &word).await;
        let on_443 = if tries_443 {
            ask(&report.domain, *address, ports.https_port, &token, &word).await
        } else {
            on_80
        };
        match (on_80, on_443) {
            (Heard::Us, Heard::Us) => {}
            (Heard::SomeoneElse, _) | (_, Heard::SomeoneElse) => elsewhere.push(*address),
            (Heard::Nobody, Heard::Nobody) if !is_ours(*address) => silent.push(*address),
            (Heard::Us, Heard::Nobody) => findings.push(closed(ports.https_port, *address)),
            (Heard::Nobody, _) => findings.push(closed(ports.http_port, *address)),
        }
    }
    lock(&front.answers).remove(&token);
    let domain = &report.domain;
    if !elsewhere.is_empty() {
        let found = list(&elsewhere);
        findings.push(finding(
            "name_elsewhere",
            true,
            say!(
                "Le nom {domain} mène à un autre ordinateur que celui-ci ({found}).",
                "The name {domain} leads to another computer than this one ({found})."
            ),
            ask_it(),
        ));
    }
    if !silent.is_empty() {
        let found = list(&silent);
        findings.push(finding(
            "not_reached_from_here",
            false,
            say!(
                "Silene n'a pas pu se joindre lui-même par {domain} ({found}). C'est normal dans certains réseaux ; sinon, c'est que les ports 80 et 443 n'y sont pas ouverts.",
                "Silene could not reach itself through {domain} ({found}). This is normal in some networks; otherwise, ports 80 and 443 are not open there."
            ),
            say!(
                "Vous pouvez essayer : l'autorité dira ce qu'elle voit depuis Internet. En cas d'échec, envoyez la demande préparée par Silene à votre service informatique.",
                "You can try: the authority will say what it sees from the Internet. If it fails, send the request prepared by Silene to your IT department."
            ),
        ));
    }
    findings
}

fn closed(port: u16, address: IpAddr) -> Finding {
    finding(
        &format!("port_{port}_closed"),
        true,
        say!(
            "Le port {port} est fermé à l'adresse {address}.",
            "Port {port} is closed at address {address}."
        ),
        say!(
            "Un pare-feu l'arrête sans doute. Silene n'y touche jamais : envoyez la demande préparée par Silene à votre service informatique.",
            "A firewall probably stops it. Silene never touches it: send the request prepared by Silene to your IT department."
        ),
    )
}

async fn ask(domain: &str, address: IpAddr, port: u16, token: &str, word: &str) -> Heard {
    let client = reqwest::Client::builder()
        .no_proxy()
        .tls_certs_only([])
        .redirect(reqwest::redirect::Policy::none())
        .resolve(domain, SocketAddr::new(address, port))
        .timeout(PATIENCE)
        .build();
    let Ok(client) = client else {
        return Heard::Nobody;
    };
    let asked = client
        .get(format!("http://{domain}:{port}/.well-known/silene/{token}"))
        .send()
        .await;
    match asked {
        // Another program would not know what to say.
        Ok(answer) if answer.content_length() == Some(word.len() as u64) => {
            match answer.text().await {
                Ok(text) if text == word => Heard::Us,
                _ => Heard::SomeoneElse,
            }
        }
        // Rather a proxy of this network, which found nobody or lets nobody out.
        Ok(answer)
            if answer.status().is_server_error()
                || matches!(answer.status().as_u16(), 403 | 407) =>
        {
            Heard::Nobody
        }
        Ok(_) => Heard::SomeoneElse,
        Err(_) => Heard::Nobody,
    }
}

/// To send to whoever runs the network.
pub fn letter(domain: &str, authority: &str) -> String {
    let domain = normal(domain).unwrap_or_else(|_| domain.trim().to_owned());
    let machine = crate::host::name_of_computer().unwrap_or_else(|| "?".to_owned());
    let address = crate::host::address_on_network()
        .map_or_else(|| "?".to_owned(), |address| address.to_string());
    let authority = reqwest::Url::parse(authority)
        .ok()
        .and_then(|url| url.host_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| authority.to_owned());
    say!(
        "Objet : rendre notre catalogue accessible sur Internet

Bonjour,

Nous publions notre catalogue avec Silene, un logiciel libre installé sur
l'ordinateur « {machine} » (adresse {address} dans notre réseau). Pour que le
public puisse le consulter à l'adresse https://{domain}, il faudrait :

1. que le nom {domain} mène à notre adresse publique
   (enregistrement DNS de type A, et AAAA si nous avons une adresse IPv6) ;
2. que les ports TCP 80 et 443, reçus depuis Internet à cette adresse,
   soient transmis à {address} ;
3. que cet ordinateur puisse joindre {authority} (port TCP 443),
   qui délivre et renouvelle le certificat HTTPS ;
4. que l'adresse {address} soit fixe.

Le port 80 sert à deux choses : prouver à cette autorité que le nom est à
nous, tous les deux mois environ, et renvoyer les visiteurs vers HTTPS.
Silene n'a besoin d'aucun autre port ouvert et ne modifie ni le réseau, ni le
pare-feu. Il ne donne accès qu'aux notices approuvées pour la publication ;
son administration est protégée par un code à usage unique.

Si un serveur mandataire HTTPS existe déjà, il peut transmettre {domain} à
Silene : les ports 80 et 443 de cet ordinateur sont alors inutiles. Un
certificat de l'établissement convient aussi.

Pour vérifier ensuite, sur cet ordinateur : silene online {domain} --check

Merci d'avance.
",
        "Subject: making our catalogue available on the Internet

Hello,

We publish our catalogue with Silene, free software installed on the computer
\"{machine}\" (address {address} in our network). For the public to read it at
https://{domain}, we would need:

1. the name {domain} to lead to our public address
   (DNS record of type A, and AAAA if we have an IPv6 address);
2. TCP ports 80 and 443, received from the Internet at that address, to be
   forwarded to {address};
3. this computer to be able to reach {authority} (TCP port 443), which issues
   and renews the HTTPS certificate;
4. the address {address} to be fixed.

Port 80 has two uses: proving to that authority that the name is ours, about
every two months, and sending visitors to HTTPS. Silene needs no other open
port, and changes neither the network nor the firewall. It only gives access
to the records approved for publication; its administration is protected by a
one-time code.

If an HTTPS reverse proxy already exists, it can pass {domain} on to Silene:
ports 80 and 443 of this computer are then not needed. A certificate of the
institution also works.

To check afterwards, on this computer: silene online {domain} --check

Thank you.
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_read_as_people_write_it() {
        for (written, name) in [
            ("catalogue.example.org", "catalogue.example.org"),
            (
                " https://Catalogue.Example.org/admin ",
                "catalogue.example.org",
            ),
            ("catalogue.example.org.", "catalogue.example.org"),
            ("musée.example.fr", "xn--muse-dpa.example.fr"),
        ] {
            assert_eq!(normal(written).unwrap(), name);
        }
        for (written, code) in [
            ("", "not_a_name"),
            ("musee", "not_a_name"),
            ("192.0.2.1", "not_a_name"),
            ("[::1]", "not_a_name"),
            ("example.org:8080", "not_a_name"),
            ("*.example.org", "not_a_name"),
            ("two words.org", "not_a_name"),
            ("server.local", "name_inside_only"),
        ] {
            assert_eq!(normal(written).unwrap_err().code, code, "{written}");
        }
    }

    #[test]
    fn an_address_of_a_building_is_known_as_such() {
        for inside in [
            "10.1.2.3",
            "192.168.1.1",
            "127.0.0.1",
            "100.64.0.1",
            "fd00::1",
        ] {
            assert!(is_inside(inside.parse().unwrap()), "{inside}");
        }
        for outside in ["193.51.208.1", "2001:660::1", "100.128.0.1"] {
            assert!(!is_inside(outside.parse().unwrap()), "{outside}");
        }
    }

    #[test]
    fn the_letter_names_what_to_open() {
        let letter = letter("Catalogue.Example.org", "https://acme.example/directory");
        for word in ["catalogue.example.org", "80", "443", "acme.example"] {
            assert!(letter.contains(word), "{word}");
        }
    }
}
