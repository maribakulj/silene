//! The assistant: one question a screen, from "where is your catalogue?" to
//! the preview. Every answer is kept as it is given, so that the person can
//! close the page, or go back, and lose nothing.

use super::{
    UPLOADS,
    draft::{Account, Draft, Found, Openness, Step},
    finder,
    looks::{Look, Sample},
    program::Reach,
    state::AdminState,
    view::{Fields, PROOF, Page, Posted, Trouble, go},
};
use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use minijinja::{Value, context};
use serde::Deserialize;
use silene_model::Domain;
use silene_policy::{Field, Policy, Risk};
use silene_sources::{config::Credential, failure::Code};
use std::{
    collections::BTreeSet,
    io::Write,
    path::{Path as FilePath, PathBuf},
    time::Duration,
};

/// The largest file taken from the browser.
const LARGEST_UPLOAD: usize = 4 * 1024 * 1024 * 1024;
/// A look or a reading that ends within this time shows no waiting page.
const PATIENCE: Duration = Duration::from_secs(4);
const MOST_FOLDERS: usize = 500;

pub const TRADES: [Domain; 6] = [
    Domain::Museum,
    Domain::Library,
    Domain::Archive,
    Domain::Photo,
    Domain::Gallery,
    Domain::General,
];

pub fn router() -> Router<AdminState> {
    let sending = post(send).layer(DefaultBodyLimit::max(LARGEST_UPLOAD));
    Router::new()
        .route("/admin/language", get(languages).post(choose_language))
        .route("/admin/new", get(ask_where).merge(sending))
        .route("/admin/folder", get(folders).post(choose_folder))
        .route("/admin/s/{key}", get(resume))
        .route("/admin/s/{key}/again", post(again))
        .route("/admin/s/{key}/drop", post(give_up))
        .route("/admin/s/{key}/account", post(account))
        .route("/admin/s/{key}/internal", post(confirm_internal))
        .route("/admin/s/{key}/letter", get(letter))
        .route("/admin/s/{key}/{step}", get(ask).post(answer))
}

/// The word the settings use.
pub fn trade_name(domain: Domain) -> String {
    let name = serde_json::to_value(domain).unwrap_or_default();
    name.as_str().unwrap_or_default().to_owned()
}

fn trade_of(name: &str) -> Option<Domain> {
    TRADES.into_iter().find(|d| trade_name(*d) == name)
}

// The language.

async fn languages(page: Page) -> Response {
    page.run(|page| page.show("language.html", context!())).await
}

async fn choose_language(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let Some(language) = crate::Language::from_code(fields.get("language")) else {
            return Err(Trouble::Said(StatusCode::BAD_REQUEST, "failed.form"));
        };
        page.admin
            .change(|p| p.language = Some(language.code().to_owned()))?;
        let told = page.admin.0.program.set_language(language);
        told.map_err(Trouble::Told)?;
        // Back to the page the person was reading; never to another site.
        let back = fields.get("back");
        let ours = back.starts_with("/admin") && back != "/admin/language";
        go(if ours { back } else { "/admin" })
    })
    .await
}

// Where the catalogue is.

async fn ask_where(page: Page) -> Response {
    page.run(|page| page.show("where.html", context!(first => page.admin.sources()?.is_empty())))
        .await
}

/// The file, or the address, or the path; the proof comes first.
async fn send(page: Page, mut form: Multipart) -> Response {
    let refuse = |status, key| page.refuse(status, key);
    let mut proven = false;
    let mut typed = String::new();
    let mut file = None;
    loop {
        let mut part = match form.next_field().await {
            Ok(Some(part)) => part,
            Ok(None) => break,
            Err(_) => return refuse(StatusCode::BAD_REQUEST, "failed.upload"),
        };
        let name = part.name().unwrap_or_default().to_owned();
        if name == PROOF {
            proven = page.is_ours(&part.text().await.unwrap_or_default());
            continue;
        }
        if !proven {
            return refuse(StatusCode::FORBIDDEN, "failed.proof");
        }
        match name.as_str() {
            "typed" => typed = part.text().await.unwrap_or_default().trim().to_owned(),
            "file" => {
                let called = part.file_name().unwrap_or_default().to_owned();
                if called.is_empty() {
                    continue;
                }
                let folder = page.admin.0.data.join(UPLOADS);
                let mut incoming = match Incoming::new(&folder, &called) {
                    Ok(incoming) => incoming,
                    Err(_) => return refuse(StatusCode::INSUFFICIENT_STORAGE, "failed.disk"),
                };
                loop {
                    match part.chunk().await {
                        Ok(Some(chunk)) => {
                            if incoming.file.write_all(&chunk).is_err() {
                                return refuse(StatusCode::INSUFFICIENT_STORAGE, "failed.disk");
                            }
                        }
                        Ok(None) => break,
                        Err(_) => return refuse(StatusCode::BAD_REQUEST, "failed.upload"),
                    }
                }
                file = Some(incoming);
            }
            _ => {}
        }
    }
    if !proven {
        return refuse(StatusCode::FORBIDDEN, "failed.proof");
    }
    page.run(move |page| match (file, typed.is_empty()) {
        (Some(file), _) => {
            let key = page.admin.new_key(&file.name)?;
            let place = file.keep(&page.admin.uploads(&key))?;
            let draft = Draft {
                typed: place.0.to_string_lossy().into_owned(),
                file: Some(place.1),
                ..Draft::default()
            };
            page.begin(&key, draft)
        }
        (None, false) => page.begin_with(&typed),
        (None, true) => {
            let first = page.admin.sources()?.is_empty();
            page.show("where.html", context!(first, missing => true))
        }
    })
    .await
}

/// A file being received, gone if it is not kept.
pub struct Incoming {
    pub name: String,
    path: PathBuf,
    pub file: std::fs::File,
    kept: bool,
}

impl Incoming {
    pub fn new(folder: &FilePath, called: &str) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        for n in 0..1000 {
            let path = folder.join(format!("incoming-{n}.part"));
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            match options.open(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
                Ok(file) => {
                    return Ok(Self {
                        name: safe_name(called),
                        path,
                        file,
                        kept: false,
                    });
                }
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }

    /// Puts it in `folder`, under its own name.
    pub fn keep(self, folder: &FilePath) -> std::io::Result<(PathBuf, String)> {
        let name = self.name.clone();
        let to = folder.join(&name);
        self.replace(&to)?;
        Ok((to, name))
    }

    pub fn replace(mut self, to: &FilePath) -> std::io::Result<()> {
        self.file.sync_all()?;
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::rename(&self.path, to)?;
        self.kept = true;
        Ok(())
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        if !self.kept {
            std::fs::remove_file(&self.path).ok();
        }
    }
}

/// The last part of a name, without what a file system or a page could take
/// for something else.
fn safe_name(called: &str) -> String {
    let last = called.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .map(|c| if c.is_alphanumeric() || " .-_()".contains(c) { c } else { '_' })
        .collect();
    let clean = clean.trim_matches([' ', '.']);
    // The end tells what the file is: a name too long loses its beginning.
    let too_many = clean.chars().count().saturating_sub(80);
    let clean: String = clean.chars().skip(too_many).collect();
    if clean.is_empty() { "catalogue".to_owned() } else { clean }
}

impl AdminState {
    /// A short name for a new source, from what the person gave: it is part of
    /// the public address of each record.
    fn new_key(&self, given: &str) -> silene_store::Result<String> {
        let stem = match given.split_once("://") {
            Some((_, rest)) => rest.split('/').next().unwrap_or_default(),
            None => {
                let last = given.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next();
                let last = last.unwrap_or_default();
                last.rsplit_once('.').map_or(last, |(stem, _)| stem)
            }
        };
        let stem = stem.trim_start_matches("www.");
        let mut key = String::new();
        for c in silene_store::fold(stem).chars() {
            if c.is_ascii_alphanumeric() {
                key.push(c);
            } else if !key.is_empty() && !key.ends_with('-') {
                key.push('-');
            }
        }
        key.truncate(24);
        let key = key.trim_matches('-');
        let base = if key.is_empty() { "catalogue" } else { key }.to_owned();
        let mut taken: BTreeSet<String> = self.sources()?.into_keys().collect();
        taken.extend(self.drafts()?.into_iter().map(|d| d.0));
        let free = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") });
        Ok(free.into_iter().find(|k| !taken.contains(k)).unwrap_or(base))
    }
}

// The folders of this computer.

#[derive(Deserialize)]
struct At {
    #[serde(default)]
    at: String,
}

async fn folders(page: Page, Query(At { at }): Query<At>) -> Response {
    page.run(move |page| {
        if !page.admin.0.program.about().desktop {
            return Err(Trouble::missing());
        }
        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let at = if at.is_empty() { home.clone() } else { PathBuf::from(at) };
        let (mut inside, mut files) = (Vec::new(), 0u64);
        let list = std::fs::read_dir(&at);
        let closed = list.is_err();
        for entry in list.into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(about) = entry.metadata() else { continue };
            if name.starts_with('.') || name.starts_with('$') {
                continue;
            }
            if about.is_dir() {
                inside.push(name);
            } else if about.is_file() {
                files += 1;
            }
        }
        inside.sort_by_key(|n| silene_store::fold(n));
        inside.truncate(MOST_FOLDERS);
        let inside: Vec<Value> = inside
            .into_iter()
            .map(|name| context!(path => at.join(&name).to_string_lossy(), name))
            .collect();
        page.show(
            "folder.html",
            context! {
                at => at.to_string_lossy(),
                name => at.file_name().map(|n| n.to_string_lossy().into_owned()),
                above => at.parent().map(|p| p.to_string_lossy().into_owned()),
                home => home.to_string_lossy(),
                inside, files, closed,
            },
        )
    })
    .await
}

async fn choose_folder(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| page.begin_with(fields.get("at"))).await
}

impl Page {
    fn begin_with(&self, typed: &str) -> Result<Response, Trouble> {
        // A path copied from the file manager may come with its quotes.
        let typed = typed.trim_matches(['"', '\'', ' ']);
        let key = self.admin.new_key(typed)?;
        let draft = Draft {
            typed: typed.to_owned(),
            ..Draft::default()
        };
        self.begin(&key, draft)
    }

    fn begin(&self, key: &str, mut draft: Draft) -> Result<Response, Trouble> {
        draft.asks_reach = !self.admin.prefs().reach_chosen;
        self.admin.set_draft(key, &draft)?;
        self.admin.look_a_while(key, PATIENCE)?;
        go(format!("/admin/s/{key}"))
    }

    /// The draft and its records, or the page that says why there are none.
    fn sampled(&self, key: &str) -> Result<Result<(Draft, std::sync::Arc<Sample>), Response>, Trouble> {
        let quick = Duration::from_millis(1500);
        let Some((draft, look)) = self.admin.look_a_while(key, quick)? else {
            return Err(Trouble::missing());
        };
        Ok(match look {
            Look::Ready(sample) => Ok((draft, sample)),
            Look::Waiting(since) => {
                let slow = since > Duration::from_secs(15);
                Err(self.show("waiting.html", context!(key, slow, file => draft.file, typed => draft.typed))?)
            }
            Look::Failed(failure) => Err(self.not_read(key, &draft, failure.code, &failure.detail)?),
            Look::Nothing => Err(self.not_found(key, &draft)?),
        })
    }

    fn not_read(&self, key: &str, draft: &Draft, code: Code, detail: &str) -> Result<Response, Trouble> {
        let secret = draft.source.as_ref().and_then(|s| s.connection.credential.as_ref());
        if secret.is_some() && matches!(code, Code::AccessDenied | Code::MissingSecret | Code::InsecureCredentials) {
            return self.ask_account(key, draft, Some(code));
        }
        self.show(
            "failed.html",
            context! {
                key,
                text => self.code(code),
                code => code.name(),
                detail,
                evidence => draft.evidence,
                software => draft.software,
                again => true,
                is_file => draft.file.is_some(),
            },
        )
    }

    /// The address or the file did not lead to records: what it is, and the
    /// best way on.
    fn not_found(&self, key: &str, draft: &Draft) -> Result<Response, Trouble> {
        match &draft.found {
            Some(Found::NeedsAccount(_)) => self.ask_account(key, draft, None),
            Some(Found::ConfirmInternal) => {
                self.show("internal.html", context!(key, typed => draft.typed))
            }
            found => {
                let code = match found {
                    Some(Found::Nothing(name)) => {
                        Code::ALL.iter().copied().find(|c| c.name() == name)
                    }
                    _ => Some(Code::InterfaceClosed),
                }
                .unwrap_or(Code::NothingFound);
                let id = draft.software_id.as_deref();
                self.show(
                    "failed.html",
                    context! {
                        key,
                        text => self.code(code),
                        code => code.name(),
                        software => draft.software,
                        advice => id.and_then(|id| finder::advice(id, self.language)),
                        letter => id.and_then(|id| finder::letter(id, self.language)),
                        evidence => draft.evidence,
                        is_file => draft.file.is_some(),
                    },
                )
            }
        }
    }

    fn ask_account(&self, key: &str, draft: &Draft, refused: Option<Code>) -> Result<Response, Trouble> {
        let kind = match draft.found {
            Some(Found::NeedsAccount(kind)) => kind,
            _ => draft.account.unwrap_or(Account::Password),
        };
        let id = draft.software_id.as_deref();
        self.show(
            "account.html",
            context! {
                key,
                kind,
                software => draft.software,
                refused => refused.map(|code| self.code(code)),
                letter => id.and_then(|id| finder::letter(id, self.language)),
            },
        )
    }
}

async fn resume(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        if page.admin.draft(&key)?.is_none() && page.admin.source(&key)?.is_some() {
            return go("/admin");
        }
        match page.sampled(&key)? {
            Err(response) => Ok(response),
            Ok((draft, sample)) => {
                let step = draft.next(&sample);
                go(format!("/admin/s/{key}/{}", step.name()))
            }
        }
    })
    .await
}

async fn again(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| {
        page.admin.0.looks.forget(&key);
        if let Some(mut draft) = page.admin.draft(&key)?
            && draft.is_lost()
        {
            draft.found = None;
            page.admin.set_draft(&key, &draft)?;
        }
        page.admin.look_a_while(&key, PATIENCE)?;
        go(format!("/admin/s/{key}"))
    })
    .await
}

async fn give_up(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| {
        page.admin.0.looks.forget(&key);
        let draft = page.admin.draft(&key)?;
        page.admin.drop_draft(&key)?;
        let is_new = page.admin.source(&key)?.is_none();
        if is_new {
            std::fs::remove_dir_all(page.admin.uploads(&key)).ok();
            let source = draft.and_then(|d| d.source);
            if let Some(name) = source.and_then(|s| s.connection.credential) {
                page.admin.0.secrets.forget(&name)?;
            }
        }
        go("/admin")
    })
    .await
}

async fn account(Path(key): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let mut draft = page.admin.draft(&key)?.ok_or_else(Trouble::missing)?;
        let (user, secret) = (fields.some("user"), fields.get("secret").to_owned());
        if let Some(Found::NeedsAccount(kind)) = draft.found {
            draft.account = Some(kind);
        }
        let Some(source) = &mut draft.source else {
            return Err(Trouble::missing());
        };
        let secret = match draft.account {
            Some(Account::Key | Account::UserAndKey) => Credential::Key { user, key: secret },
            _ => Credential::Password {
                user: user.unwrap_or_default(),
                password: secret,
            },
        };
        page.admin.0.secrets.set(&key, secret)?;
        source.connection.credential = Some(key.clone());
        draft.found = Some(Found::Ready);
        draft.examined = false;
        page.admin.set_draft(&key, &draft)?;
        page.admin.0.looks.forget(&key);
        page.admin.look_a_while(&key, PATIENCE)?;
        go(format!("/admin/s/{key}"))
    })
    .await
}

async fn confirm_internal(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| {
        let mut draft = page.admin.draft(&key)?.ok_or_else(Trouble::missing)?;
        draft.internal = true;
        draft.found = None;
        page.admin.set_draft(&key, &draft)?;
        page.admin.look_a_while(&key, PATIENCE)?;
        go(format!("/admin/s/{key}"))
    })
    .await
}

/// The request to send to the vendor or the IT service, as a file.
async fn letter(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let draft = page.admin.draft(&key)?.ok_or_else(Trouble::missing)?;
        let id = draft.software_id.as_deref();
        let text = id
            .and_then(|id| finder::letter(id, page.language))
            .ok_or_else(Trouble::missing)?;
        let headers = [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"silene.txt\""),
        ];
        Ok((headers, text).into_response())
    })
    .await
}

// The questions.

#[derive(Deserialize, Default)]
pub struct Shown {
    #[serde(default)]
    pub n: usize,
    /// Asked from the list of answers: the next page is that list.
    #[serde(default)]
    pub back: Option<String>,
}

async fn ask(
    page: Page,
    Path((key, step)): Path<(String, String)>,
    Query(shown): Query<Shown>,
) -> Response {
    page.run(move |page| {
        let step = Step::from_name(&step).ok_or_else(Trouble::missing)?;
        match page.sampled(&key)? {
            Err(response) => Ok(response),
            Ok((draft, sample)) => page.question(&key, step, &draft, &sample, &shown, None),
        }
    })
    .await
}

/// "Step 2 of 5", and the way back.
fn position(key: &str, step: Step, draft: &Draft, sample: &Sample) -> Value {
    let steps = draft.steps(sample);
    let at = steps.iter().position(|s| *s == step).unwrap_or(0);
    let back = match at.checked_sub(1) {
        Some(before) => format!("/admin/s/{key}/{}", steps[before].name()),
        None => "/admin".to_owned(),
    };
    context!(at => at + 1, of => steps.len(), back)
}

impl Page {
    pub(super) fn question(
        &self,
        key: &str,
        step: Step,
        draft: &Draft,
        sample: &Sample,
        shown: &Shown,
        wrong: Option<&str>,
    ) -> Result<Response, Trouble> {
        let Some(source) = &draft.source else {
            return Err(Trouble::missing());
        };
        let domain = source.domain;
        let policy = &source.policy;
        let changing = self.admin.source(key)?.is_some();
        let n = draft.records.unwrap_or(sample.records.len() as u64);
        let base = context! {
            key,
            step => step.name(),
            position => position(key, step, draft, sample),
            trade => trade_name(domain),
            name => source.name,
            software => draft.software,
            file => draft.file,
            exact => sample.whole || draft.records.is_some(),
            records => n,
            changing,
            wrong => wrong.map(|w| self.say(w)),
            first_time => draft.done.is_empty(),
        };
        let content = match step {
            Step::Trade => context! {
                trades => TRADES.map(trade_name),
                chosen => draft.done.contains(&Step::Trade).then(|| trade_name(domain)),
            },
            Step::Collections => {
                let sets = &source.connection.options.sets;
                let shelves = draft.shelves(sample);
                let all = sets.is_empty() && policy.collections.is_none();
                let list: Vec<Value> = shelves
                    .iter()
                    .map(|shelf| {
                        let on = all
                            || shelf.key.as_ref().is_some_and(|k| sets.contains(k))
                            || policy.collections.as_ref().is_some_and(|c| c.contains(&shelf.label));
                        context! {
                            id => shelf.key.as_ref().unwrap_or(&shelf.label),
                            label => shelf.label,
                            count => shelf.count,
                            on,
                        }
                    })
                    .collect();
                context!(shelves => list)
            }
            Step::Columns => finder::columns_page(self, source, sample),
            Step::Fields => self.fields_page(policy, domain, sample),
            Step::Sensitive => {
                let list: Vec<Value> = sample
                    .fields
                    .iter()
                    .filter(|f| policy.allows(&f.field) && f.field.risk(domain) == Risk::Sensitive)
                    .map(|f| self.field_row(f, policy, domain))
                    .collect();
                context!(fields => list, confirmed => draft.done.contains(&Step::Sensitive))
            }
            Step::Allowed => context! {
                unknown => sample.unknown,
                yes => policy.unknown_visibility_is_public && draft.done.contains(&Step::Allowed),
                no => draft.open == Openness::No,
            },
            Step::Reach => {
                let about = self.admin.0.program.about();
                let name = &self.admin.prefs().site.name;
                context! {
                    site => if name.is_empty() { &source.name } else { name },
                    guessed => name.is_empty() && !source.name.is_empty(),
                    network => about.reach == Reach::Network,
                    chosen => draft.done.contains(&Step::Reach),
                }
            }
            Step::Preview => self.preview(key, draft, sample, shown.n)?,
        };
        let name = format!("{}.html", step.name());
        self.show(&name, context!(..content, ..base))
    }

    pub(super) fn field_label(&self, field: &Field, domain: Domain) -> String {
        match field {
            Field::Extra(name) => name.clone(),
            _ => self.term(&format!("field.{}", field.name()), domain),
        }
    }

    fn field_row(&self, present: &super::looks::Present, policy: &Policy, domain: Domain) -> Value {
        let field = &present.field;
        let why = match (field.risk(domain), field) {
            (Risk::Safe, _) => None,
            (_, Field::Extra(_)) => Some(self.say("why.extra")),
            _ => Some(self.term(&format!("why.{}", field.name()), domain)),
        };
        context! {
            name => field.name(),
            label => self.field_label(field, domain),
            count => present.count,
            examples => present.examples.iter().map(|e| short(e, 120)).collect::<Vec<_>>(),
            on => policy.allows(field),
            sensitive => field.risk(domain) == Risk::Sensitive,
            why,
        }
    }

    fn fields_page(&self, policy: &Policy, domain: Domain, sample: &Sample) -> Value {
        let of = |risk: Risk| -> Vec<Value> {
            sample
                .fields
                .iter()
                .filter(|f| f.field.risk(domain) == risk)
                .map(|f| self.field_row(f, policy, domain))
                .collect()
        };
        // Those no record looked at holds: the others may.
        let absent: Vec<Value> = Field::all()
            .into_iter()
            .filter(|f| f.risk(domain) != Risk::Sensitive)
            .filter(|f| !sample.fields.iter().any(|p| p.field == *f))
            .map(|f| context!(name => f.name(), label => self.field_label(&f, domain), on => policy.allows(&f)))
            .collect();
        context! {
            safe => of(Risk::Safe),
            review => of(Risk::Review),
            sensitive => of(Risk::Sensitive),
            absent,
            looked => sample.records.len(),
        }
    }
}

/// The beginning of a long text.
pub fn short(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let cut: String = text.chars().take(most).collect();
    format!("{}…", cut.trim_end())
}

async fn answer(
    Path((key, step)): Path<(String, String)>,
    Query(shown): Query<Shown>,
    Posted { page, fields }: Posted,
) -> Response {
    page.run(move |page| {
        let step = Step::from_name(&step).ok_or_else(Trouble::missing)?;
        let (mut draft, sample) = match page.sampled(&key)? {
            Err(response) => return Ok(response),
            Ok(found) => found,
        };
        if let Some(wrong) = page.take_answer(step, &mut draft, &sample, &fields)? {
            return page.question(&key, step, &draft, &sample, &shown, Some(wrong));
        }
        draft.answer(step);
        page.admin.set_draft(&key, &draft)?;
        // The answer may change how the records are read.
        match page.sampled(&key)? {
            Err(_) => go(format!("/admin/s/{key}")),
            Ok((draft, sample)) => go(format!("/admin/s/{key}/{}", draft.next(&sample).name())),
        }
    })
    .await
}

impl Page {
    /// Writes an answer in the draft. `Some`: why it cannot be taken.
    fn take_answer(
        &self,
        step: Step,
        draft: &mut Draft,
        sample: &Sample,
        fields: &Fields,
    ) -> Result<Option<&'static str>, Trouble> {
        let shelves = draft.shelves(sample);
        let Some(source) = &mut draft.source else {
            return Err(Trouble::missing());
        };
        let policy = &mut source.policy;
        match step {
            Step::Trade => {
                let Some(domain) = trade_of(fields.get("trade")) else {
                    return Ok(Some("trade.missing"));
                };
                finder::set_trade(source, domain);
            }
            Step::Collections => {
                let chosen: BTreeSet<&str> = fields.all("shelf").collect();
                let is_chosen = |id: &str| chosen.contains(id);
                let picked: Vec<_> = shelves
                    .iter()
                    .filter(|s| is_chosen(s.key.as_ref().unwrap_or(&s.label)))
                    .collect();
                if picked.is_empty() {
                    return Ok(Some("collections.missing"));
                }
                // All of them: the collections to come too.
                let all = picked.len() == shelves.len();
                source.connection.options.sets = picked
                    .iter()
                    .filter(|_| !all)
                    .filter_map(|s| s.key.clone())
                    .collect();
                let by_label = shelves.iter().all(|s| s.key.is_none());
                policy.collections = (by_label && !all)
                    .then(|| picked.iter().map(|s| s.label.clone()).collect());
            }
            Step::Columns => finder::take_columns(source, fields),
            Step::Fields => {
                let mut chosen: BTreeSet<Field> =
                    fields.all("field").filter_map(Field::from_name).collect();
                // What the page did not show was not refused.
                chosen.extend(policy.fields.iter().filter(|f| matches!(f, Field::Extra(_))).cloned().filter(
                    |f| !sample.fields.iter().any(|p| p.field == *f),
                ));
                if chosen.is_empty() {
                    return Ok(Some("fields.missing"));
                }
                policy.fields = chosen;
            }
            Step::Sensitive => {
                let confirmed: BTreeSet<Field> =
                    fields.all("field").filter_map(Field::from_name).collect();
                let domain = source.domain;
                policy.fields.retain(|f| {
                    f.risk(domain) != Risk::Sensitive || confirmed.contains(f)
                });
            }
            Step::Allowed => {
                let yes = fields.get("allowed") == "yes";
                policy.unknown_visibility_is_public = yes;
                if !yes {
                    draft.open = Openness::No;
                    return Ok(Some("allowed.stopped"));
                }
                draft.open = Openness::Ask;
            }
            Step::Reach => {
                let Some(name) = fields.some("site") else {
                    return Ok(Some("reach.missing_name"));
                };
                let reach = match fields.get("reach") {
                    "computer" => Reach::Computer,
                    "network" => Reach::Network,
                    _ if !self.admin.0.program.about().desktop => Reach::Network,
                    _ => return Ok(Some("reach.missing")),
                };
                self.admin
                    .0
                    .program
                    .set_reach(reach)
                    .map_err(Trouble::Told)?;
                self.admin.change(|p| {
                    p.site.name = short(&name, 200);
                    p.reach_chosen = true;
                })?;
            }
            Step::Preview => {}
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_files_are_harmless() {
        assert_eq!(safe_name("C:\\Users\\Anne\\objets d'art.csv"), "objets d_art.csv");
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("<b>.xlsx"), "_b_.xlsx");
        assert_eq!(safe_name(".."), "catalogue");
        assert!(safe_name(&format!("{}.csv", "é".repeat(300))).ends_with(".csv"));
    }
}
