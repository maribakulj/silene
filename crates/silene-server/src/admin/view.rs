//! How a private page is asked for and drawn: the language, the forms and
//! their proof, the templates, and what is said when something fails.

use super::{state::AdminState, words};
use crate::Language;
use axum::{
    body::Bytes,
    extract::{FromRequest, FromRequestParts, Request},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{Html, IntoResponse, Redirect, Response},
};
use minijinja::{
    Environment, Error, ErrorKind, UndefinedBehavior, Value, context,
    value::{Kwargs, ValueKind},
};
use serde::Serialize;
use silene_sources::failure::{Code, Failure, Lang};
use std::{collections::BTreeMap, convert::Infallible, sync::LazyLock};

pub const PROOF: &str = "proof";
const LARGEST_FORM: usize = 2 * 1024 * 1024;

macro_rules! templates {
    ($($name:literal),* $(,)?) => {
        pub(super) const TEMPLATES: &[(&str, &str)] =
            &[$(($name, include_str!(concat!("templates/", $name)))),*];
    };
}

templates!(
    "access.html",
    "account.html",
    "allowed.html",
    "at_login.html",
    "base.html",
    "choose.html",
    "collections.html",
    "column_choice.html",
    "column_list.html",
    "column_value.html",
    "columns.html",
    "configuration.html",
    "dashboard.html",
    "done.html",
    "expert.html",
    "expert_source.html",
    "failed.html",
    "field.html",
    "fields.html",
    "folder.html",
    "former.html",
    "found.html",
    "hidden.html",
    "hide.html",
    "history.html",
    "internal.html",
    "language.html",
    "links.html",
    "links_list.html",
    "links_pending.html",
    "links_term.html",
    "log.html",
    "looked.html",
    "lost.html",
    "maintenance.html",
    "message.html",
    "network.html",
    "online.html",
    "online_desktop.html",
    "online_enter.html",
    "origin.html",
    "people.html",
    "preview.html",
    "progress.html",
    "proof.html",
    "reach.html",
    "remove.html",
    "replace.html",
    "replaced.html",
    "restored.html",
    "server_folders.html",
    "review.html",
    "sensitive.html",
    "step.html",
    "switch.html",
    "targets.html",
    "trade.html",
    "waiting.html",
    "where.html",
);

/// The word that stands for a plain enum in the settings, and in the pages.
pub fn name_of(value: impl serde::Serialize) -> String {
    let name = serde_json::to_value(value).unwrap_or_default();
    name.as_str().unwrap_or_default().to_owned()
}

/// Digits by groups of three: "1 234", "1,234".
pub fn number(language: Language, n: u64) -> String {
    let digits = n.to_string();
    let separator = match language {
        Language::French => '\u{202F}',
        Language::English => ',',
    };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(c);
    }
    out
}

/// The text `key`, its `{names}` replaced. When `n` is given, `key.one` and
/// `key.many` are looked for; French counts zero like one.
pub fn say(language: Language, key: &str, values: &[(&str, String)]) -> String {
    let n = values
        .iter()
        .find(|v| v.0 == "n")
        .and_then(|v| v.1.parse::<u64>().ok());
    let text = n
        .and_then(|n| {
            let single = n == 1 || (n == 0 && language == Language::French);
            words::find(
                language,
                &format!("{key}.{}", if single { "one" } else { "many" }),
            )
        })
        .or_else(|| words::find(language, key));
    let Some(text) = text else {
        // A missing text is a mistake of ours: the tests look for the mark.
        tracing::error!(key, "no such text");
        return format!("⟦{key}⟧");
    };
    let mut out = text.to_owned();
    for (name, value) in values {
        let shown = match n {
            Some(n) if *name == "n" => number(language, n),
            _ => value.clone(),
        };
        out = out.replace(&format!("{{{name}}}"), &shown);
    }
    out
}

fn environment() -> Environment<'static> {
    let mut environment = Environment::new();
    environment.set_undefined_behavior(UndefinedBehavior::Chainable);
    for (name, source) in TEMPLATES {
        if let Err(error) = environment.add_template(name, source) {
            tracing::error!(%error, name, "a page template is broken");
        }
    }
    environment
}

static ENVIRONMENT: LazyLock<Environment<'static>> = LazyLock::new(environment);

/// Changes with the style and the script, so that a browser never mixes two
/// versions.
static VERSION: LazyLock<String> = LazyLock::new(|| {
    let all = [super::STYLE, super::SCRIPT].concat();
    crate::hash_key(&all).chars().take(12).collect()
});

/// One request for a private page.
#[derive(Clone)]
pub struct Page {
    pub admin: AdminState,
    pub language: Language,
    path: String,
    query: String,
}

impl Page {
    pub fn say(&self, key: &str) -> String {
        say(self.language, key, &[])
    }

    pub fn say_with(&self, key: &str, values: &[(&str, &str)]) -> String {
        let values: Vec<_> = values.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
        say(self.language, key, &values)
    }

    /// `key.{name}` in the words of the trade when they differ.
    pub fn term(&self, key: &str, domain: silene_model::Domain) -> String {
        let own = format!("{key}.{}", name_of(domain));
        match words::find(self.language, &own) {
            Some(text) => text.to_owned(),
            None => self.say(key),
        }
    }

    pub fn code(&self, code: Code) -> &'static str {
        code.text(match self.language {
            Language::French => Lang::Fr,
            Language::English => Lang::En,
        })
    }

    pub fn draw(&self, name: &str, content: Value) -> Result<String, Trouble> {
        let language = self.language;
        let prefs = self.admin.prefs();
        let base = context! {
            lang => language.code(),
            version => VERSION.as_str(),
            proof => self.admin.0.proof.as_str(),
            proof_name => PROOF,
            expert => prefs.expert,
            path => self.path.as_str(),
            here => format!("{}{}", self.path, self.query),
            desktop => self.admin.0.program.about().desktop,
            languages => [("fr", "Français"), ("en", "English")],
            t => Value::from_function(move |key: &str, values: Kwargs| -> Result<String, Error> {
                let mut given = Vec::new();
                for name in values.args() {
                    let value: Value = values.get(name)?;
                    if value.is_undefined() {
                        let text = format!("{key}: {name} is undefined");
                        return Err(Error::new(ErrorKind::UndefinedError, text));
                    }
                    given.push((name, value.to_string()));
                }
                Ok(say(language, key, &given))
            }),
            number => Value::from_function(move |n: Value| -> Result<String, Error> {
                match (n.kind(), u64::try_from(n.clone())) {
                    (ValueKind::Number, Ok(n)) => Ok(number(language, n)),
                    _ => Err(Error::new(ErrorKind::InvalidOperation, "not a number")),
                }
            }),
        };
        Ok(ENVIRONMENT
            .get_template(name)?
            .render(context!(..content, ..base))?)
    }

    pub fn show(&self, name: &str, content: Value) -> Result<Response, Trouble> {
        Ok(Html(self.draw(name, content)?).into_response())
    }

    pub fn message(&self, title: &str, text: &str) -> Result<Response, Trouble> {
        self.show(
            "message.html",
            context!(title => self.say(title), text => self.say(text)),
        )
    }

    /// Runs what blocks (the store, the disk, the program) where it may, and
    /// tells the person when it fails.
    pub async fn run(
        self,
        work: impl FnOnce(&Page) -> Result<Response, Trouble> + Send + 'static,
    ) -> Response {
        let page = self.clone();
        let done = tokio::task::spawn_blocking(move || work(&page)).await;
        match done {
            Ok(Ok(response)) => response,
            Ok(Err(trouble)) => self.trouble(trouble),
            Err(_) => self.trouble(Trouble::Said(
                StatusCode::INTERNAL_SERVER_ERROR,
                "failed.bug",
            )),
        }
    }

    fn trouble(&self, trouble: Trouble) -> Response {
        let status = match &trouble {
            Trouble::Said(status, _) => *status,
            Trouble::Told(_) => StatusCode::BAD_REQUEST,
            Trouble::Source(_) => StatusCode::BAD_GATEWAY,
            Trouble::Broken(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let text = match &trouble {
            Trouble::Said(_, key) => self.say(key),
            Trouble::Told(text) => text.clone(),
            Trouble::Source(failure) => self.code(failure.code).to_owned(),
            Trouble::Broken(cause) => {
                tracing::error!(cause, "a private page failed");
                self.say("failed.bug")
            }
        };
        let title = self.say(if status == StatusCode::NOT_FOUND {
            "failed.missing.title"
        } else {
            "failed.title"
        });
        let drawn = self.draw("message.html", context!(title => &title, text));
        let page = drawn.unwrap_or_else(|_| title.clone());
        (status, Html(page)).into_response()
    }
}

/// The language a browser asks for first, of those we have.
pub fn asked_language(headers: &HeaderMap) -> Option<Language> {
    let text = headers.get(header::ACCEPT_LANGUAGE)?.to_str().ok()?;
    text.split(',').find_map(|part| {
        let code = part.split(';').next().unwrap_or_default().trim();
        Language::from_code(code)
    })
}

impl FromRequestParts<AdminState> for Page {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        admin: &AdminState,
    ) -> Result<Self, Self::Rejection> {
        let chosen = admin.prefs().language;
        let language = chosen
            .as_deref()
            .and_then(Language::from_code)
            .or_else(|| asked_language(&parts.headers))
            .unwrap_or(Language::English);
        let query = parts.uri.query();
        Ok(Self {
            admin: admin.clone(),
            language,
            path: parts.uri.path().to_owned(),
            query: query.map(|q| format!("?{q}")).unwrap_or_default(),
        })
    }
}

/// The fields of a form, in order; a box not ticked is absent.
#[derive(Debug, Default)]
pub struct Fields(pub Vec<(String, String)>);

impl Fields {
    pub fn parse(bytes: &[u8]) -> Self {
        Self(form_urlencoded::parse(bytes).into_owned().collect())
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|f| f.0 == name)
    }

    /// Trimmed; empty when absent.
    pub fn get(&self, name: &str) -> &str {
        let found = self.0.iter().find(|f| f.0 == name);
        found.map_or("", |f| f.1.trim())
    }

    pub fn some(&self, name: &str) -> Option<String> {
        Some(self.get(name).to_owned()).filter(|t| !t.is_empty())
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        let same = self.0.iter().filter(move |f| f.0 == name);
        same.map(|f| f.1.as_str())
    }

    /// `prefix` + the rest of the name, with the value.
    pub fn under(&self, prefix: &str) -> BTreeMap<&str, &str> {
        self.0
            .iter()
            .filter_map(|(name, value)| Some((name.strip_prefix(prefix)?, value.trim())))
            .collect()
    }
}

/// A form sent from one of our own pages.
pub struct Posted {
    pub page: Page,
    pub fields: Fields,
}

impl FromRequest<AdminState> for Posted {
    type Rejection = Response;

    async fn from_request(request: Request, admin: &AdminState) -> Result<Self, Self::Rejection> {
        let (mut parts, body) = request.into_parts();
        let Ok(page) = Page::from_request_parts(&mut parts, admin).await;
        let refuse = |status, key| page.trouble(Trouble::Said(status, key));
        let bytes: Bytes = axum::body::to_bytes(body, LARGEST_FORM)
            .await
            .map_err(|_| refuse(StatusCode::PAYLOAD_TOO_LARGE, "failed.too_large"))?;
        let fields = Fields::parse(&bytes);
        if !page.is_ours(fields.get(PROOF)) {
            return Err(refuse(StatusCode::FORBIDDEN, "failed.proof"));
        }
        Ok(Self { page, fields })
    }
}

impl Page {
    /// Whether a form carries the proof our pages put in it.
    pub fn is_ours(&self, proof: &str) -> bool {
        // By their digests: the time it takes says nothing of the proof.
        crate::hash_key(proof) == crate::hash_key(&self.admin.0.proof)
    }

    pub fn refuse(&self, status: StatusCode, key: &'static str) -> Response {
        self.trouble(Trouble::Said(status, key))
    }
}

/// What a page shows, for its form to say what is agreed to: something may have
/// changed since the page was drawn.
pub fn seen(shown: &impl Serialize) -> String {
    crate::hash_key(&serde_json::to_string(shown).unwrap_or_default())
}

pub fn go(to: impl AsRef<str>) -> Result<Response, Trouble> {
    Ok(Redirect::to(to.as_ref()).into_response())
}

/// Why a page cannot do what was asked.
#[derive(Debug)]
pub enum Trouble {
    /// One of our texts.
    Said(StatusCode, &'static str),
    /// Already in the person's words.
    Told(String),
    Source(Failure),
    /// Ours: the cause goes to the log.
    Broken(String),
}

impl Trouble {
    pub fn missing() -> Self {
        Self::Said(StatusCode::NOT_FOUND, "failed.missing")
    }
}

impl From<Failure> for Trouble {
    fn from(failure: Failure) -> Self {
        Self::Source(failure)
    }
}

impl From<minijinja::Error> for Trouble {
    fn from(error: minijinja::Error) -> Self {
        Self::Broken(format!("{error:#}"))
    }
}

impl From<silene_store::Error> for Trouble {
    fn from(error: silene_store::Error) -> Self {
        Self::Broken(error.to_string())
    }
}

impl From<std::io::Error> for Trouble {
    fn from(error: std::io::Error) -> Self {
        Self::Broken(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_plurals_follow_the_language() {
        assert_eq!(number(Language::French, 12340), "12\u{202F}340");
        assert_eq!(number(Language::English, 999), "999");
        let n = |l, n: u64| say(l, "things.library", &[("n", n.to_string())]);
        assert_eq!(n(Language::French, 0), "0 notice");
        assert_eq!(n(Language::English, 0), "0 records");
        assert_eq!(n(Language::English, 1), "1 record");
        assert_eq!(n(Language::French, 1200), "1\u{202F}200 notices");
    }
}
