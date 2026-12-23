//! Before and after: the person's own records beside what the public will see
//! of them, then the button that publishes, and what follows it.

use super::{
    draft::{Draft, Step},
    looks::{Look, Sample, has_photograph},
    setup::{Shown, short},
    state::{AdminState, Kept},
    values,
    view::{Page, Posted, Trouble, go, name_of, seen},
};
use axum::{
    Router,
    extract::Path,
    response::Response,
    routing::{get, post},
};
use minijinja::{Value, context};
use silene_model::{SensitiveKind, SourceRecord};
use silene_policy::{Context, Decision, Field, Published};
use silene_sources::{
    config::Source,
    failure::Code,
    sync::{Estimate, Report, Request, refusal_name},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

/// Records shown one after the other.
const SHOWN: usize = 5;
/// Records the figures are made from; for a file, nearly always all of them.
const COUNTED: usize = 5000;
/// Records whose public address is looked up when the catalogue has moved.
const COMPARED: usize = 200;
const MOST_PATHS: usize = 200;
const PATIENCE: Duration = Duration::from_secs(5);
const QUICK: Duration = Duration::from_millis(1500);

pub fn router() -> Router<AdminState> {
    Router::new()
        .route("/admin/s/{key}/publish", post(publish))
        .route("/admin/s/{key}/progress", get(progress))
        .route("/admin/s/{key}/stop", post(stop))
        .route("/admin/s/{key}/done", get(done))
        .route("/admin/s/{key}/review", get(review))
}

fn sensitive_name(kind: SensitiveKind) -> String {
    format!("never.{}", name_of(kind))
}

impl Page {
    /// What the first reading will take, before a person asks for it.
    fn estimate(&self, estimate: &Estimate) -> String {
        let mut said = Vec::new();
        if let Some(n) = estimate.records {
            said.push(self.say_with("estimate.records", &[("n", &n.to_string())]));
        }
        said.push(match estimate.seconds {
            None => self.say("estimate.time_unknown"),
            Some(seconds) => self.say_with("estimate.time", &[("time", &self.lasting(seconds))]),
        });
        // Nobody minds less.
        if let Some(bytes) = estimate.bytes.filter(|bytes| *bytes >= 100_000_000) {
            said.push(self.say_with("estimate.room", &[("size", &self.weight(bytes))]));
        }
        said.join(" ")
    }

    /// "about 20 minutes".
    fn lasting(&self, seconds: u64) -> String {
        match rounded(seconds) {
            (text, 0) => self.say(text),
            (text, n) => self.say_with(text, &[("n", &n.to_string())]),
        }
    }
}

/// Nobody knows better: whole minutes, then five by five, then hours.
fn rounded(seconds: u64) -> (&'static str, u64) {
    let minutes = seconds.div_ceil(60);
    match minutes {
        0..=1 => ("estimate.moment", 0),
        2..=9 => ("estimate.minutes", minutes),
        10..=57 => ("estimate.minutes", (minutes + 2) / 5 * 5),
        _ => ("estimate.hours", (minutes + 30) / 60),
    }
}

/// The figures of a whole sample.
#[derive(Default)]
struct Figures {
    published: u64,
    refused: BTreeMap<&'static str, u64>,
    withheld: BTreeMap<String, u64>,
    never: BTreeMap<String, u64>,
    unread: BTreeMap<(String, String), u64>,
}

impl Figures {
    fn of(source: &Source, records: &[SourceRecord], context: &Context) -> (Self, Vec<usize>) {
        let mut out = Self::default();
        // The records that show the most of what is at stake come first.
        let mut telling: Vec<(usize, usize)> = Vec::new();
        for (i, record) in records.iter().take(COUNTED).enumerate() {
            for s in &record.sensitive {
                *out.never.entry(sensitive_name(s.kind)).or_default() += 1;
            }
            for u in &record.unread {
                let place = (u.path.clone(), u.reason.clone());
                *out.unread.entry(place).or_default() += 1;
            }
            match source.policy.apply(record.clone(), context) {
                Decision::Publish { mut withheld, .. } => {
                    out.published += 1;
                    if has_photograph(record) && !source.policy.allows(&Field::Images) {
                        withheld.insert(Field::Images.name());
                    }
                    telling.push((withheld.len() + record.record.titles.len().min(1) * 3, i));
                    for name in withheld {
                        *out.withheld.entry(name).or_default() += 1;
                    }
                }
                Decision::Refuse(why) => {
                    *out.refused.entry(refusal_name(&why)).or_default() += 1;
                    telling.push((0, i));
                }
            }
        }
        telling.sort_by_key(|(weight, i)| (std::cmp::Reverse(*weight), *i));
        let shown = telling.into_iter().take(SHOWN).map(|t| t.1).collect();
        (out, shown)
    }
}

fn is_elsewhere(old: &Source, new: &Source) -> bool {
    let (old, new) = (&old.connection, &new.connection);
    (old.kind, &old.address) != (new.kind, &new.address)
}

/// What the button agrees to. Hiding one more record meanwhile, as this page
/// may ask, shows nothing more.
fn agreed(source: &Source, lost: &[String]) -> String {
    let mut source = source.clone();
    source.policy.hidden.clear();
    seen(&(source, lost))
}

impl Page {
    pub(super) fn preview(
        &self,
        key: &str,
        draft: &Draft,
        sample: &Sample,
        n: usize,
    ) -> Result<Value, Trouble> {
        let source = draft.source.as_ref().ok_or_else(Trouble::missing)?;
        let context = Context {
            today: self.admin.today(),
        };
        let (figures, mut telling) = Figures::of(source, &sample.records, &context);
        if !sample.pictures.is_empty() {
            // Those whose photograph can be shown.
            let mut all = sample.records.iter().enumerate();
            let seen = all
                .by_ref()
                .filter(|(_, r)| sample.pictures.contains_key(&r.record.id));
            telling = seen.map(|(i, _)| i).take(SHOWN).collect();
        }
        let n = n.min(telling.len().saturating_sub(1));
        let record = telling.get(n).and_then(|i| sample.records.get(*i));
        let record = record.ok_or_else(Trouble::missing)?;
        let old = self.admin.source(key)?;
        let moved = match &old {
            Some(old) => self.moved(&old.source, source, sample, &context)?,
            None => None,
        };
        let lost = self.lost(source, sample)?;
        let mut settled = source.clone();
        self.admin.settle_address(&mut settled)?;
        let changes = old.as_ref().map(|old| {
            // Every way of publishing only a part of a source.
            let narrowed = |s: &Source| {
                let options = &s.connection.options;
                [
                    s.policy.collections.is_some() || !options.sets.is_empty(),
                    options.query.is_some(),
                    options.newest_only,
                ]
            };
            let mut ways = narrowed(&old.source).into_iter().zip(narrowed(source));
            let (a, b) = (&old.source.policy.fields, &source.policy.fields);
            let names = |f: &Field| self.field_label(f, source.domain);
            context! {
                added => b.difference(a).map(names).collect::<Vec<_>>(),
                removed => a.difference(b).map(names).collect::<Vec<_>>(),
                widened => ways.any(|(before, now)| before && !now),
                moved,
                closes => super::readings::hold(&old.source, &settled).is_some(),
            }
        });
        let counted = |list: BTreeMap<String, u64>| -> Vec<Value> {
            list.into_iter()
                .map(|(label, count)| context!(label, count))
                .collect()
        };
        let withheld = figures
            .withheld
            .into_iter()
            .filter_map(|(name, count)| {
                if name == "unknown_parts" {
                    return Some((self.say("people.withheld"), count));
                }
                let field = Field::from_name(&name)?;
                Some((self.field_label(&field, source.domain), count))
            })
            .collect();
        let patrons = figures
            .never
            .contains_key(&sensitive_name(SensitiveKind::Patron));
        let never = figures
            .never
            .into_iter()
            .map(|(name, count)| (self.say(&name), count))
            .collect();
        Ok(context! {
            n => n + 1,
            of => telling.len(),
            before => self.before(record, source, &context),
            picture => sample.pictures.keys().position(|id| *id == record.record.id),
            pictured => source.policy.allows(&Field::Images),
            after => self.after(key, record, source, &context)?,
            looked => sample.records.len(),
            estimate => (!sample.whole && !source.connection.options.direct)
                .then(|| self.estimate(&sample.estimate)),
            published => figures.published,
            refused => figures
                .refused
                .iter()
                .map(|(why, count)| context!(why => *why, count => *count))
                .collect::<Vec<_>>(),
            withheld => counted(withheld),
            never => counted(never),
            patrons,
            mapped => source.mapping.is_some(),
            unread => figures
                .unread
                .into_iter()
                .take(MOST_PATHS)
                .map(|((path, reason), count)| context!(path, reason, count))
                .collect::<Vec<_>>(),
            changes,
            seen => agreed(source, &lost),
            lost => self.lost_ones(key, &lost)?,
        })
    }

    /// The records hidden one by one that are not in the sample, or may not
    /// be: under another number, they would come back to the public.
    fn lost(&self, source: &Source, sample: &Sample) -> Result<Vec<String>, Trouble> {
        let Some(old) = self.admin.source(&source.key)?.map(|kept| kept.source) else {
            return Ok(Vec::new());
        };
        let direct = [&old, source].map(|s| s.connection.options.direct);
        let context = Context {
            today: self.admin.today(),
        };
        let same = self.moved(&old, source, sample, &context)?;
        let same = same.is_some_and(|m| m.get_attr("how").is_ok_and(|how| how == "all".into()));
        let moved = is_elsewhere(&old, source);
        let hidden = self.admin.store().hidden()?.into_iter();
        let hidden = hidden.filter(|h| h.source == source.key);
        let there: BTreeSet<&String> = sample.records.iter().map(|r| &r.record.id).collect();
        let lost = hidden.filter(|h| match sample.whole && direct == [false; 2] {
            true => h.met && !there.contains(&h.record),
            // Of one asked at each visit, nobody knows what it holds.
            false => moved && !same && (h.met || direct[0]),
        });
        Ok(lost.map(|h| h.record).collect())
    }

    /// Whether the public addresses still lead to the same records once the
    /// catalogue is read elsewhere. The numbers of another software may stand
    /// for other things.
    fn moved(
        &self,
        old: &Source,
        new: &Source,
        sample: &Sample,
        context: &Context,
    ) -> Result<Option<Value>, Trouble> {
        if !is_elsewhere(old, new) || old.connection.options.direct {
            return Ok(None);
        }
        let (mut looked, mut same, mut others) = (0u64, 0u64, 0u64);
        for record in sample.records.iter().take(COMPARED) {
            let Decision::Publish { record, .. } = new.policy.apply(record.clone(), context) else {
                continue;
            };
            looked += 1;
            let id = silene_store::public_id(&old.key, &record.id);
            let Some(shown) = self.admin.store().get(&id)? else {
                continue;
            };
            let is_same = shown.record.titles.first() == record.titles.first();
            *(if is_same { &mut same } else { &mut others }) += 1;
        }
        let how = match (same, others) {
            _ if looked == 0 => return Ok(None),
            (same, others) if others > same => "others",
            (0, _) => "none",
            (same, _) if same == looked => "all",
            _ => "some",
        };
        Ok(Some(context!(how, same, of => looked)))
    }

    /// Everything Silene read of a record, with what the public will not see.
    fn before(&self, record: &SourceRecord, source: &Source, context: &Context) -> Value {
        let r = &record.record;
        let mut fields = Field::all();
        fields.extend(r.extra.keys().cloned().map(Field::Extra));
        let rows: Vec<Value> = fields
            .into_iter()
            .filter_map(|field| {
                let held = values::of_field(r, &field, context);
                let photograph = field == Field::Images && has_photograph(record);
                (photograph || !held.is_empty()).then(|| {
                    context! {
                        photograph,
                        label => self.field_label(&field, source.domain),
                        values => held.iter().take(8).map(|v| short(v, 400)).collect::<Vec<_>>(),
                        more => held.len().saturating_sub(8),
                        shown => source.policy.allows(&field),
                    }
                })
            })
            .collect();
        let mut never: Vec<String> = record
            .sensitive
            .iter()
            .map(|s| self.say(&sensitive_name(s.kind)))
            .collect();
        never.dedup();
        context!(rows, never)
    }

    fn after(
        &self,
        key: &str,
        record: &SourceRecord,
        source: &Source,
        context: &Context,
    ) -> Result<Value, Trouble> {
        Ok(match source.policy.apply(record.clone(), context) {
            Decision::Refuse(why) => context!(refused => refusal_name(&why)),
            Decision::Publish { record: public, .. } => {
                let item = Published {
                    id: silene_store::public_id(key, &public.id),
                    source: key.to_owned(),
                    record: *public,
                    updated: silene_store::rfc3339(self.admin.store().now()),
                };
                let settings = self.admin.0.public.settings();
                let drawn = crate::page::record::fragment(&item, settings, self.language);
                let html = drawn.map_err(|p| Trouble::Broken(p.detail))?;
                // Its title is not the title of this page.
                let html = html.replace("<h1", "<h3").replace("</h1>", "</h3>");
                let html = html.replace("<h2", "<h4").replace("</h2>", "</h4>");
                context!(html => Value::from_safe_string(html))
            }
        })
    }
}

/// The answers given so far, each with its "change".
async fn review(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let Some(draft) = page.admin.draft(&key)? else {
            return Err(Trouble::missing());
        };
        let source = draft.source.as_ref().ok_or_else(Trouble::missing)?;
        let policy = &source.policy;
        let label = |f: &Field| page.field_label(f, source.domain);
        // Those the records hold, when they could be looked at in time.
        let sample = match page.admin.look_a_while(&key, QUICK)? {
            Some((_, Look::Ready(sample))) => Some(sample),
            _ => None,
        };
        let held = |f: &&Field| {
            let fields = sample.as_ref().map(|s| &s.fields);
            fields.is_none_or(|fields| fields.iter().any(|p| p.field == **f))
        };
        page.show(
            "review.html",
            context! {
                key => &key,
                name => &source.name,
                software => &draft.software,
                address => if draft.file.is_some() { &draft.file } else { &None },
                typed => &source.connection.address,
                trade => name_of(source.domain),
                fields => policy.fields.iter().filter(held).map(label).collect::<Vec<_>>(),
                collections => policy.collections.as_ref().map(|c| c.iter().cloned().collect::<Vec<_>>()),
                sets => source.connection.options.sets.len(),
                has_columns => source.mapping.is_some(),
                has_people => !source.connection.options.parts.is_empty(),
                changed => page.admin.source(&key)?.is_none_or(|old| old.source != *source),
            },
        )
    })
    .await
}

impl Page {
    /// The draft is now what the public sees, once it is read.
    pub(super) fn put(&self, key: &str, mut draft: Draft, request: Request) -> Result<(), Trouble> {
        let mut source = draft.source.take().ok_or_else(Trouble::missing)?;
        self.admin.settle_address(&mut source)?;
        self.admin.settle_account(&mut source)?;
        self.admin.put_in_force(Kept {
            source,
            software: draft.software,
            file: draft.file,
            account: draft.account,
        })?;
        self.admin.drop_draft(key)?;
        self.admin.drop_other_files(key)?;
        self.admin.0.looks.forget(key);
        self.admin.read(key, request);
        self.admin.wait_for_reading(key, PATIENCE);
        Ok(())
    }
}

async fn publish(Path(key): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let (draft, look) = page
            .admin
            .look_a_while(&key, PATIENCE)?
            .ok_or_else(Trouble::missing)?;
        let Look::Ready(sample) = look else {
            return go(format!("/admin/s/{key}"));
        };
        // Not before every question has its answer, and the preview was shown.
        let next = draft.next(&sample);
        if next != Step::Preview {
            return go(format!("/admin/s/{key}/{}", next.name()));
        }
        let looked = fields.get("looked") == "yes";
        let source = draft.source.as_ref().ok_or_else(Trouble::missing)?;
        let lost = page.lost(source, &sample)?;
        if !looked && !lost.is_empty() {
            let wrong = Some("lost.missing");
            let shown = Shown::default();
            return page.question(&key, Step::Preview, &draft, &sample, &shown, wrong);
        }
        if fields.get("seen") != agreed(source, &lost) {
            return go(format!("/admin/s/{key}/preview"));
        }
        let request = Request {
            allow_lost: lost.into_iter().collect(),
            // The preview counted all of them, and they agreed.
            allow_shrink: sample.whole.then_some(0),
            ..Request::default()
        };
        page.put(&key, draft, request)?;
        after_reading(page, &key)
    })
    .await
}

/// The progress page while it lasts, then how it ended.
fn after_reading(page: &Page, key: &str) -> Result<Response, Trouble> {
    let ended = page.admin.progress(key).is_none();
    let failed = page.admin.outcome(key)?.is_none_or(|o| o.failure.is_some());
    go(match (ended, failed) {
        (true, false) if page.admin.waits_for_an_answer() => "/admin".to_owned(),
        (false, _) => format!("/admin/s/{key}/progress"),
        (true, false) => format!("/admin/s/{key}/done"),
        (true, true) => "/admin".to_owned(),
    })
}

async fn progress(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let kept = page.admin.source(&key)?.ok_or_else(Trouble::missing)?;
        let Some(progress) = page.admin.progress(&key) else {
            return after_reading(page, &key);
        };
        let Report {
            read, announced, ..
        } = progress.report;
        let total = announced.filter(|t| *t >= read && *t > 0);
        page.show(
            "progress.html",
            context! {
                key => &key,
                name => &kept.source.name,
                trade => name_of(kept.source.domain),
                read,
                total,
                percent => total.map(|t| read * 100 / t),
                first => page.admin.outcome(&key)?.is_none(),
            },
        )
    })
    .await
}

async fn stop(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| {
        page.admin.give_up(&key);
        page.admin.wait_for_reading(&key, PATIENCE);
        go("/admin")
    })
    .await
}

async fn done(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let kept = page.admin.source(&key)?.ok_or_else(Trouble::missing)?;
        let outcome = page.admin.outcome(&key)?.unwrap_or_default();
        let report = outcome.report.unwrap_or_default();
        let about = page.admin.0.program.about();
        let formats: Vec<String> = page
            .admin
            .0
            .public
            .settings()
            .formats
            .iter()
            .map(|f| f.label.to_owned())
            .collect();
        page.show(
            "done.html",
            context! {
                key => &key,
                name => &kept.source.name,
                trade => name_of(kept.source.domain),
                records => report.records,
                direct => kept.source.connection.options.direct,
                failed => report.failed,
                url => about.public_url,
                reach => name_of(about.reach),
                at_login => about.at_login,
                formats,
                open => page.admin.0.public.published(),
                search_page => page.admin.prefs().site.search_page,
            },
        )
    })
    .await
}

/// Only to say, on a page, what a stored failure was.
pub fn code_named(name: &str) -> Code {
    let found = Code::ALL.iter().copied().find(|c| c.name() == name);
    found.unwrap_or(Code::ProtocolError)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time_nobody_knows_well_is_rounded() {
        let said = [5, 61, 540, 12 * 60, 58 * 60, 100 * 60].map(super::rounded);
        let minutes = |n| ("estimate.minutes", n);
        let hours = |n| ("estimate.hours", n);
        assert_eq!(
            said,
            [
                ("estimate.moment", 0),
                minutes(2),
                minutes(9),
                minutes(10),
                hours(1),
                hours(2)
            ]
        );
    }
}
