//! The expert mode: every setting, for those who want them. What touches the
//! records goes through a draft like the rest; turning it on changes nothing.

use super::{
    columns,
    draft::{Draft, Found, Step},
    preview::code_named,
    state::{AdminState, Kept, Key, SiteInfo},
    view::{Fields, Page, Posted, Trouble, go, name_of, seen},
};
use crate::{Day, default_formats, hash_key};
use axum::{
    Router,
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use minijinja::{Value, context};
use serde::{Deserialize, Serialize};
use silene_formats::table;
use silene_policy::{Exclusion, Selector};
use silene_sources::{
    config::{PublicWhen, Source, Split},
    files::located,
    guard::parse_address,
    http::Network,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub fn router() -> Router<AdminState> {
    Router::new()
        .route("/admin/expert", get(show).post(switch))
        .route("/admin/expert/s/{key}", get(source).post(change_source))
        .route("/admin/expert/s/{key}/report", get(report))
        .route("/admin/expert/access", get(access).post(change_access))
        .route("/admin/expert/key", post(add_key))
        .route("/admin/expert/key/remove", post(remove_key))
        .route("/admin/expert/network", get(network).post(change_network))
        .route(
            "/admin/expert/configuration",
            get(configuration).post(import),
        )
        .route("/admin/expert/configuration.toml", get(export))
        .route("/admin/expert/log", get(log).post(log_days))
}

async fn switch(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let on = fields.has("on");
        page.admin.change(|p| p.expert = on)?;
        go(if on { "/admin/expert" } else { "/admin" })
    })
    .await
}

async fn show(page: Page) -> Response {
    page.run(|page| {
        let sources: Vec<Value> = page
            .admin
            .sources()?
            .into_iter()
            .map(|(key, kept)| context!(key, name => kept.source.name))
            .collect();
        page.show("expert.html", context!(sources))
    })
    .await
}

fn invalid(key: &'static str) -> Trouble {
    Trouble::Said(StatusCode::BAD_REQUEST, key)
}

/// One value a line.
fn lines(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.map(str::to_owned).collect()
}

fn whole<T: std::str::FromStr>(fields: &Fields, name: &str) -> Result<T, Trouble> {
    fields
        .get(name)
        .parse()
        .map_err(|_| invalid("failed.number"))
}

impl AdminState {
    /// The draft of a source, or its settings in force as a draft.
    pub(super) fn drafted(&self, key: &str) -> Result<Draft, Trouble> {
        if let Some(draft) = self.draft(key)? {
            return Ok(draft);
        }
        let kept = self.source(key)?.ok_or_else(Trouble::missing)?;
        Ok(Draft::of(&kept))
    }
}

async fn source(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let draft = page.admin.drafted(&key)?;
        let source = draft.source.as_ref().ok_or_else(Trouble::missing)?;
        let options = &source.connection.options;
        let table = options.table.clone().unwrap_or_default();
        let mut exclusions: Vec<Value> = source
            .policy
            .exclusions
            .iter()
            .map(|e| {
                let (on, name) = match &e.selector {
                    Selector::Type => ("type", ""),
                    Selector::Collection => ("collection", ""),
                    Selector::Extra { name } => ("extra", name.as_str()),
                };
                context!(on, name, values => e.values.join("\n"))
            })
            .collect();
        // Room for one more; the page has no script to add it.
        exclusions.push(context!(on => "", name => "", values => ""));
        page.show(
            "expert_source.html",
            context! {
                key => &key,
                name => &source.name,
                kind => name_of(source.connection.kind),
                address => &source.connection.address,
                trade => name_of(source.domain),
                format => &options.format,
                sets => options.sets.join("\n"),
                split => options.split.as_ref().map(|s| format!("{} {} {}", s.index, s.from, s.to)),
                table => context! {
                    sheet => &table.sheet,
                    header_row => table.header_row.map(|n| n + 1),
                    delimiter => table.delimiter.map(String::from),
                    encoding => &table.encoding,
                    path => &table.path,
                },
                query => &options.query,
                fields => options.fields.join("\n"),
                public_field => options.public_when.as_ref().map(|p| &p.field),
                public_values => options.public_when.as_ref().map(|p| p.values.join("\n")),
                newest_only => options.newest_only,
                check_pages => options.check_pages,
                direct => can_be_direct(source).then_some(options.direct),
                every => source.schedule.every_minutes,
                full => source.schedule.full_every_hours,
                shown_for => source.schedule.shown_for_days,
                exclusions,
                columns => columns::with_options(&draft),
                targets => page.targets(),
                in_force => page.admin.source(&key)?.is_some(),
            },
        )
    })
    .await
}

async fn change_source(Path(key): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let mut draft = page.admin.drafted(&key)?;
        let source = draft.source.as_mut().ok_or_else(Trouble::missing)?;
        set_source(source, &fields)?;
        if let Some(missing) =
            columns::write(&mut draft, &fields).filter(|_| draft.proposal.is_some())
        {
            return Err(invalid(missing));
        }
        draft.done = Step::ALL.into_iter().collect();
        draft.done.remove(&Step::Preview);
        page.admin.set_draft(&key, &draft)?;
        go(format!("/admin/s/{key}/review"))
    })
    .await
}

fn can_be_direct(source: &Source) -> bool {
    use silene_sources::config::Kind::{Elasticsearch, Opensearch, Solr};
    matches!(source.connection.kind, Elasticsearch | Opensearch | Solr)
}

fn set_source(source: &mut Source, fields: &Fields) -> Result<(), Trouble> {
    source.connection.options.direct = can_be_direct(source) && fields.has("direct");
    if let Some(name) = fields.some("name") {
        source.name = name;
    }
    if let Some(address) = fields.some("address") {
        move_to(source, address);
    }
    let options = &mut source.connection.options;
    options.format = fields.some("format");
    options.sets = lines(fields.get("sets"));
    options.split = fields.some("split").map(|t| split(&t)).transpose()?;
    options.table = table(fields)?;
    options.query = fields.some("query");
    options.fields = lines(fields.get("fields"));
    options.public_when = fields.some("public_field").map(|field| PublicWhen {
        field,
        values: lines(fields.get("public_values")),
    });
    options.newest_only = fields.has("newest_only");
    options.check_pages = fields.has("check_pages");
    source.schedule.every_minutes = whole(fields, "every")?;
    source.schedule.full_every_hours = whole(fields, "full")?;
    source.schedule.shown_for_days = whole(fields, "shown_for")?;
    let rules = fields.all("rule_on").zip(fields.all("rule_name"));
    source.policy.exclusions = rules
        .zip(fields.all("rule_values"))
        .filter_map(|((on, name), values)| {
            let values = lines(values);
            let selector = match on {
                "type" => Selector::Type,
                "collection" => Selector::Collection,
                "extra" if !name.trim().is_empty() => Selector::Extra {
                    name: name.trim().to_owned(),
                },
                _ => return None,
            };
            (!values.is_empty()).then_some(Exclusion { selector, values })
        })
        .collect();
    Ok(())
}

/// "year 1500 2030": an index, and the numbers to cut it along.
fn split(text: &str) -> Result<Split, Trouble> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    let [index, from, to] = parts[..] else {
        return Err(invalid("failed.number"));
    };
    let number = |t: &str| t.parse().map_err(|_| invalid("failed.number"));
    Ok(Split {
        index: index.to_owned(),
        from: number(from)?,
        to: number(to)?,
    })
}

fn table(fields: &Fields) -> Result<Option<table::Options>, Trouble> {
    let header_row = match fields.some("header_row") {
        Some(_) => Some(whole::<usize>(fields, "header_row")?.saturating_sub(1)),
        None => None,
    };
    let delimiter = fields.0.iter().find(|f| f.0 == "delimiter");
    let options = table::Options {
        sheet: fields.some("sheet"),
        header_row,
        // A tab is typed as \\t: the key goes to the next field.
        delimiter: delimiter.and_then(|f| f.1.replace("\\t", "\t").chars().next()),
        encoding: fields.some("encoding"),
        path: fields.some("path"),
    };
    Ok(Some(options).filter(|o| *o != table::Options::default()))
}

/// The account of a source goes to its own address only: elsewhere, it is
/// asked for again.
fn move_to(source: &mut Source, address: String) {
    let place = |text: &str| parse_address(text).ok().map(|u| u.origin());
    if place(&source.connection.address) != place(&address) {
        source.connection.internal = false;
    }
    if source.connection.address != address {
        source.connection.credential = None;
    }
    source.connection.address = address;
}

/// What the last reading did, whole.
async fn report(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let outcome = page.admin.outcome(&key)?.ok_or_else(Trouble::missing)?;
        let failure = outcome.failure.as_ref();
        let text = serde_json::json!({
            "source": key,
            "ended": silene_store::rfc3339(outcome.ended),
            "failure": failure.map(|(name, detail)| serde_json::json!({
                "code": name,
                "detail": detail,
                "text": page.code(code_named(name)),
            })),
            "report": outcome.report,
        });
        let text = serde_json::to_string_pretty(&text).unwrap_or_default();
        Ok(([(header::CONTENT_TYPE, "application/json")], text).into_response())
    })
    .await
}

// Who reads, how much, in which forms.

/// What its form sets, all at once.
fn choices(site: &SiteInfo) -> String {
    let SiteInfo { name, contact, .. } = site;
    seen(&(
        name,
        contact,
        site.keys_only,
        site.per_minute,
        &site.without,
    ))
}

async fn access(page: Page) -> Response {
    page.run(|page| page.show_access(None)).await
}

impl Page {
    fn show_access(&self, made: Option<&str>) -> Result<Response, Trouble> {
        let site = self.admin.prefs().site;
        let seen = choices(&site);
        let SiteInfo {
            name,
            contact,
            keys,
            keys_only,
            per_minute,
            without,
            search_page: _,
        } = site;
        let formats: Vec<Value> = default_formats()
            .iter()
            .map(|f| context!(name => f.name, label => f.label, on => !without.contains(f.name)))
            .collect();
        let days = self.admin.0.public.usage()?;
        let keys: Vec<Value> = keys
            .into_iter()
            .map(|k| {
                let used = |day: &Day| day.keys.get(&k.hash).copied();
                let last = days.iter().rev().find(|d| used(d).is_some());
                context! {
                    used => days.iter().filter_map(used).sum::<u64>(),
                    last => last.map(|d| self.written(&d.date)),
                    name => k.name,
                    hash => k.hash,
                    per_minute => k.per_minute,
                }
            })
            .collect();
        self.show(
            "access.html",
            context!(site => name, contact, keys, keys_only, per_minute, formats, made, seen),
        )
    }
}

async fn change_access(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        if fields.get("seen") != choices(&page.admin.prefs().site) {
            // An old page would undo what someone else has just set.
            return Err(invalid("failed.changed"));
        }
        let per_minute = whole(&fields, "per_minute")?;
        let on: Vec<&str> = fields.all("format").collect();
        let without = default_formats()
            .iter()
            .filter(|f| !on.contains(&f.name))
            .map(|f| f.name.to_owned())
            .collect();
        page.admin.change(|p| {
            if let Some(name) = fields.some("site") {
                p.site.name = name;
            }
            p.site.contact = fields.some("contact");
            p.site.keys_only = fields.has("keys_only");
            p.site.per_minute = per_minute;
            p.site.without = without;
        })?;
        go("/admin/expert/access")
    })
    .await
}

async fn add_key(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let name = fields.some("name").ok_or_else(|| invalid("failed.form"))?;
        let per_minute = whole(&fields, "per_minute")?;
        let key = super::secret()?;
        page.admin.change(|p| {
            p.site.keys.retain(|k| k.name != name);
            p.site.keys.push(Key {
                name,
                hash: hash_key(&key),
                per_minute,
            });
        })?;
        // Shown this once: only its digest is kept.
        page.show_access(Some(&key))
    })
    .await
}

async fn remove_key(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let hash = fields.get("key").to_owned();
        page.admin
            .change(|p| p.site.keys.retain(|k| k.hash != hash))?;
        go("/admin/expert/access")
    })
    .await
}

// The network.

async fn network(page: Page) -> Response {
    page.run(|page| {
        let n = page.admin.prefs().network;
        page.show(
            "network.html",
            context! {
                // It may hold a password: it goes in, and never comes back.
                has_proxy => n.proxy.is_some(),
                ca_file => n.ca_file.map(|p| p.to_string_lossy().into_owned()),
                pace => n.pace_ms,
                timeout => n.timeout_s,
                retries => n.retries,
            },
        )
    })
    .await
}

async fn change_network(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let mut n: Network = page.admin.prefs().network;
        match (fields.some("proxy"), fields.has("no_proxy")) {
            (_, true) => n.proxy = None,
            (Some(proxy), _) => {
                parse_address(&proxy).map(drop).or_else(|failure| {
                    // Unlike a source's, a proxy's address may hold an account.
                    let with_account = silene_sources::failure::Code::SecretInAddress;
                    if failure.code == with_account {
                        Ok(())
                    } else {
                        Err(failure)
                    }
                })?;
                n.proxy = Some(proxy);
            }
            _ => {}
        }
        let ca_file = fields.some("ca_file").map(PathBuf::from);
        if let Some(file) = ca_file
            .as_deref()
            .filter(|f| n.ca_file.as_deref() != Some(f))
        {
            // On a server, from its folders only: not even whether it exists.
            let found = located(file, page.admin.folders());
            if !found.is_ok_and(|f| f.is_file()) {
                return Err(invalid("network.no_file"));
            }
        }
        n.ca_file = ca_file;
        n.pace_ms = whole(&fields, "pace")?;
        n.timeout_s = whole::<u64>(&fields, "timeout")?.clamp(1, 600);
        n.retries = whole::<u32>(&fields, "retries")?.min(10);
        page.admin.set_network(n)?;
        go("/admin/expert/network")
    })
    .await
}

// The configuration, as a file.

/// Everything but the secrets, the keys and what was read.
#[derive(Serialize, Deserialize)]
struct Configuration {
    format: u32,
    #[serde(default)]
    institution: String,
    #[serde(default)]
    contact: Option<String>,
    #[serde(default, rename = "source")]
    sources: Vec<Kept>,
    /// What this computer decides for itself, its network or its programs: told
    /// of, never taken.
    #[serde(flatten, skip_serializing)]
    others: BTreeMap<String, toml::Value>,
}

const FORMAT: u32 = 1;

async fn configuration(page: Page) -> Response {
    page.run(|page| page.show("configuration.html", context!()))
        .await
}

async fn export(page: Page) -> Response {
    page.run(|page| {
        let site = page.admin.prefs().site;
        let all = Configuration {
            format: FORMAT,
            institution: site.name,
            contact: site.contact,
            sources: page.admin.sources()?.into_values().collect(),
            others: BTreeMap::new(),
        };
        let text = toml::to_string_pretty(&all).map_err(|e| Trouble::Broken(e.to_string()))?;
        let headers = [
            (header::CONTENT_TYPE, "application/toml; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"silene-sources.toml\"",
            ),
        ];
        Ok((headers, text).into_response())
    })
    .await
}

/// Each source of the file becomes a draft: nothing is published by it.
async fn import(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let read: Configuration = toml::from_str(fields.get("text")).map_err(|error| {
            // Where and what, without the line itself.
            Trouble::Told(format!(
                "{} {}",
                page.say("configuration.wrong"),
                error.message()
            ))
        })?;
        if read.format != FORMAT
            || !read
                .sources
                .iter()
                .all(|k| silene_store::is_source_key(&k.source.key))
        {
            return Err(invalid("configuration.unknown"));
        }
        let count = read.sources.len();
        let mut accounts = Vec::new();
        for mut kept in read.sources {
            let key = kept.source.key.clone();
            let old = page.admin.source(&key)?.map(|k| k.source.connection);
            let file = kept.own_file().map(|f| page.admin.uploads(&key).join(f));
            let connection = &mut kept.source.connection;
            if let Some(file) = &file {
                connection.address = file.to_string_lossy().into_owned();
            }
            let same = old.filter(|old| old.address == connection.address);
            let asked = connection.credential.take();
            if let Some(old) = &same {
                connection.internal = old.internal;
                connection.credential = old.credential.clone();
            }
            if asked.is_some() && connection.credential.is_none() {
                accounts.push(key.clone());
            }
            if file.is_none() {
                kept.file = None;
            }
            let mut draft = Draft::of(&kept);
            if same.is_none() && file.is_none() {
                draft.found = Some(Found::ConfirmImported);
            }
            page.admin.set_draft(&key, &draft)?;
        }
        page.admin.change(|p| {
            if !read.institution.is_empty() {
                p.site.name = read.institution;
            }
            p.site.contact = read.contact.or(p.site.contact.take());
        })?;
        let left: Vec<String> = read.others.into_keys().collect();
        let (left, accounts) = (left.join(", "), accounts.join(", "));
        page.show("configuration.html", context!(count, left, accounts))
    })
    .await
}

async fn log(page: Page) -> Response {
    page.run(|page| {
        let program = &page.admin.0.program;
        let (text, days) = (program.log(), program.log_days());
        let mut choices = BTreeSet::from([7, 14, 30, 90]);
        choices.insert(days);
        page.show("log.html", context!(text, days, choices))
    })
    .await
}

async fn log_days(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let days = whole(&fields, "days")?;
        let told = page.admin.0.program.set_log_days(days);
        told.map_err(Trouble::Told)?;
        go("/admin/expert/log")
    })
    .await
}
