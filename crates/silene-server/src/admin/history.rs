//! The settings as they were after each of the last changes: what each changed,
//! in words, and going back to one. Neither the passwords, the keys given to
//! programs nor the network are here: a key taken away does not come back. Nor
//! are the records hidden one by one: going back neither shows nor hides any.

use super::{
    restored::Before,
    state::{AdminState, Kept, SiteInfo},
    view::{Page, Posted, Trouble, go},
};
use axum::{Router, extract::Path, response::Response, routing::get};
use minijinja::{Value, context};
use serde::{Deserialize, Serialize};
use silene_policy::Field;
use silene_sources::{
    config::{Options, Source},
    sync::Request,
};
use std::{collections::BTreeMap, sync::PoisonError};

const HISTORY: &str = "history";
const SHOWN: usize = 20;
const RECENT: i64 = 48 * 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Version {
    at: i64,
    sources: BTreeMap<String, Kept>,
    site: SiteInfo,
}

/// One thing that is not the same in two versions.
struct Change<'a> {
    /// `None`: it is about the whole catalogue.
    source: Option<&'a Kept>,
    /// The end of the name of the text.
    what: &'static str,
    fields: Vec<&'a Field>,
}

fn differences<'a>(old: &'a Version, new: &'a Version) -> Vec<Change<'a>> {
    let mut out = Vec::new();
    let mut tell = |source, what, fields: Vec<&'a Field>| {
        out.push(Change {
            source,
            what,
            fields,
        });
    };
    for (key, kept) in &old.sources {
        if !new.sources.contains_key(key) {
            tell(Some(kept), "removed", Vec::new());
        }
    }
    for (key, kept) in &new.sources {
        let Some(before) = old.sources.get(key) else {
            tell(Some(kept), "added", Vec::new());
            continue;
        };
        let (a, b) = (&before.source, &kept.source);
        for (what, from, to) in [("fewer", a, b), ("more", b, a)] {
            let fields: Vec<_> = from.policy.fields.difference(&to.policy.fields).collect();
            if !fields.is_empty() {
                tell(Some(kept), what, fields);
            }
        }
        let rules = |p: &silene_policy::Policy| {
            let p = p.clone();
            (p.collections, p.exclusions, p.unknown_visibility_is_public)
        };
        let place = |k: &Kept| {
            let c = &k.source.connection;
            // Where a file sent is kept is ours to choose.
            let address = k.file.is_none().then(|| c.address.clone());
            (c.kind, address, k.file.clone(), k.account)
        };
        let people = |s: &Source| s.connection.options.parts.clone();
        let way = |s: &Source| Options {
            parts: BTreeMap::new(),
            ..s.connection.options.clone()
        };
        for (is_other, what) in [
            (rules(&a.policy) != rules(&b.policy), "rules"),
            (a.mapping != b.mapping, "columns"),
            (place(before) != place(kept), "place"),
            (way(a) != way(b), "way"),
            (people(a) != people(b), "people"),
            (a.schedule != b.schedule, "schedule"),
            (a.name != b.name, "name"),
            (a.domain != b.domain, "trade"),
        ] {
            if is_other {
                tell(Some(kept), what, Vec::new());
            }
        }
    }
    let (a, b) = (&old.site, &new.site);
    for (is_other, what) in [
        (a.name != b.name, "site"),
        (a.contact != b.contact, "contact"),
        (a.search_page != b.search_page, "search_page"),
        (
            (a.keys_only, a.per_minute) != (b.keys_only, b.per_minute),
            "access",
        ),
        (a.without != b.without, "forms"),
    ] {
        if is_other {
            tell(None, what, Vec::new());
        }
    }
    out
}

/// What going back would do, before it is done.
struct Return {
    next: Version,
    /// Their file went with them.
    lost: Vec<Kept>,
    /// They came after.
    newer: Vec<Kept>,
}

impl Return {
    fn to(then: Version, now: &Version) -> Self {
        let mut next = Version {
            at: now.at,
            sources: now.sources.clone(),
            site: then.site,
        };
        let is_newer = |(key, _): &(&String, &Kept)| !then.sources.contains_key(*key);
        let newer = now.sources.iter().filter(is_newer);
        let newer = newer.map(|(_, kept)| kept.clone()).collect();
        let mut lost = Vec::new();
        for (key, mut kept) in then.sources {
            match now.sources.get(&key) {
                Some(current) if kept.file != current.file => {
                    // Other columns, another form: only the choices still hold.
                    let source = std::mem::replace(&mut kept.source, current.source.clone());
                    kept.source.policy = source.policy;
                    kept.source.name = source.name;
                    kept.source.schedule = source.schedule;
                    kept.file.clone_from(&current.file);
                    kept.account.clone_from(&current.account);
                    kept.software.clone_from(&current.software);
                }
                Some(current) if kept.file.is_some() => {
                    let address = &current.source.connection.address;
                    kept.source.connection.address.clone_from(address);
                }
                None if kept.file.is_some() => {
                    lost.push(kept);
                    continue;
                }
                _ => {}
            }
            next.sources.insert(key, kept);
        }
        Self { next, lost, newer }
    }
}

impl AdminState {
    fn versions(&self) -> silene_store::Result<Vec<(String, Version)>> {
        self.store().state_list(HISTORY)
    }

    fn version_now(&self) -> silene_store::Result<Version> {
        let mut site = self.prefs().site;
        site.keys.clear();
        let mut sources = self.sources()?;
        for kept in sources.values_mut() {
            kept.source.policy.hidden.clear();
        }
        Ok(Version {
            at: self.store().now(),
            sources,
            site,
        })
    }

    /// Keeps the settings in force, if something changed.
    pub(super) fn remember(&self) -> silene_store::Result<()> {
        let one_at_a_time = self.0.history.lock();
        let _one_at_a_time = one_at_a_time.unwrap_or_else(PoisonError::into_inner);
        let (now, kept) = (self.version_now()?, self.versions()?);
        let number = match kept.last() {
            Some((_, last)) if differences(last, &now).is_empty() => return Ok(()),
            Some((number, _)) => number.parse::<u32>().unwrap_or(0) + 1,
            None if now.sources.is_empty() => return Ok(()),
            None => 1,
        };
        self.store()
            .state_set(HISTORY, &format!("{number:08}"), &now)?;
        // The one before the oldest shown tells what that one changed.
        for (old, _) in kept.iter().rev().skip(SHOWN) {
            self.store().state_delete(HISTORY, old)?;
        }
        Ok(())
    }

    /// What it withdraws is out of reach before this returns.
    fn go_back(&self, next: Version) -> Result<(), Trouble> {
        let now = self.version_now()?;
        let known: Vec<String> = self.versions()?.into_iter().map(|v| v.0).collect();
        self.change(|p| {
            let keys = std::mem::take(&mut p.site.keys);
            p.site = SiteInfo { keys, ..next.site };
            // The last one was removed: that had closed it.
            p.open |= now.sources.is_empty();
        })?;
        for (key, kept) in next.sources {
            if now.sources.get(&key) != Some(&kept) {
                self.replace_in_force(kept)?;
                self.read(&key, Request::default());
            }
        }
        // It was one change for the person.
        let mut steps = self.versions()?;
        steps.pop();
        for (number, _) in steps {
            if !known.contains(&number) {
                self.store().state_delete(HISTORY, &number)?;
            }
        }
        Ok(())
    }
}

pub fn router() -> Router<AdminState> {
    Router::new()
        .route("/admin/history", get(list))
        .route("/admin/history/{number}", get(ask).post(go_back))
}

impl Page {
    fn told(&self, change: &Change) -> String {
        let key = format!("history.{}", change.what);
        let Some(kept) = change.source else {
            return self.say(&key);
        };
        let fields = change.fields.iter();
        let fields = fields.map(|f| self.field_label(f, kept.source.domain));
        let fields = fields.collect::<Vec<_>>().join(", ");
        let what = self.say_with(&key, &[("fields", &fields)]);
        let name = self.name_of_source(&kept.source.key, kept);
        self.say_with("history.of", &[("name", &name), ("what", &what)])
    }

    fn told_all(&self, old: &Version, new: &Version) -> Vec<String> {
        let changes = differences(old, new);
        changes.iter().map(|c| self.told(c)).collect()
    }

    fn day(&self, at: i64) -> String {
        if self.admin.store().now() - at < RECENT {
            self.when(at)
        } else {
            self.date(at)
        }
    }

    fn names(&self, sources: &[Kept]) -> String {
        let names = sources.iter();
        let names = names.map(|k| self.name_of_source(&k.source.key, k));
        names.collect::<Vec<_>>().join(", ")
    }
}

async fn list(page: Page) -> Response {
    page.run(|page| {
        let kept = page.admin.versions()?;
        let first = Version::default();
        let before = std::iter::once(&first).chain(kept.iter().map(|v| &v.1));
        let mut versions: Vec<Value> = kept
            .iter()
            .zip(before)
            .map(|((number, version), before)| {
                context! {
                    number,
                    when => page.day(version.at),
                    changes => page.told_all(before, version),
                }
            })
            .collect();
        versions.reverse();
        versions.truncate(SHOWN);
        page.show("history.html", context!(versions))
    })
    .await
}

async fn ask(page: Page, Path(number): Path<String>) -> Response {
    page.run(move |page| {
        if page.admin.waits_for_an_answer() {
            return go("/admin/restored");
        }
        let versions = page.admin.versions()?;
        let then = versions.iter().find(|v| v.0 == number);
        let then = then.ok_or_else(Trouble::missing)?.1.clone();
        let (at, now) = (then.at, page.admin.version_now()?);
        let back = Return::to(then, &now);
        let shows = Before::now(&now.sources).shows_more(&back.next.sources);
        let shows: Vec<Value> = shows
            .iter()
            .filter_map(|s| Some((s, back.next.sources.get(&s.key)?)))
            .map(|(s, kept)| {
                let trade = kept.source.domain;
                let fields = s.fields.iter().map(|f| page.field_label(f, trade));
                context! {
                    name => page.name_of_source(&s.key, kept),
                    address => kept.file.as_ref().unwrap_or(&s.address),
                    fields => fields.collect::<Vec<_>>(),
                    looser => s.looser,
                }
            })
            .collect();
        page.show(
            "former.html",
            context! {
                when => page.day(at),
                changes => page.told_all(&now, &back.next),
                shows,
                opens => now.site.keys_only && !back.next.site.keys_only,
                lost => page.names(&back.lost),
                newer => page.names(&back.newer),
                seen => versions.last().map(|v| &v.0),
            },
        )
    })
    .await
}

async fn go_back(Path(number): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let versions = page.admin.versions()?;
        // Something changed since the page was drawn: it is drawn again.
        let is_seen = versions.last().is_some_and(|v| v.0 == fields.get("seen"));
        if !is_seen || page.admin.waits_for_an_answer() {
            return go(format!("/admin/history/{number}"));
        }
        let then = versions.into_iter().find(|v| v.0 == number);
        let then = then.ok_or_else(Trouble::missing)?.1;
        let back = Return::to(then, &page.admin.version_now()?);
        page.admin.go_back(back.next)?;
        go("/admin")
    })
    .await
}
