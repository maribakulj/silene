//! One record hidden at once, because a family, a rights holder or a judge
//! asks: whatever its source says or fails to say, and until a person shows it
//! again.

use super::{
    state::{AdminState, Kept},
    view::{Page, Posted, Trouble, go},
};
use axum::{
    Router,
    http::StatusCode,
    response::Response,
    routing::{get, post},
};
use minijinja::{Value, context};
use silene_formats::names::{direct_id, direct_record_id};
use silene_policy::Published;
use silene_sources::sync::Request;
use silene_store::{Error, public_id};
use std::{sync::mpsc, time::Duration};

const HERE: &str = "/admin/hidden";
const LONGEST: usize = 1000;
/// A large reading being applied may hold the store for a minute.
const PATIENCE: Duration = Duration::from_millis(500);

pub fn router() -> Router<AdminState> {
    Router::new()
        .route(HERE, get(list))
        .route("/admin/hidden/find", post(find))
        .route("/admin/hidden/add", post(add))
        .route("/admin/hidden/show", post(show))
}

/// A record someone may mean. Without a title, it is not public at the moment.
struct Meant {
    kept: Kept,
    record: String,
    title: Option<String>,
}

fn shown(kept: &Kept, item: &Published) -> Meant {
    Meant {
        kept: kept.clone(),
        record: item.record.id.clone(),
        title: Some(crate::summary::title(item)),
    }
}

/// The public identifier in an address of ours, or in the one harvesters know.
fn in_address(text: &str) -> Option<String> {
    let text = percent_encoding::percent_decode_str(text).decode_utf8_lossy();
    let rest = match text.strip_prefix("oai:") {
        Some(rest) => rest.rsplit(':').next()?,
        None => text.split(['?', '#']).next()?.split_once("/records/")?.1,
    };
    let is_ours = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '~');
    Some(rest.chars().take_while(is_ours).collect())
}

impl AdminState {
    /// The records `text` may name: those that are public or, if there are
    /// none, those that could become so.
    fn meant(&self, text: &str) -> Result<Vec<Meant>, Trouble> {
        let address = in_address(text);
        let id = address.as_deref().unwrap_or(text);
        let settings = self.0.public.settings();
        let mut public = Vec::new();
        let mut ahead = Vec::new();
        for (key, kept) in self.sources()? {
            let source = &kept.source;
            let direct = settings.direct.iter().find(|d| d.key() == key);
            // Its own engine may not answer: the record is hidden all the same.
            let item = |id: &str| -> Result<Option<Published>, Error> {
                match direct {
                    Some(direct) => Ok(direct.get(id).ok().flatten()),
                    None => self.store().get(id),
                }
            };
            let own = id.strip_prefix(&format!("{key}_"));
            if let Some(own) = own {
                if let Some(item) = item(id)? {
                    public.push(shown(&kept, &item));
                    continue;
                }
                let own = match source.connection.options.direct {
                    true => direct_record_id(&key, id),
                    // The digest of an identifier does not give it back.
                    false => Some(own.to_owned()).filter(|own| !own.contains('~')),
                };
                ahead.extend(own.map(|record| Meant {
                    kept: kept.clone(),
                    record,
                    title: None,
                }));
            }
            if address.is_some() {
                continue;
            }
            let named = match source.connection.options.direct {
                true => direct_id(&key, text),
                false => Some(public_id(&key, text)),
            };
            let Some(named) = named else { continue };
            match item(&named)? {
                Some(item) => public.push(shown(&kept, &item)),
                None if own.is_none() => ahead.push(Meant {
                    kept: kept.clone(),
                    record: text.to_owned(),
                    title: None,
                }),
                None => {}
            }
        }
        Ok(if public.is_empty() { ahead } else { public })
    }

    /// Gone from everything public when this returns, and out of reach
    /// meanwhile if that takes time.
    pub(super) fn hide_record(
        &self,
        source: &str,
        record: &str,
        reason: Option<&str>,
    ) -> Result<(), Trouble> {
        let public = &self.0.public;
        let (done, ended) = mpsc::channel::<()>();
        let hidden = std::thread::scope(|threads| {
            threads.spawn(move || {
                if ended.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
                    let _shut = public.shut();
                    // It ends with an error: the sender is dropped.
                    let _ = ended.recv();
                }
            });
            let hidden = self.store().hide(source, record, reason);
            drop(done);
            hidden
        });
        hidden.map_err(|error| match error {
            Error::TooManyHidden => Trouble::Said(StatusCode::BAD_REQUEST, "hidden.full"),
            error => error.into(),
        })?;
        // Those asked at each visit learn it here.
        self.refresh()?;
        public.cut();
        tracing::info!(source, "a record was hidden");
        Ok(())
    }

    fn show_record(&self, id: &str) -> Result<(), Trouble> {
        let hidden = self.store().hidden()?.into_iter().find(|h| h.id == id);
        let source = hidden.ok_or_else(Trouble::missing)?.source;
        // One under way passed the record over, and would say it read all.
        if self.progress(&source).is_some() {
            self.cancel_reading(&source);
            self.wait_for_reading(&source, Duration::from_secs(20));
            if self.progress(&source).is_some() {
                return Err(Trouble::Said(StatusCode::CONFLICT, "hidden.busy"));
            }
            self.read_soon(&source);
        }
        self.store().show(id)?;
        self.refresh()?;
        // No schedule reads a file sent.
        let kept = self.source(&source)?;
        if kept.is_some_and(|kept| kept.file.is_some() && !self.lacks_file(&kept)) {
            self.read(&source, Request::default());
        }
        tracing::info!(source, "a record may be shown again");
        Ok(())
    }
}

async fn list(page: Page) -> Response {
    page.run(|page| {
        let sources = page.admin.sources()?;
        let hidden = page.admin.store().hidden()?;
        let hidden: Vec<Value> = hidden
            .into_iter()
            .map(|h| {
                let kept = sources.get(&h.source);
                let comes_back = match kept {
                    None => "removed",
                    Some(kept) if kept.source.connection.options.direct => "direct",
                    Some(kept) if page.admin.lacks_file(kept) => "send",
                    Some(kept) if kept.file.is_some() => "file",
                    Some(_) => "read",
                };
                let since = silene_store::parse_rfc3339(&h.since).unwrap_or_default();
                context! {
                    id => h.id,
                    record => h.record,
                    source => kept.map_or(h.source.clone(), |k| page.name_of_source(&h.source, k)),
                    comes_back,
                    since => page.when(since),
                    reason => h.reason,
                }
            })
            .collect();
        page.show("hidden.html", context!(hidden))
    })
    .await
}

async fn find(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let text = fields.get("record");
        if text.is_empty() || text.len() > LONGEST {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "hidden.not_found"));
        }
        let meant: Vec<Value> = page
            .admin
            .meant(text)?
            .into_iter()
            .map(|m| {
                let key = m.kept.source.key.clone();
                let source = page.name_of_source(&key, &m.kept);
                context!(key, source, record => m.record, title => m.title)
            })
            .collect();
        if meant.is_empty() {
            return Err(Trouble::Said(StatusCode::NOT_FOUND, "hidden.not_found"));
        }
        page.show("hide.html", context!(meant))
    })
    .await
}

async fn add(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let key = fields.get("source");
        // To the letter: a file's name may begin with a space.
        let record = fields.all("record").next().unwrap_or_default();
        let reason = fields.some("reason");
        let short = |text: &str| text.len() <= LONGEST;
        if record.trim().is_empty() || !short(record) || page.admin.source(key)?.is_none() {
            return Err(Trouble::missing());
        }
        if !reason.as_deref().is_none_or(short) {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "hidden.long_reason"));
        }
        page.admin.hide_record(key, record, reason.as_deref())?;
        go(HERE)
    })
    .await
}

async fn show(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        page.admin.show_record(fields.get("id"))?;
        go(HERE)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use silene_store::{Mode, Scope};

    /// A large reading is being applied: the record cannot leave the store yet.
    #[test]
    fn nothing_is_answered_while_a_record_waits_to_leave() {
        let data = tempfile::tempdir().expect("folder");
        let admin = crate::admin::readings::tests::admin(data.path());
        let store = admin.store().clone();
        let mut reading = store.begin("a", Mode::Full, 1).expect("reading");
        let record = silene_policy::Policy::default().apply(
            silene_model::SourceRecord::new(
                silene_model::Record {
                    id: "1".to_owned(),
                    ..Default::default()
                },
                silene_model::Visibility::Public,
            ),
            &silene_policy::Context {
                today: silene_model::Point::year(2026),
            },
        );
        let record = record.published().expect("public");
        reading.put(&record).expect("put");
        reading.commit(None, true).expect("commit");
        let (entered, inside) = mpsc::channel();
        let (leave, left) = mpsc::channel::<()>();
        std::thread::scope(|threads| {
            threads.spawn(move || {
                let hold = |record| {
                    entered.send(()).expect("waited for");
                    left.recv().expect("told");
                    record
                };
                store.revise(Scope::Source("a"), &hold).expect("revise");
            });
            inside.recv().expect("held");
            let hiding = threads.spawn(|| admin.hide_record("a", "1", None));
            while !admin.0.public.is_shut() {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(!hiding.is_finished());
            leave.send(()).expect("waiting");
            hiding.join().expect("no panic").expect("hidden");
        });
        assert!(!admin.0.public.is_shut());
        assert_eq!(admin.store().get("a_1").expect("store"), None);
    }

    #[test]
    fn addresses_give_the_identifier_of_their_record() {
        for text in [
            "https://catalogue.example.org/records/objects_12",
            "http://127.0.0.1:7453/records/objects_12?lang=en#content",
            "https://catalogue.example.org/v1/records/objects_12.jsonld",
            "/records/objects_12/manifest",
            "oai:catalogue.example.org:objects_12",
        ] {
            assert_eq!(in_address(text).as_deref(), Some("objects_12"), "{text}");
        }
        let digest = in_address("https://x.example/records/objects_1990-3%7Eabc");
        assert_eq!(digest.as_deref(), Some("objects_1990-3~abc"));
        for text in ["1990.3", "objects_12", "https://x.example/entities/agent-1"] {
            assert_eq!(in_address(text), None, "{text}");
        }
    }
}
