//! What a browser shows of the catalogue: plain HTML, made here, that works
//! without a script. The search page is there if the institution wants it.

pub(crate) mod record;
mod words;

use crate::{
    AppState, Language, Settings,
    answer::{self, Problem, ask},
    direct,
    formats::CSV,
    guard::Head,
    linked_art,
    params::{self, Params, address, sort_name},
    summary::{first_date, makers, thumbnail, title},
};
use axum::{
    Router,
    extract::{Path, RawQuery, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use minijinja::{Environment, Value, context};
use serde_json::json;
use silene_sources::direct::Direct;
use silene_store::{Among, Change, Facet, FacetValue, Hit, MAX_DEPTH, Page, Query, Sort, Store};
use std::sync::LazyLock;
use words::{language_name, say};

const STYLE: &str = include_str!("style.css");
const ICON: &str = include_str!("icon.svg");

static TEMPLATES: LazyLock<Environment<'static>> = LazyLock::new(|| {
    let mut env = Environment::new();
    let sources = [
        ("base.html", include_str!("templates/base.html")),
        ("macros.html", include_str!("templates/macros.html")),
        ("values.html", include_str!("templates/values.html")),
        ("home.html", include_str!("templates/home.html")),
        ("front.html", include_str!("templates/front.html")),
        ("results.html", include_str!("templates/results.html")),
        ("record.html", include_str!("templates/record.html")),
        ("article.html", include_str!("templates/article.html")),
        ("entity.html", include_str!("templates/entity.html")),
        ("error.html", include_str!("templates/error.html")),
        ("docs.html", include_str!("templates/docs.html")),
    ];
    for (name, source) in sources {
        if let Err(error) = env.add_template(name, source) {
            tracing::error!(%error, name, "a page template is broken");
        }
    }
    env
});

/// Changes with the style sheet, so that browsers can keep it for good.
static VERSION: LazyLock<String> =
    LazyLock::new(|| crate::hash_key(STYLE).chars().take(12).collect());

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(search))
        .route("/records/{id}", get(record::show))
        .route("/entities/{id}", get(entity))
        .route("/assets/style.css", get(style))
        .route("/assets/icon.svg", get(icon))
        .route("/robots.txt", get(robots))
}

fn asset(mime: &'static str, text: &'static str) -> Response {
    let headers = [
        (header::CONTENT_TYPE, mime),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
    ];
    (headers, text).into_response()
}

async fn style() -> Response {
    asset("text/css; charset=utf-8", STYLE)
}

async fn icon() -> Response {
    asset("image/svg+xml", ICON)
}

/// Records are for search engines; the endless combinations of filters are not.
async fn robots(State(state): State<AppState>) -> &'static str {
    if state.published() {
        "User-agent: *\nDisallow: /*?\nDisallow: /v1/\nDisallow: /la/\nDisallow: /oai\n"
    } else {
        "User-agent: *\nDisallow: /\n"
    }
}

/// What every page needs of the request.
pub(crate) struct Visit {
    pub settings: std::sync::Arc<Settings>,
    pub language: Language,
    /// The language was asked in the address: links keep it.
    asked: bool,
    path: String,
    params: Params,
}

impl Visit {
    pub fn new(state: &AppState, path: &str, query: &str, headers: &HeaderMap) -> Self {
        let settings = state.settings();
        let language = params::language(query, headers, settings.language);
        // Addresses shared on networks gain parameters that are not ours: a
        // page leaves them out, where the API refuses them.
        let known: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
            .filter(|(n, _)| params::SEARCH.contains(&n.as_ref()) || n == "more")
            .map(|(n, v)| (n.into_owned(), v.trim().to_owned()))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        Self {
            settings,
            language,
            asked: form_urlencoded::parse(query.as_bytes()).any(|(n, _)| n == "lang"),
            // Two of them at the start would be the address of another site.
            path: format!("/{}", path.trim_start_matches(['/', '\\'])),
            params: Params(known),
        }
    }

    pub fn say(&self, key: &str) -> &'static str {
        say(self.language, key)
    }

    /// A local address, in the language of the visit.
    pub fn link(&self, path: &str, params: &[(String, String)]) -> String {
        let mut params = params.to_vec();
        if self.asked {
            params.push(("lang".to_owned(), self.language.code().to_owned()));
        }
        address(path, &params)
    }

    pub fn entity(&self, id: &str) -> String {
        self.link(&format!("/entities/{id}"), &[])
    }

    pub fn record(&self, id: &str) -> String {
        self.link(&format!("/records/{id}"), &[])
    }

    /// "1 234", "1,234".
    pub fn number(&self, n: u64) -> String {
        let digits = n.to_string();
        let separator = match self.language {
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

    fn counted(&self, n: u64, one: &str, many: &str) -> String {
        // French counts zero and one alike.
        let single = n == 1 || (n == 0 && self.language == Language::French);
        let word = self.say(if single { one } else { many });
        format!("{}\u{A0}{word}", self.number(n))
    }

    /// A value as visitors read it: closed lists are translated.
    fn value(&self, facet: Facet, label: &str) -> String {
        let known = match facet {
            Facet::Domain => words::find(self.language, &format!("domain.{label}")),
            Facet::Kind => words::find(self.language, &format!("kind.{label}")),
            Facet::HasImage => words::find(self.language, "value.yes"),
            Facet::Language => language_name(self.language, label),
            Facet::Source => return self.settings.source_label(label).to_owned(),
            _ => None,
        };
        known.map_or_else(|| label.to_owned(), str::to_owned)
    }

    fn item(&self, hit: &Hit) -> Value {
        let item = &hit.item;
        let mut line = makers(item).join(" ; ");
        if let Some(date) = first_date(item) {
            if !line.is_empty() {
                line.push_str(" · ");
            }
            line.push_str(&date.show());
        }
        let snippet = hit.snippet.as_ref().map(|(text, marks)| {
            let mut out = Vec::new();
            let mut at = 0;
            for (start, end) in marks {
                out.push(context!(text => text.get(at..*start)));
                out.push(context!(text => text.get(*start..*end), mark => true));
                at = *end;
            }
            out.push(context!(text => text.get(at..)));
            out
        });
        context! {
            href => self.record(&item.id),
            title => title(item),
            lang => item.record.title().and_then(|t| t.lang.clone()),
            line,
            kind => self.kind(item),
            snippet,
            thumbnail => thumbnail(item),
        }
    }

    fn items(&self, page: &Page) -> Vec<Value> {
        page.hits.iter().map(|h| self.item(h)).collect()
    }

    /// What the record is, in the source's words, else in ours.
    pub fn kind(&self, item: &silene_policy::Published) -> String {
        let level = item
            .record
            .archival
            .as_ref()
            .and_then(|a| a.level.as_deref());
        let types: Vec<&str> = item
            .record
            .types
            .iter()
            .filter_map(|t| t.first_label())
            .collect();
        if !types.is_empty() {
            return types.join(", ");
        }
        if let Some(level) = level {
            return level.to_owned();
        }
        let kind = json!(item.record.kind);
        self.value(Facet::Kind, kind.as_str().unwrap_or_default())
    }

    /// Links to the pages of a list: the first, the last and those around.
    fn pager(&self, page: (u32, u32), total: u64) -> Value {
        let (number, size) = page;
        let most = u64::from(MAX_DEPTH / size);
        let last = total.div_ceil(u64::from(size)).min(most) as u32;
        if last < 2 {
            return context!();
        }
        let href = |n: u32| {
            let mut kept: Vec<_> = self
                .params
                .0
                .iter()
                .filter(|p| p.0 != "page")
                .cloned()
                .collect();
            if n > 1 {
                kept.push(("page".to_owned(), n.to_string()));
            }
            self.link(&self.path, &kept)
        };
        let mut links = Vec::new();
        let mut before = 0;
        for n in 1..=last {
            if n == 1 || n == last || n.abs_diff(number) <= 2 {
                if n > before + 1 {
                    links.push(context!());
                }
                links.push(context!(number => n, href => href(n), current => n == number));
                before = n;
            }
        }
        context! {
            links,
            previous => (number > 1).then(|| href(number - 1)),
            next => (number < last).then(|| href(number + 1)),
        }
    }

    /// Where the results are given as a table, when they can be. Spreadsheets
    /// set in French expect semicolons.
    fn table(&self, direct: bool, total: u64) -> Option<String> {
        let mut formats = self.settings.formats.iter().flat_map(|f| f.exports);
        if direct || total > u64::from(MAX_DEPTH) || !formats.any(|e| e.name == CSV) {
            return None;
        }
        let asked = self.params.0.iter();
        let mut kept: Vec<_> = asked
            .filter(|(name, _)| params::NARROWS.contains(&name.as_str()))
            .cloned()
            .collect();
        if self.language == Language::French {
            kept.push(("separator".to_owned(), "semicolon".to_owned()));
        }
        Some(address("/v1/export/csv", &kept))
    }

    pub fn render(&self, name: &str, content: Value) -> Result<String, Problem> {
        let language = self.language;
        let other = |code: &str| {
            let mut kept = self.params.0.clone();
            kept.push(("lang".to_owned(), code.to_owned()));
            address(&self.path, &kept)
        };
        let base = context! {
            lang => language.code(),
            site => self.settings.site.name.as_str(),
            version => VERSION.as_str(),
            search_page => self.settings.search_page,
            home => self.link("/", &[]),
            docs => self.link("/v1/docs", &[]),
            languages => [
                context!(code => "fr", name => "Français", href => other("fr")),
                context!(code => "en", name => "English", href => other("en")),
            ],
            t => Value::from_function(move |key: &str| say(language, key)),
        };
        TEMPLATES
            .get_template(name)
            .and_then(|t| t.render(context!(..content, ..base)))
            .map_err(|error| {
                tracing::error!(%error, name, "a page could not be made");
                Problem::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal error",
                    "The page could not be made.",
                )
            })
    }
}

fn html(asked: &HeaderMap, text: String, updated: Option<&str>) -> Response {
    let mut out = answer::body(asked, "text/html; charset=utf-8", text, updated);
    vary(&mut out);
    out
}

/// What an address gives depends on more than itself.
fn vary(answer: &mut Response) {
    answer.headers_mut().insert(
        header::VARY,
        HeaderValue::from_static("accept, accept-language, accept-encoding"),
    );
}

/// An error, for people.
pub(crate) fn error(state: &AppState, head: &Head, problem: Problem) -> Response {
    let visit = Visit::new(state, &head.path, &head.query, &head.headers);
    let code = problem.status.as_u16();
    let key = match code {
        400 | 401 | 404 | 405 | 410 | 429 | 503 => code,
        414 | 421 => 400,
        _ => 500,
    };
    let page = visit.render(
        "error.html",
        context! {
            heading => visit.say(&format!("error.{key}")),
            explanation => visit.say(&format!("error.{key}.text")),
            back => !matches!(key, 401 | 503),
        },
    );
    let mut out = problem.into_response();
    if let Ok(page) = page {
        out.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        out.headers_mut().remove(header::CONTENT_LENGTH);
        *out.body_mut() = page.into();
    }
    out
}

/// Turns the errors of a page into pages.
async fn paged(
    state: AppState,
    uri: Uri,
    asked: HeaderMap,
    make: impl AsyncFnOnce(&AppState, Visit) -> Result<(String, Option<String>), Problem>,
) -> Response {
    let query = uri.query().unwrap_or_default();
    let visit = Visit::new(&state, uri.path(), query, &asked);
    match make(&state, visit).await {
        Ok((text, updated)) => html(&asked, text, updated.as_deref()),
        Err(problem) => {
            let head = Head {
                path: uri.path().to_owned(),
                query: query.to_owned(),
                headers: asked,
            };
            error(&state, &head, problem)
        }
    }
}

/// The facets shown beside results, and how many values each.
const SHOWN: [Facet; 11] = [
    Facet::Type,
    Facet::Maker,
    Facet::Collection,
    Facet::Subject,
    Facet::Place,
    Facet::Material,
    Facet::Technique,
    Facet::Language,
    Facet::HasImage,
    Facet::Domain,
    Facet::Source,
];
const FEW: usize = 8;
const MANY: u32 = 100;

async fn search(State(state): State<AppState>, uri: Uri, asked: HeaderMap) -> Response {
    paged(state, uri, asked, async |state, visit| {
        if !visit.settings.search_page {
            front(state, visit).await
        } else if visit.params.0.is_empty() {
            home(state, visit).await
        } else {
            results(state, visit).await
        }
    })
    .await
}

fn form(visit: &Visit, sorted: bool, direct: Option<&Direct>) -> Value {
    let get = |name: &str| {
        visit
            .params
            .0
            .iter()
            .find(|p| p.0 == name)
            .map(|p| p.1.clone())
            .unwrap_or_default()
    };
    let mut hidden: Vec<(String, String)> = visit
        .params
        .0
        .iter()
        .filter(|(n, _)| Facet::from_name(n).is_some() || n == "title")
        .cloned()
        .collect();
    if visit.asked {
        hidden.push(("lang".to_owned(), visit.language.code().to_owned()));
    }
    let chosen = get("sort");
    let sorts: Vec<Value> = [
        Sort::Relevance,
        Sort::Title,
        Sort::Oldest,
        Sort::Newest,
        Sort::RecentlyUpdated,
    ]
    .into_iter()
    .filter(|s| sorted && direct.is_none_or(|d| d.sorts().contains(s)))
    .map(sort_name)
    .map(|s| context!(value => s, label => visit.say(&format!("sort.{s}")), chosen => s == chosen))
    .collect();
    let years = direct.is_none_or(Direct::has_years);
    context!(q => get("q"), from => get("from"), to => get("to"), years, hidden, sorts)
}

/// The address of the catalogue when it has no search page: what is published
/// here, and where programs and portals take it.
async fn front(state: &AppState, visit: Visit) -> Result<(String, Option<String>), Problem> {
    let page = ask(state, |s| {
        let query = Query {
            sort: Sort::RecentlyUpdated,
            limit: 3,
            ..Query::default()
        };
        Ok(s.search(&query)?)
    })
    .await?;
    let text = visit.render(
        "front.html",
        context! {
            count_line => visit.counted(page.total, "front.one", "front.many"),
            api => visit.settings.url("/v1/search"),
            harvest => visit.settings.url("/oai"),
            items => visit.items(&page),
        },
    )?;
    Ok((text, None))
}

async fn home(state: &AppState, visit: Visit) -> Result<(String, Option<String>), Problem> {
    let (page, collections) = ask(state, |s| {
        let query = Query {
            sort: Sort::RecentlyUpdated,
            limit: 6,
            facets: vec![Facet::Type],
            facet_size: 24,
            ..Query::default()
        };
        Ok((s.search(&query)?, s.collections()?))
    })
    .await?;
    let link = |name: &str, value: &str, label: &str, count: u64| {
        context! {
            href => visit.link("/", &[(name.to_owned(), value.to_owned())]),
            label,
            count => visit.number(count),
        }
    };
    let types: Vec<Value> = page
        .facets
        .get(&Facet::Type)
        .into_iter()
        .flatten()
        .map(|v| link("type", &v.value, &v.label, v.count))
        .collect();
    let collections: Vec<Value> = collections
        .iter()
        .map(|c| link("collection", &c.slug, &c.label, c.count))
        .collect();
    let direct: Vec<Value> = visit
        .settings
        .direct
        .iter()
        .map(|d| {
            context! {
                href => visit.link("/", &[("source".to_owned(), d.key().to_owned())]),
                label => visit.settings.source_label(d.key()),
            }
        })
        .collect();
    let text = visit.render(
        "home.html",
        context! {
            direct,
            count_line => visit.counted(page.total, "home.one", "home.many"),
            form => form(&visit, false, None),
            types,
            collections,
            items => visit.items(&page),
        },
    )?;
    Ok((text, None))
}

async fn results(state: &AppState, visit: Visit) -> Result<(String, Option<String>), Problem> {
    let mut query = params::search(&visit.params)?;
    let more = visit.params.one("more")?.and_then(Facet::from_name);
    query.facets = SHOWN.to_vec();
    query.facet_size = if more.is_some() { MANY } else { FEW as u32 + 1 };
    let page = visit.params.page()?;
    let (asked, given) = (query.clone(), visit.settings.clone());
    let (found, collections) = ask(state, move |s| {
        Ok((direct::search(s, &given, &asked)?, s.collections()?))
    })
    .await?;
    let direct = direct::named(&visit.settings, &query)?;

    // The same search with one filter more, or one less; from its first page.
    let without = |facet: Facet, value: Option<&str>, add: bool| {
        let mut kept: Vec<(String, String)> = visit
            .params
            .0
            .iter()
            .filter(|(n, v)| {
                n != "page" && n != "more" && !(n == facet.name() && Some(v.as_str()) == value)
            })
            .cloned()
            .collect();
        if let Some(value) = value.filter(|_| add) {
            kept.push((facet.name().to_owned(), value.to_owned()));
        }
        visit.link("/", &kept)
    };
    let chosen_values = |facet: Facet| {
        query
            .filters
            .iter()
            .filter(move |(f, _)| *f == facet)
            .flat_map(|(_, values)| values)
    };
    let same = |facet: Facet, v: &FacetValue, asked: &str| {
        v.value == asked
            || silene_store::fold(&v.label) == silene_store::fold(asked)
                && facet != Facet::Collection
    };
    let chosen: Vec<Value> = query
        .filters
        .iter()
        .flat_map(|(facet, values)| values.iter().map(move |v| (*facet, v)))
        .map(|(facet, value)| {
            let label = collections
                .iter()
                .find(|c| facet == Facet::Collection && c.slug == *value)
                .map_or(value.as_str(), |c| c.label.as_str());
            context! {
                facet => visit.say(&format!("facet.{}", facet.name())),
                label => visit.value(facet, label),
                href => without(facet, Some(value), false),
            }
        })
        .collect();
    let facets: Vec<Value> = SHOWN
        .into_iter()
        .filter_map(|facet| {
            let values = found.facets.get(&facet)?;
            let whole = more == Some(facet);
            let useful = match facet {
                // A choice of one is no choice.
                Facet::Source | Facet::Domain => values.len() > 1,
                _ => !values.is_empty(),
            };
            if !useful {
                return None;
            }
            let shown: Vec<Value> = values
                .iter()
                .take(if whole { MANY as usize } else { FEW })
                .map(|v| {
                    let asked = chosen_values(facet).find(|asked| same(facet, v, asked));
                    context! {
                        label => visit.value(facet, &v.label),
                        count => visit.number(v.count),
                        chosen => asked.is_some(),
                        href => match asked {
                            Some(asked) => without(facet, Some(asked), false),
                            None => without(facet, Some(&v.value), true),
                        },
                    }
                })
                .collect();
            let more = (!whole && values.len() > FEW).then(|| {
                let mut kept: Vec<_> = visit
                    .params
                    .0
                    .iter()
                    .filter(|p| p.0 != "more")
                    .cloned()
                    .collect();
                kept.push(("more".to_owned(), facet.name().to_owned()));
                format!("{}#filters", visit.link("/", &kept))
            });
            Some(context! {
                label => visit.say(&format!("facet.{}", facet.name())),
                values => shown,
                more,
            })
        })
        .collect();
    let mut heading = if found.total == 0 {
        visit.say("results.zero").to_owned()
    } else {
        visit.counted(found.total, "results.one", "results.many")
    };
    if let Some(q) = &query.text {
        let (open, close) = match visit.language {
            Language::French => ("«\u{A0}", "\u{A0}»"),
            Language::English => ("“", "”"),
        };
        heading.push_str(&format!(" {} {open}{q}{close}", visit.say("results.for")));
    }
    let text = visit.render(
        "results.html",
        context! {
            heading,
            form => form(&visit, true, direct),
            chosen,
            facets,
            items => visit.items(&found),
            pager => visit.pager(page, found.total),
            table => visit.table(direct.is_some(), found.total),
        },
    )?;
    Ok((text, None))
}

async fn entity(
    State(state): State<AppState>,
    Path(id): Path<String>,
    uri: Uri,
    asked: HeaderMap,
) -> Response {
    let forms = ["text/html", silene_formats::linked_art::MEDIA_TYPE];
    if linked_art::offered(&state.settings()) && linked_art::preferred(&asked, &forms) == 1 {
        let mut out = linked_art::entity(&state, id, &asked).await.into_response();
        vary(&mut out);
        return out;
    }
    // An image, a file: the page of their record shows them.
    let sound = |id: &&str| {
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_~".contains(&b))
    };
    if let Some(record) = silene_formats::names::record_of(&id).filter(sound) {
        return Redirect::to(&format!("/records/{record}")).into_response();
    }
    paged(state, uri, asked, async move |state, visit| {
        let page = visit.params.page()?;
        let (entity, found) = ask(state, move |s| {
            let entity = s.entity(&id)?.ok_or_else(Problem::not_found)?;
            Ok((entity, s.citing(&id, (page.0 - 1) * page.1, page.1)?))
        })
        .await?;
        let mut rows = Vec::new();
        let mut labels = entity.labels.into_iter();
        let title = labels.next().unwrap_or_default();
        let others: Vec<Value> = labels.map(|l| context!(text => l)).collect();
        if !others.is_empty() {
            rows.push(context!(label => visit.say("field.other_names"), values => others));
        }
        for (name, iris) in [
            ("field.same_as", entity.iris),
            ("field.validated", entity.validated),
        ] {
            let links: Vec<Value> = iris.iter().map(|i| record::outside(i, None)).collect();
            if !links.is_empty() {
                rows.push(context!(label => visit.say(name), values => links));
            }
        }
        let text = visit.render(
            "entity.html",
            context! {
                kind => visit.say(&format!("entity.{}", entity.kind.name())),
                title,
                rows,
                heading => visit.counted(found.total, "entity.one", "entity.many"),
                items => visit.items(&found),
                pager => visit.pager(page, found.total),
            },
        )?;
        Ok((text, None))
    })
    .await
}

/// `/v1/docs`: what `/v1/openapi.json` says, for people.
pub(crate) async fn docs(
    State(state): State<AppState>,
    RawQuery(_): RawQuery,
    uri: Uri,
    asked: HeaderMap,
) -> Response {
    paged(state, uri, asked, async |state, visit| {
        let document = crate::openapi::of(&visit.settings, visit.language);
        let first = ask(state, first_id).await?;
        let mut examples = vec![
            "/v1/search?q=paris&facets=type,maker".to_owned(),
            "/v1/search?from=1850&to=1900&sort=oldest".to_owned(),
            "/v1/suggest?q=vic".to_owned(),
            "/v1/collections".to_owned(),
        ];
        examples.extend(first.map(|id| format!("/v1/records/{id}")));
        let text = visit.render("docs.html", context!(paths => routes(&document), examples))?;
        Ok((text, None))
    })
    .await
}

/// The routes of the API, as its own description gives them.
fn routes(document: &serde_json::Value) -> Vec<Value> {
    let paths = document["paths"].as_object().into_iter().flatten();
    paths
        .map(|(path, item)| {
            let get = &item["get"];
            let parameters: Vec<Value> = get["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    context! {
                        name => p["name"].as_str(),
                        required => p["required"].as_bool(),
                        type => p["schema"]["type"].as_str(),
                        description => p["description"].as_str(),
                    }
                })
                .collect();
            context!(path => path.as_str(), summary => get["summary"].as_str(), parameters)
        })
        .collect()
}

fn first_id(store: &Store) -> Result<Option<String>, Problem> {
    let page = store.changes(None, None, &Among::default(), None, 1)?;
    Ok(page.changes.into_iter().find_map(|c| match c {
        Change::Present(item) => Some(item.id),
        Change::Deleted { .. } => None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key misspelt in a template shows nothing: found here instead.
    #[test]
    fn templates_only_use_known_words() {
        for file in std::fs::read_dir("src/page/templates").expect("templates") {
            let text = std::fs::read_to_string(file.expect("file").path()).expect("readable");
            let text = text.replace("t('", "t(\"").replace("')", "\")");
            let text = text.replace("split(", "");
            for call in text.split("t(\"").skip(1) {
                let key = call.split('"').next().unwrap_or_default();
                assert!(words::find(Language::French, key).is_some(), "{key}");
            }
        }
        assert_eq!(TEMPLATES.templates().count(), 11);
    }

    /// The same for the keys made from the model's names.
    #[test]
    fn every_name_of_the_model_has_a_word() {
        let known = |key: String| {
            assert!(words::find(Language::French, &key).is_some(), "{key}");
        };
        for facet in Facet::ALL {
            known(format!("facet.{}", facet.name()));
        }
        record::every_key().into_iter().for_each(known);
    }
}
