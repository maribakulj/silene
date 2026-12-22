//! The browsers that keep their access to a server. Whoever runs the catalogue
//! there cannot make a code: it takes the account of Silene, or root. On a
//! personal computer the icon is enough, and no browser keeps anything.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use axum::http::{HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use silene_server::admin::Browser;

use crate::access::{cookies, hashed, secret};
use crate::config::write_whole;

/// In the data folder, and in no backup.
pub const FILE: &str = "browsers.json";
/// In seconds, since the last use.
const LIFE: i64 = 90 * 24 * 60 * 60;
/// The browser counts its own ninety days: it is told again when it comes back
/// after this long, and the last use is written down.
const RENEWED_AFTER: i64 = 60 * 60;
/// The one that came back the longest ago is dropped first.
const MOST_KEPT: usize = 32;
const LONGEST_NAME: usize = 60;

#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    id: String,
    /// Given by the person, to know it again. May be empty.
    name: String,
    /// Of its secret, which only the browser holds.
    hash: String,
    used: i64,
}

pub struct Browsers {
    file: PathBuf,
    cookie: String,
    kept: Mutex<Vec<Kept>>,
}

/// What a browser is told when its access lasts.
pub enum Answer {
    Closed,
    Open,
    /// With its cookie for ninety more days.
    Renewed(HeaderValue),
}

impl Browsers {
    /// `port` names the cookie, as for `Access`.
    pub fn new(port: u16, data: &Path) -> Self {
        let file = data.join(FILE);
        let kept = fs::read(&file).ok().map(|text| {
            serde_json::from_slice(&text).unwrap_or_else(|error| {
                tracing::error!(%error, "no browser keeps its access");
                Vec::new()
            })
        });
        Self {
            file,
            cookie: format!("silene_{port}_kept"),
            kept: Mutex::new(kept.unwrap_or_default()),
        }
    }

    /// Lets one more browser come back, and returns its cookie.
    pub fn keep(&self, name: &str, secure: bool, now: i64) -> Result<String> {
        let token = secret()?;
        let new = Kept {
            id: secret()?.chars().take(16).collect(),
            name: name.trim().chars().take(LONGEST_NAME).collect(),
            hash: hashed(&token),
            used: now,
        };
        self.change(|kept| {
            kept.retain(|one| lasts(one, now));
            if kept.len() >= MOST_KEPT {
                kept.sort_by_key(|one| one.used);
                kept.remove(0);
            }
            kept.push(new);
        })?;
        Ok(self.cookie(&token, secure))
    }

    pub fn admits(&self, headers: &HeaderMap, secure: bool, now: i64) -> Answer {
        let Some((token, used)) = cookies(headers, &self.cookie).find_map(|token| {
            let hash = hashed(token);
            let kept = self.lock();
            let known = kept
                .iter()
                .find(|one| one.hash == hash && lasts(one, now))?;
            Some((token, known.used))
        }) else {
            return Answer::Closed;
        };
        if (0..RENEWED_AFTER).contains(&(now - used)) {
            return Answer::Open;
        }
        let hash = hashed(token);
        let written = self.change(|kept| {
            kept.retain(|one| lasts(one, now));
            for one in kept.iter_mut().filter(|one| one.hash == hash) {
                one.used = now;
            }
        });
        if let Err(error) = written {
            tracing::error!("the last use of a browser is not written: {error:#}");
        }
        HeaderValue::from_str(&self.cookie(token, secure)).map_or(Answer::Open, Answer::Renewed)
    }

    /// The last used first.
    pub fn list(&self, headers: &HeaderMap, now: i64) -> Vec<Browser> {
        let here: Vec<String> = cookies(headers, &self.cookie).map(hashed).collect();
        let mut kept = self.lock().clone();
        kept.retain(|one| lasts(one, now));
        kept.sort_by_key(|one| std::cmp::Reverse(one.used));
        kept.into_iter()
            .map(|one| Browser {
                here: here.contains(&one.hash),
                id: one.id,
                name: one.name,
                used: one.used,
            })
            .collect()
    }

    /// One of them, or all.
    pub fn forget(&self, id: Option<&str>) -> Result<()> {
        self.change(|kept| kept.retain(|one| id.is_some_and(|id| one.id != id)))
    }

    fn cookie(&self, token: &str, secure: bool) -> String {
        let secure = if secure { "; Secure" } else { "" };
        format!(
            "{}={token}; Path=/; Max-Age={LIFE}; HttpOnly; SameSite=Strict{secure}",
            self.cookie
        )
    }

    /// In memory whatever the disk answers: what is taken away stays so.
    fn change(&self, change: impl FnOnce(&mut Vec<Kept>)) -> Result<()> {
        let mut kept = self.lock();
        change(&mut kept);
        write_whole(&self.file, &serde_json::to_vec(&*kept)?)
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn lasts(one: &Kept, now: i64) -> bool {
    now - one.used < LIFE
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::header;

    fn with(cookie: &str) -> HeaderMap {
        let pair = cookie.split(';').next().unwrap();
        HeaderMap::from_iter([(header::COOKIE, pair.parse().unwrap())])
    }

    #[test]
    fn a_browser_comes_back_after_a_restart_and_for_ninety_days_more_each_time() {
        let data = tempfile::tempdir().unwrap();
        let cookie = Browsers::new(80, data.path())
            .keep(" Reception ", true, 0)
            .unwrap();
        assert!(cookie.ends_with("; HttpOnly; SameSite=Strict; Secure"));
        let written = fs::read_to_string(data.path().join(FILE)).unwrap();
        let token = cookie.split(['=', ';']).nth(1).unwrap();
        assert!(!written.contains(token));

        let browsers = Browsers::new(80, data.path());
        let known = with(&cookie);
        assert!(matches!(browsers.admits(&known, true, 60), Answer::Open));
        let late = LIFE - 1;
        assert!(matches!(
            browsers.admits(&known, true, late),
            Answer::Renewed(again) if again == cookie
        ));
        let browsers = Browsers::new(80, data.path());
        let shown = browsers.list(&known, late);
        assert_eq!((shown[0].name.as_str(), shown[0].used), ("Reception", late));
        assert!(shown[0].here && !browsers.list(&HeaderMap::new(), late)[0].here);
        assert!(matches!(
            browsers.admits(&known, true, late + LIFE),
            Answer::Closed
        ));
        assert!(browsers.list(&known, late + LIFE).is_empty());
    }

    #[test]
    fn what_is_taken_away_does_not_come_back() {
        let data = tempfile::tempdir().unwrap();
        let browsers = Browsers::new(80, data.path());
        let [one, two] = ["one", "two"].map(|name| with(&browsers.keep(name, false, 0).unwrap()));
        let listed = browsers.list(&one, 0);
        let first = listed.iter().find(|browser| browser.here).unwrap();
        browsers.forget(Some(&first.id)).unwrap();
        let open = |browsers: &Browsers, headers| {
            !matches!(browsers.admits(headers, false, 1), Answer::Closed)
        };
        let after = Browsers::new(80, data.path());
        assert!(!open(&browsers, &one) && !open(&after, &one));
        assert!(open(&browsers, &two) && open(&after, &two));
        browsers.forget(None).unwrap();
        assert!(!open(&browsers, &two) && !open(&Browsers::new(80, data.path()), &two));
        assert!(!open(&browsers, &with("silene_80_kept=")));
    }

    #[test]
    fn the_list_is_bounded() {
        let data = tempfile::tempdir().unwrap();
        let browsers = Browsers::new(80, data.path());
        for now in 0..40 {
            browsers.keep(&"é".repeat(500), false, now).unwrap();
        }
        let listed = browsers.list(&HeaderMap::new(), 40);
        assert_eq!((listed.len(), listed[MOST_KEPT - 1].used), (MOST_KEPT, 8));
        assert_eq!(listed[0].name.chars().count(), LONGEST_NAME);
    }
}
