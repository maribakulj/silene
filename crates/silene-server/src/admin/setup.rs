//! The assistant: one question a screen, from "where is your catalogue?" to
//! the preview. Every answer is kept as it is given, so that the person can
//! close the page, or go back, and lose nothing.

use super::{
    UPLOADS, columns,
    draft::{Account, Draft, Found, Openness, Step},
    finder,
    looks::{Look, Sample},
    program::Reach,
    state::AdminState,
    view::{Fields, PROOF, Page, Posted, Trouble, go, name_of},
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
use silene_sources::{
    config::{Credential, Part, Source},
    failure::{Code, Failure},
    files::located,
    guidance,
    sync::Request,
};
use std::{
    collections::BTreeSet,
    io::Write,
    path::{Path as FilePath, PathBuf},
    time::Duration,
};

/// The largest file taken from the browser.
pub const LARGEST_UPLOAD: usize = 4 * 1024 * 1024 * 1024;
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

/// A page shows what it waits for soon; an answer given is not lost because
/// Silene was closed in between and has to look again.
const QUICK: Duration = Duration::from_millis(1500);
const PATIENT: Duration = Duration::from_secs(60);

pub fn router() -> Router<AdminState> {
    let sending = post(send).layer(DefaultBodyLimit::max(LARGEST_UPLOAD));
    Router::new()
        .route("/admin/language", get(languages).post(choose_language))
        .route("/admin/new", get(ask_where).merge(sending))
        .route("/admin/folder", get(folders).post(choose_folder))
        .route("/admin/s/{key}", get(resume))
        .route("/admin/s/{key}/again", post(again))
        .route("/admin/s/{key}/drop", post(give_up))
        .route("/admin/s/{key}/account", get(ask_for_account).post(account))
        .route("/admin/s/{key}/internal", post(confirm_internal))
        .route("/admin/s/{key}/choose", post(choose))
        .route("/admin/s/{key}/letter", get(letter))
        .route("/admin/s/{key}/picture/{n}", get(picture))
        .route("/admin/s/{key}/{step}", get(ask).post(answer))
}

fn trade_of(name: &str) -> Option<Domain> {
    TRADES.into_iter().find(|d| name_of(*d) == name)
}

// The language.

async fn languages(page: Page) -> Response {
    page.run(|page| page.show("language.html", context!()))
        .await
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

/// The catalogue is that of a source in force, which has moved.
#[derive(Deserialize)]
struct Moving {
    #[serde(default)]
    instead: Option<String>,
}

async fn ask_where(page: Page, Query(Moving { instead }): Query<Moving>) -> Response {
    page.run(|page| page.where_is(instead, false)).await
}

/// What a form with a file in it gave.
#[derive(Default)]
pub struct Received {
    pub fields: Fields,
    pub file: Option<Incoming>,
}

/// Reads such a form as it comes; the proof is its first field.
pub async fn receive(page: &Page, mut form: Multipart) -> Result<Received, Response> {
    let refuse = |status, key| page.refuse(status, key);
    let cut = |_| refuse(StatusCode::BAD_REQUEST, "failed.upload");
    let no_room = |_| refuse(StatusCode::INSUFFICIENT_STORAGE, "failed.disk");
    let mut out = Received::default();
    let mut proven = false;
    while let Some(mut part) = form.next_field().await.map_err(cut)? {
        let name = part.name().unwrap_or_default().to_owned();
        if !proven {
            proven = name == PROOF && page.is_ours(&part.text().await.map_err(cut)?);
            if !proven {
                break;
            }
            continue;
        }
        let called = part.file_name().map(str::to_owned);
        match called {
            None => out.fields.0.push((name, part.text().await.map_err(cut)?)),
            // No file was chosen.
            Some(called) if called.is_empty() => {}
            Some(called) => {
                let folder = page.admin.0.data.join(UPLOADS);
                let mut incoming = Incoming::new(&folder, &called).map_err(no_room)?;
                while let Some(chunk) = part.chunk().await.map_err(cut)? {
                    incoming.file.write_all(&chunk).map_err(no_room)?;
                }
                out.file = Some(incoming);
            }
        }
    }
    if proven {
        Ok(out)
    } else {
        Err(refuse(StatusCode::FORBIDDEN, "failed.proof"))
    }
}

async fn send(page: Page, form: Multipart) -> Response {
    let Received { fields, file } = match receive(&page, form).await {
        Ok(received) => received,
        Err(response) => return response,
    };
    page.run(move |page| {
        let instead = fields.some("instead");
        if let Some(mut file) = file {
            let key = page.key_for(instead, &file.name)?;
            let folder = page.admin.uploads(&key);
            let kept = page.admin.source(&key)?;
            if kept.is_some_and(|kept| kept.own_file() == Some(&file.name)) {
                // The one in force is read until this one is published.
                let (stem, end) = file.name.rsplit_once('.').unwrap_or((&file.name, ""));
                file.name = safe_name(&format!("{stem} 2.{end}"));
            }
            let (place, name) = file.keep(&folder)?;
            let draft = Draft {
                typed: place.to_string_lossy().into_owned(),
                file: Some(name),
                ..Draft::default()
            };
            return page.begin(&key, draft);
        }
        if let Some(typed) = fields.some("typed") {
            return page.begin_with(&typed, instead);
        }
        page.where_is(instead, true)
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
pub(super) fn safe_name(called: &str) -> String {
    let last = called.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " .-_()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean.trim_matches([' ', '.']);
    // The end tells what the file is: a name too long loses its beginning.
    let too_many = clean.chars().count().saturating_sub(80);
    let clean: String = clean.chars().skip(too_many).collect();
    let clean = clean.trim_start_matches([' ', '.']);
    if clean.is_empty() {
        "catalogue".to_owned()
    } else {
        clean.to_owned()
    }
}

impl AdminState {
    /// A short name for a new source, from what the person gave: it is part of
    /// the public address of each record.
    fn new_key(&self, given: &str) -> silene_store::Result<String> {
        let stem = match given.split_once("://") {
            Some((_, rest)) => rest.split('/').next().unwrap_or_default(),
            None => {
                let last = given
                    .trim_end_matches(['/', '\\'])
                    .rsplit(['/', '\\'])
                    .next();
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
        let free = (1..).map(|n| {
            if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            }
        });
        Ok(free
            .into_iter()
            .find(|k| !taken.contains(k))
            .unwrap_or(base))
    }
}

// The folders of this computer.

#[derive(Deserialize)]
struct At {
    #[serde(default)]
    at: String,
    #[serde(default)]
    instead: String,
}

async fn folders(page: Page, Query(At { at, instead }): Query<At>) -> Response {
    page.run(move |page| {
        let about = page.admin.0.program.about();
        let named = (!about.desktop).then_some(&*about.folders);
        let home = match named {
            None => std::env::home_dir().unwrap_or_else(|| PathBuf::from("/")),
            Some([only]) => only.clone(),
            Some(named) if at.is_empty() => {
                let named: Vec<String> = named
                    .iter()
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect();
                return page.show("server_folders.html", context!(named, instead));
            }
            Some(_) => PathBuf::new(),
        };
        let at = if at.is_empty() {
            home.clone()
        } else {
            PathBuf::from(at)
        };
        let closed = |found: Result<_, Failure>| {
            found.is_err_and(|failure| failure.code == Code::FolderNotNamed)
        };
        if closed(located(&at, named)) {
            return Err(Trouble::missing());
        }
        let above = at.parent().filter(|p| !closed(located(p, named)));
        let (mut inside, mut files) = (Vec::new(), 0u64);
        let list = std::fs::read_dir(&at);
        let closed = list.is_err();
        for entry in list.into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(about) = entry.metadata() else {
                continue;
            };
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
                above => above.map(FilePath::to_string_lossy),
                home => home.to_string_lossy(),
                inside, files, closed, instead,
            },
        )
    })
    .await
}

async fn choose_folder(Posted { page, fields }: Posted) -> Response {
    page.run(move |page| page.begin_with(fields.get("at"), fields.some("instead")))
        .await
}

impl Page {
    fn where_is(&self, instead: Option<String>, missing: bool) -> Result<Response, Trouble> {
        let first = self.admin.sources()?.is_empty();
        self.show("where.html", context!(first, instead, missing))
    }

    /// Records keep their public addresses under the key of their source.
    fn key_for(&self, instead: Option<String>, given: &str) -> Result<String, Trouble> {
        let Some(key) = instead else {
            return Ok(self.admin.new_key(given)?);
        };
        self.admin.source(&key)?.ok_or_else(Trouble::missing)?;
        self.admin.0.looks.forget(&key);
        Ok(key)
    }

    fn begin_with(&self, typed: &str, instead: Option<String>) -> Result<Response, Trouble> {
        // A path copied from the file manager may come with its quotes.
        let typed = typed.trim_matches(['"', '\'', ' ']);
        let key = self.key_for(instead, typed)?;
        let draft = Draft {
            typed: typed.to_owned(),
            ..Draft::default()
        };
        self.begin(&key, draft)
    }

    fn begin(&self, key: &str, mut draft: Draft) -> Result<Response, Trouble> {
        draft.asks_reach = !self.admin.prefs().reach_chosen && self.admin.source(key)?.is_none();
        self.admin.set_draft(key, &draft)?;
        self.admin.look_a_while(key, PATIENCE)?;
        go(format!("/admin/s/{key}"))
    }

    /// The draft and its records, or the page that says why there are none.
    fn sampled(
        &self,
        key: &str,
        patience: Duration,
    ) -> Result<Result<(Draft, std::sync::Arc<Sample>), Response>, Trouble> {
        let Some((draft, look)) = self.admin.look_a_while(key, patience)? else {
            return Err(Trouble::missing());
        };
        Ok(match look {
            Look::Ready(sample) => Ok((draft, sample)),
            Look::Waiting(since) => {
                let slow = since > Duration::from_secs(15);
                Err(self.show(
                    "waiting.html",
                    context!(key, slow, file => draft.file, typed => draft.typed),
                )?)
            }
            Look::Failed(failure) => {
                Err(self.not_read(key, &draft, failure.code, &failure.detail)?)
            }
            Look::Nothing => Err(self.not_found(key, &draft)?),
        })
    }

    fn not_read(
        &self,
        key: &str,
        draft: &Draft,
        code: Code,
        detail: &str,
    ) -> Result<Response, Trouble> {
        let secret = draft
            .source
            .as_ref()
            .and_then(|s| s.connection.credential.as_ref());
        let about_account = matches!(
            code,
            Code::AccessDenied | Code::MissingSecret | Code::InsecureCredentials
        );
        let has_one = secret.is_some() || draft.account.is_some() || code == Code::MissingSecret;
        if about_account && has_one {
            // A configuration comes without it: nothing was refused yet.
            return self.ask_account(key, draft, secret.map(|_| code));
        }
        self.show(
            "failed.html",
            context! {
                key,
                text => self.code(code),
                code => code.name(),
                detail,
                evidence => &draft.evidence,
                software => &draft.software,
                again => true,
                is_file => FilePath::new(&draft.typed).is_absolute(),
            },
        )
    }

    /// The address or the file did not lead to records: what it is, and the
    /// best way on.
    fn not_found(&self, key: &str, draft: &Draft) -> Result<Response, Trouble> {
        match &draft.found {
            Some(Found::NeedsAccount(_)) => self.ask_account(key, draft, None),
            Some(Found::Choose) => {
                let shelves: Vec<Value> = draft
                    .shelves
                    .iter()
                    .map(|s| context!(key => &s.key, label => &s.label, count => s.count))
                    .collect();
                self.show(
                    "choose.html",
                    context!(key, software => &draft.software, shelves),
                )
            }
            Some(Found::ConfirmInternal) => {
                self.show("internal.html", context!(key, typed => &draft.typed))
            }
            Some(Found::ConfirmImported) => {
                self.show("internal.html", context!(key, imported => &draft.typed))
            }
            Some(Found::Nothing(code))
                if code == Code::Moved.name() && draft.elsewhere.is_some() =>
            {
                self.show("internal.html", context!(key, moved => &draft.elsewhere))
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
                let guidance = finder::guidance(draft, self.language);
                let steps = |steps: Vec<guidance::Step>| -> Vec<&str> {
                    steps.iter().map(|s| s.text).collect()
                };
                self.show(
                    "failed.html",
                    context! {
                        key,
                        text => self.code(code),
                        source => guidance.open.first().or(guidance.export.first()).map(|s| s.source),
                        open => steps(guidance.open),
                        export => steps(guidance.export),
                        code => code.name(),
                        software => &draft.software,
                        advice => id.and_then(|id| finder::advice(id, self.language)),
                        letter => guidance.ask,
                        evidence => &draft.evidence,
                        is_file => FilePath::new(&draft.typed).is_absolute(),
                        // Slower, but safe: each record's public page is looked at.
                        checked => code == Code::UnsafeVersion && draft.source.is_some(),
                    },
                )
            }
        }
    }

    fn ask_account(
        &self,
        key: &str,
        draft: &Draft,
        refused: Option<Code>,
    ) -> Result<Response, Trouble> {
        let kind = match draft.found {
            Some(Found::NeedsAccount(kind)) => kind,
            _ => draft.account.unwrap_or(Account::Password),
        };
        self.show(
            "account.html",
            context! {
                key,
                kind => name_of(kind),
                software => &draft.software,
                address => draft.source.as_ref().map(|s| &s.connection.address),
                refused => refused.map(|code| self.code(code)),
                letter => finder::guidance(draft, self.language).ask,
                changing => self.admin.source(key)?.is_some(),
            },
        )
    }
}

async fn ask_for_account(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        let draft = page.admin.drafted(&key)?;
        page.ask_account(&key, &draft, None)
    })
    .await
}

async fn resume(page: Page, Path(key): Path<String>) -> Response {
    page.run(move |page| {
        if page.admin.draft(&key)?.is_none() && page.admin.source(&key)?.is_some() {
            return go("/admin");
        }
        match page.sampled(&key, QUICK)? {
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
        page.admin.0.secrets.forget(&awaited(&key))?;
        page.admin.drop_other_files(&key)?;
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

/// The name of an account that is tried while another is in force.
fn awaited(key: &str) -> String {
    format!("{key}.new")
}

impl AdminState {
    /// The account that was tried is now that of the source.
    pub(super) fn settle_account(&self, source: &mut Source) -> std::io::Result<()> {
        let (key, secrets) = (&source.key, &self.0.secrets);
        let named = &mut source.connection.credential;
        if named.as_ref() == Some(&awaited(key)) {
            secrets.rename(&awaited(key), key)?;
            *named = Some(key.clone());
        } else if named.is_none() {
            secrets.forget(key)?;
        }
        Ok(())
    }

    /// Only the file of the source in force stays.
    pub(super) fn drop_other_files(&self, key: &str) -> silene_store::Result<()> {
        let Some(kept) = self.source(key)? else {
            return Ok(());
        };
        let sent = std::fs::read_dir(self.uploads(key));
        for file in sent.into_iter().flatten().flatten() {
            if file.path().is_file() && file.file_name().to_str() != kept.own_file() {
                std::fs::remove_file(file.path()).ok();
            }
        }
        Ok(())
    }
}

async fn account(Path(key): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let mut draft = page.admin.drafted(&key)?;
        let old = page.admin.source(&key)?.map(|kept| kept.source);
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
        let address = &source.connection.address;
        // The one in force is used until this one is accepted.
        let name = old.as_ref().map_or_else(|| key.clone(), |_| awaited(&key));
        page.admin.0.secrets.set(&name, address, secret)?;
        source.connection.credential = Some(name);
        let nothing_else = old.is_some_and(|old| {
            let mut same = source.clone();
            same.connection
                .credential
                .clone_from(&old.connection.credential);
            same == old
        });
        draft.found = Some(Found::Ready);
        page.admin.set_draft(&key, &draft)?;
        page.admin.0.looks.forget(&key);
        let seen = page.admin.look_a_while(&key, PATIENCE)?;
        if nothing_else && matches!(seen, Some((_, Look::Ready(_)))) {
            page.put(&key, draft, Request::default())?;
            return go("/admin");
        }
        go(format!("/admin/s/{key}"))
    })
    .await
}

async fn confirm_internal(Path(key): Path<String>, Posted { page, .. }: Posted) -> Response {
    page.run(move |page| {
        let mut draft = page.admin.draft(&key)?.ok_or_else(Trouble::missing)?;
        let imported = draft.found == Some(Found::ConfirmImported);
        draft.found = imported.then_some(Found::Ready);
        match draft.elsewhere.take() {
            _ if imported => {}
            Some(address) => draft.typed = address,
            None => draft.internal = true,
        }
        page.admin.set_draft(&key, &draft)?;
        page.admin.look_a_while(&key, PATIENCE)?;
        go(format!("/admin/s/{key}"))
    })
    .await
}

/// The one collection to read; or, without any, the slower and safer way.
async fn choose(Path(key): Path<String>, Posted { page, fields }: Posted) -> Response {
    page.run(move |page| {
        let mut draft = page.admin.draft(&key)?.ok_or_else(Trouble::missing)?;
        let source = draft.source.as_mut().ok_or_else(Trouble::missing)?;
        source.connection.options.sets = fields.some("shelf").into_iter().collect();
        draft.found = Some(Found::Ready);
        draft.open = Openness::Ask;
        draft.examined = false;
        draft.done.insert(Step::Collections);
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
        let text = finder::guidance(&draft, page.language).ask;
        let text = text.ok_or_else(Trouble::missing)?;
        let headers = [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"silene.txt\"",
            ),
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
}

async fn ask(
    page: Page,
    Path((key, step)): Path<(String, String)>,
    Query(shown): Query<Shown>,
) -> Response {
    page.run(move |page| {
        let step = Step::from_name(&step).ok_or_else(Trouble::missing)?;
        match page.sampled(&key, QUICK)? {
            Err(response) => Ok(response),
            // The preview shows what every answer makes of the catalogue.
            Ok((draft, sample)) if step == Step::Preview && draft.next(&sample) != step => {
                go(format!("/admin/s/{key}/{}", draft.next(&sample).name()))
            }
            Ok((draft, sample)) => page.question(&key, step, &draft, &sample, &shown, None),
        }
    })
    .await
}

/// "Step 2 of 5", and the way back.
fn position(key: &str, step: Step, draft: &Draft, sample: &Sample, changing: bool) -> Value {
    let steps = draft.steps(sample);
    let at = steps.iter().position(|s| *s == step).unwrap_or(0);
    let back = match at.checked_sub(1) {
        _ if changing => format!("/admin/s/{key}/review"),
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
            position => position(key, step, draft, sample, changing),
            trade => name_of(domain),
            name => &source.name,
            software => &draft.software,
            certified => finder::certified(draft),
            file => &draft.file,
            exact => sample.whole || draft.records.is_some(),
            records => n,
            changing,
            wrong => wrong.map(|w| self.say(w)),
            first_time => draft.done.is_empty(),
        };
        let content = match step {
            Step::Trade => context! {
                trades => TRADES.map(name_of),
                chosen => draft.done.contains(&Step::Trade).then(|| name_of(domain)),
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
                            || policy
                                .collections
                                .as_ref()
                                .is_some_and(|c| c.contains(&shelf.label));
                        context! {
                            id => shelf.key.as_ref().unwrap_or(&shelf.label),
                            label => &shelf.label,
                            count => shelf.count,
                            on,
                        }
                    })
                    .collect();
                context!(shelves => list)
            }
            Step::Columns => self.columns_page(draft, &sample.rows),
            Step::People => {
                let words = draft.ties(sample).into_iter();
                let words: Vec<Value> = words
                    .map(|(word, records)| {
                        let part = source.connection.options.parts.get(&word);
                        let names = sample.ties.get(&word).map(|t| t.names.join(" · "));
                        context!(word, records, names, part => part.map(name_of))
                    })
                    .collect();
                let own = |f: &Field| self.field_label(f, domain);
                context! {
                    words,
                    makers => own(&Field::Makers),
                    publishers => own(&Field::Publishers),
                }
            }
            Step::Fields => self.fields_page(policy, domain, sample),
            Step::Sensitive => {
                let list: Vec<Value> = sample
                    .fields
                    .iter()
                    .filter(|f| policy.allows(&f.field) && f.field.risk(domain) == Risk::Sensitive)
                    .map(|f| self.field_row(f, policy, domain, sample))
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

    fn field_row(
        &self,
        present: &super::looks::Present,
        policy: &Policy,
        domain: Domain,
        sample: &Sample,
    ) -> Value {
        let field = &present.field;
        let pictures = match field {
            Field::Images => sample.pictures.len().min(3),
            _ => 0,
        };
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
            pictures,
        }
    }

    fn fields_page(&self, policy: &Policy, domain: Domain, sample: &Sample) -> Value {
        let of = |risk: Risk| -> Vec<Value> {
            sample
                .fields
                .iter()
                .filter(|f| f.field.risk(domain) == risk)
                .map(|f| self.field_row(f, policy, domain, sample))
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

/// A photograph of the person's own, for the private pages.
async fn picture(page: Page, Path((key, n)): Path<(String, usize)>) -> Response {
    page.run(move |page| {
        let Ok((_, sample)) = page.sampled(&key, QUICK)? else {
            return Err(Trouble::missing());
        };
        let bytes = sample
            .pictures
            .values()
            .nth(n)
            .ok_or_else(Trouble::missing)?;
        Ok(([(header::CONTENT_TYPE, "image/jpeg")], bytes.clone()).into_response())
    })
    .await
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
        let (mut draft, sample) = match page.sampled(&key, PATIENT)? {
            Err(response) => return Ok(response),
            Ok(found) => found,
        };
        if let Some(wrong) = page.take_answer(step, &mut draft, &sample, &fields)? {
            return page.question(&key, step, &draft, &sample, &shown, Some(wrong));
        }
        draft.answer(step);
        page.admin.set_draft(&key, &draft)?;
        // The answer may change how the records are read.
        match page.sampled(&key, QUICK)? {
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
                draft.set_trade(domain, &sample.rows);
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
                policy.collections =
                    (by_label && !all).then(|| picked.iter().map(|s| s.label.clone()).collect());
            }
            Step::Columns => return Ok(columns::take(draft, fields, &sample.rows)),
            Step::People => {
                for (word, part) in fields.all("word").zip(fields.all("part")) {
                    let part = match part {
                        "author" => Part::Author,
                        "contributor" => Part::Contributor,
                        "publisher" => Part::Publisher,
                        _ => Part::Hidden,
                    };
                    let parts = &mut source.connection.options.parts;
                    parts.insert(word.to_owned(), part);
                }
            }
            Step::Fields => {
                let mut chosen: BTreeSet<Field> =
                    fields.all("field").filter_map(Field::from_name).collect();
                // What the page did not show was not refused.
                chosen.extend(
                    policy
                        .fields
                        .iter()
                        .filter(|f| matches!(f, Field::Extra(_)))
                        .filter(|f| !sample.fields.iter().any(|p| p.field == **f))
                        .cloned(),
                );
                if chosen.is_empty() {
                    return Ok(Some("fields.missing"));
                }
                policy.fields = chosen;
            }
            Step::Sensitive => {
                let confirmed: BTreeSet<Field> =
                    fields.all("field").filter_map(Field::from_name).collect();
                let domain = source.domain;
                policy
                    .fields
                    .retain(|f| f.risk(domain) != Risk::Sensitive || confirmed.contains(f));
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
        assert_eq!(
            safe_name("C:\\Users\\Anne\\objets d'art.csv"),
            "objets d_art.csv"
        );
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("<b>.xlsx"), "_b_.xlsx");
        assert_eq!(safe_name(".."), "catalogue");
        assert!(safe_name(&format!("{}.csv", "é".repeat(300))).ends_with(".csv"));
        // The same once more: a file is only found again by a safe name.
        let cut = safe_name(&format!("{} {}.csv", "a".repeat(20), "b".repeat(75)));
        assert_eq!(safe_name(&cut), cut);
    }
}
