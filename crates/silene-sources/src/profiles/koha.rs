//! Koha: which versions may be read.
//!
//! Before 25.11.05, Koha's OAI-PMH server gives the records its public
//! catalogue hides (Koha bug 37713), and nothing in them says so. Its SRU
//! server does it in every version (bug 42952): Silene never uses it.

use crate::config::under;
use crate::failure::{Code, Failure};
use crate::http::Client;
use std::collections::BTreeSet;
use url::Url;

/// 25.11.05, as (25, 11, 5).
pub type Version = (u32, u32, u32);

/// The version, from the names of the style sheets and scripts of a public
/// page: "_25.1105000.css". All must agree, and two at least must say it.
pub fn version(page: &str) -> Option<Version> {
    let mut names = 0;
    let mut found = BTreeSet::new();
    for (at, _) in page.match_indices('_') {
        let rest = &page[at + 1..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let Some(number) = rest[..end].strip_suffix('.') else {
            continue;
        };
        if !(rest[end..].starts_with("css") || rest[end..].starts_with("js")) {
            continue;
        }
        let Some((major, minor)) = number.split_once('.') else {
            continue;
        };
        if major.len() != 2 || minor.len() != 7 {
            continue;
        }
        let read = |s: &str| s.parse::<u32>().ok();
        let parts = (read(major), read(&minor[..2]), read(&minor[2..4]));
        if let (Some(a), Some(b), Some(c)) = parts {
            names += 1;
            found.insert((a, b, c));
        }
    }
    let one = found.pop_first()?;
    (names >= 2 && found.is_empty()).then_some(one)
}

/// Whether its OAI-PMH server hides what the catalogue hides.
pub fn is_safe(version: Version) -> bool {
    let (major, minor, _) = version;
    match (major, minor) {
        (25, 11) => version >= (25, 11, 5),
        // 25.12 is the development of 26.05: some of its builds are older
        // than the correction.
        _ => version >= (26, 5, 0),
    }
}

/// Whether the public page of a record is there. For one it hides, Koha leads
/// to an error page.
pub fn is_shown(client: &Client, site: &Url, id: &str) -> Result<bool, Failure> {
    let number = id.rsplit(':').next().unwrap_or(id);
    let path = format!("cgi-bin/koha/opac-detail.pl?biblionumber={number}");
    let page = client.ask(&under(site, &path))?;
    if page.status == 404 || page.status == 410 {
        return Ok(false);
    }
    let page = page.ok()?;
    if page.is_bot_wall() {
        return Err(Code::BotProtection.into());
    }
    Ok(page.url.path().ends_with("opac-detail.pl"))
}

/// Refuses a Koha that would give hidden records, or does not say which it is.
pub fn check(client: &Client, site: &Url) -> Result<(), Failure> {
    let page = client.get(&under(site, "cgi-bin/koha/opac-main.pl"))?;
    if page.is_bot_wall() {
        return Err(Code::BotProtection.into());
    }
    match version(&page.text()) {
        Some(v) if is_safe(v) => Ok(()),
        Some((a, b, c)) => Err(Failure::new(
            Code::UnsafeVersion,
            format!("Koha {a}.{b:02}.{c:02}"),
        )),
        None => Err(Failure::new(Code::UnsafeVersion, "Koha, version unknown")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_in_the_names_of_the_assets() {
        let page = |a: &str, b: &str| {
            format!(
                "<link href=\"/css/opac_{a}.css\"/><script src=\"/js/x_1.2.js\"></script><script src=\"/lib/jquery_{b}.js\">"
            )
        };
        assert_eq!(
            version(&page("25.1105000", "25.1105000")),
            Some((25, 11, 5))
        );
        assert_eq!(version(&page("25.1105000", "25.0500000")), None);
        assert_eq!(version("opac_25.1105000.css"), None);
        assert_eq!(version("<html>Koha 25.11.05</html>"), None);
    }

    #[test]
    fn versions_that_serve_hidden_records_are_refused() {
        for safe in [
            (25, 11, 5),
            (25, 11, 11),
            (26, 5, 0),
            (26, 11, 0),
            (27, 5, 1),
        ] {
            assert!(is_safe(safe), "{safe:?}");
        }
        for unsafe_ in [
            (25, 11, 4),
            (25, 12, 0),
            (25, 5, 9),
            (24, 11, 12),
            (25, 10, 0),
        ] {
            assert!(!is_safe(unsafe_), "{unsafe_:?}");
        }
    }
}
