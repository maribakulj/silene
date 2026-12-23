//! Who may open the private pages: whoever holds a one-time code, which the
//! program hands to the person who started it, and which a browser exchanges
//! for a session cookie.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use axum::http::{HeaderMap, header};
use sha2::{Digest, Sha256};

const CODE_LIFE: Duration = Duration::from_secs(30 * 60);
const SESSION_LIFE: Duration = Duration::from_secs(12 * 60 * 60);
/// Older ones are dropped first.
const MOST_KEPT: usize = 32;
/// Crockford's base 32: no I, L, O or U, which are misread.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LETTERS: usize = 20;

/// Only fingerprints are kept, and compared: neither the memory nor the time a
/// comparison takes gives a secret away.
type Fingerprint = [u8; 32];

/// In the data folder once someone has come in.
pub const MARK: &str = "entered";

pub struct Access {
    cookie: String,
    mark: PathBuf,
    codes: Mutex<Vec<(Fingerprint, Instant)>>,
    /// The codes that only serve the account of Silene.
    ours: Mutex<Vec<(Fingerprint, Instant)>>,
    sessions: Mutex<Vec<(Fingerprint, Instant)>>,
}

impl Access {
    /// `port` names the cookie, because a browser shares cookies between all
    /// the ports of an address.
    pub fn new(port: u16, data: &Path) -> Self {
        Self {
            mark: data.join(MARK),
            ours: Mutex::default(),
            cookie: format!("silene_{port}"),
            codes: Mutex::default(),
            sessions: Mutex::default(),
        }
    }

    /// A new one-time code, such as `7K2QX-9MZ4T-B0WHD-R6E1V`.
    pub fn new_code(&self) -> Result<String> {
        let code = code()?;
        remember(&self.codes, &normalise(&code), CODE_LIFE);
        Ok(code)
    }

    /// One for a browser of this account, given where others can read it.
    pub fn new_code_for_us(&self) -> Result<String> {
        let code = code()?;
        remember(&self.ours, &normalise(&code), CODE_LIFE);
        remember(&self.codes, &normalise(&code), CODE_LIFE);
        Ok(code)
    }

    /// Someone has already come in: whoever needs a code can ask for it.
    pub fn is_known(&self) -> bool {
        self.mark.exists()
    }

    /// Spends a code and returns the cookie that opens the private pages.
    /// `is_ours` says whether the account of Silene gives it. With `secure`, the browser never sends it without encryption.
    ///
    /// `Lax` and not `Strict`: the way in at the public address starts from a
    /// page at another one, and the browser would hold the cookie back on the
    /// redirect. No GET changes anything, and no other site can send a POST.
    pub fn exchange(
        &self,
        code: &str,
        is_ours: impl FnOnce() -> bool,
        secure: bool,
    ) -> Option<String> {
        let wanted = fingerprint(&normalise(code));
        let for_us = lock(&self.ours).iter().any(|(known, _)| *known == wanted);
        // Refused, it is not spent: it still waits for its browser.
        if for_us && !is_ours() {
            return None;
        }
        let now = Instant::now();
        let mut codes = lock(&self.codes);
        let position = codes
            .iter()
            .position(|(known, end)| *known == wanted && *end > now)?;
        codes.remove(position);
        drop(codes);
        if !self.is_known() {
            std::fs::write(&self.mark, "").ok();
        }
        let session = secret().ok()?;
        remember(&self.sessions, &session, SESSION_LIFE);
        let secure = if secure { "; Secure" } else { "" };
        Some(format!(
            "{}={session}; Path=/; HttpOnly; SameSite=Lax{secure}",
            self.cookie
        ))
    }

    /// The code still waits for whoever it was given to.
    pub fn is_unspent(&self, code: &str) -> bool {
        let wanted = fingerprint(&normalise(code));
        lock(&self.codes).iter().any(|(known, _)| *known == wanted)
    }

    pub fn is_open(&self, headers: &HeaderMap) -> bool {
        let now = Instant::now();
        let sessions = lock(&self.sessions);
        cookies(headers, &self.cookie).any(|value| {
            let given = fingerprint(value);
            sessions
                .iter()
                .any(|(known, end)| *known == given && *end > now)
        })
    }

    /// Closes the session of this browser.
    pub fn close(&self, headers: &HeaderMap) {
        for value in cookies(headers, &self.cookie) {
            let given = fingerprint(value);
            lock(&self.sessions).retain(|(known, _)| *known != given);
        }
    }

    /// Nor does a code given before open anything.
    pub fn close_all(&self) {
        lock(&self.codes).clear();
        lock(&self.sessions).clear();
    }
}

/// The values of the cookies of this name.
pub fn cookies<'a>(headers: &'a HeaderMap, name: &'a str) -> impl Iterator<Item = &'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(move |(known, _)| *known == name)
        .map(|(_, value)| value)
}

fn code() -> Result<String> {
    let letters: Vec<char> = random::<CODE_LETTERS>()?
        .iter()
        .map(|byte| char::from(ALPHABET[usize::from(byte % 32)]))
        .collect();
    let groups = letters.chunks(5).map(|group| group.iter().collect());
    Ok(groups.collect::<Vec<String>>().join("-"))
}

/// 256 random bits, in hexadecimal.
pub fn secret() -> Result<String> {
    Ok(hex(&random::<32>()?))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What is written of a secret on the disk.
pub fn hashed(text: &str) -> String {
    hex(&fingerprint(text))
}

pub fn same_secret(one: &str, other: &str) -> bool {
    fingerprint(one) == fingerprint(other)
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| anyhow!("no random numbers: {error}"))?;
    Ok(bytes)
}

fn fingerprint(text: &str) -> Fingerprint {
    Sha256::digest(text.as_bytes()).into()
}

/// What a person types: any case, any separator, and the letters that look
/// like digits.
fn normalise(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .take(CODE_LETTERS + 1)
        .map(|letter| match letter.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            letter => letter,
        })
        .collect()
}

fn remember(list: &Mutex<Vec<(Fingerprint, Instant)>>, text: &str, life: Duration) {
    let now = Instant::now();
    let mut list = lock(list);
    list.retain(|(_, end)| *end > now);
    if list.len() == MOST_KEPT {
        list.remove(0);
    }
    list.push((fingerprint(text), now + life));
}

/// A list stays usable even if a thread died while holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_cookie(cookie: &str) -> HeaderMap {
        let pair = cookie.split(';').next().unwrap();
        HeaderMap::from_iter([(header::COOKIE, format!("a=b; {pair}").parse().unwrap())])
    }

    #[test]
    fn a_code_opens_once() {
        let access = Access::new(80, tempfile::tempdir().unwrap().path());
        let code = access.new_code().unwrap();
        assert!(access.is_unspent(&code));
        let cookie = access.exchange(&code, || true, false).unwrap();
        assert!(!access.is_unspent(&code));
        assert!(access.is_open(&with_cookie(&cookie)));
        assert!(access.exchange(&code, || true, false).is_none());
        assert!(cookie.contains("HttpOnly; SameSite=Lax"));
        assert!(!cookie.contains("Secure"));
    }

    #[test]
    fn a_code_can_be_typed_by_hand() {
        let access = Access::new(80, tempfile::tempdir().unwrap().path());
        let code = access.new_code().unwrap();
        let typed = code.to_lowercase().replace('-', " ").replace('0', "o");
        assert!(
            access
                .exchange(&typed, || true, true)
                .unwrap()
                .ends_with("; Secure")
        );
    }

    #[test]
    fn anything_else_stays_closed() {
        let access = Access::new(80, tempfile::tempdir().unwrap().path());
        access.new_code().unwrap();
        assert!(access.exchange("", || true, false).is_none());
        assert!(access.exchange(&"0".repeat(20), || true, false).is_none());
        assert!(!access.is_open(&HeaderMap::new()));
        assert!(!access.is_open(&with_cookie("silene_80=")));
        // The cookie of another port is not ours.
        let other = Access::new(81, tempfile::tempdir().unwrap().path());
        let cookie = other
            .exchange(&other.new_code().unwrap(), || true, false)
            .unwrap();
        assert!(!access.is_open(&with_cookie(&cookie)));
    }

    #[test]
    fn an_expired_code_is_refused_and_the_list_is_bounded() {
        let access = Access::new(80, tempfile::tempdir().unwrap().path());
        remember(&access.codes, "OLD", Duration::ZERO);
        assert!(access.exchange("OLD", || true, false).is_none());
        for _ in 0..100 {
            access.new_code().unwrap();
        }
        assert_eq!(lock(&access.codes).len(), MOST_KEPT);
    }

    #[test]
    fn nobody_comes_in_with_a_code_given_before_all_was_closed() {
        let access = Access::new(80, tempfile::tempdir().unwrap().path());
        let (code, ours) = (
            access.new_code().unwrap(),
            access.new_code_for_us().unwrap(),
        );
        access.close_all();
        assert!(access.exchange(&code, || true, false).is_none());
        assert!(access.exchange(&ours, || true, false).is_none());
    }

    #[test]
    fn a_code_read_on_a_command_line_does_not_serve_another_account() {
        let data = tempfile::tempdir().unwrap();
        let access = Access::new(80, data.path());
        let code = access.new_code_for_us().unwrap();
        assert!(access.exchange(&code, || false, false).is_none());
        assert!(!access.is_known() && access.is_unspent(&code));
        assert!(access.exchange(&code, || true, false).is_some());
        assert!(access.is_known());
        let typed = access.new_code().unwrap();
        assert!(access.exchange(&typed, || false, false).is_some());
    }
}
