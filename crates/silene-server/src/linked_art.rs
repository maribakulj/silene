//! Linked Art 1.0: one document for a record, one for each thing records name.
//! The address of a document is the one its page has; which of the two is
//! given is for the client to say (`Accept`).

use crate::{
    AppState, Settings,
    answer::{self, Problem, ask},
    api,
    formats::LINKED_ART,
};
use axum::{
    http::{HeaderMap, HeaderValue, header},
    response::Response,
};
use serde_json::Value;
use silene_formats::{linked_art, names};
use silene_policy::Published;
use silene_store::{Change, Store};

/// The records looked at for what they say of one entity.
const LOOKED_AT: u32 = 100;

/// Which of the media types offered the client would rather have; the first
/// when it does not say.
pub(crate) fn preferred(asked: &HeaderMap, offered: &[&str]) -> usize {
    let accepted = asked
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','));
    let mut best = (0.0, 0);
    for range in accepted {
        let mut parts = range.split(';').map(str::trim);
        let kind = parts.next().unwrap_or_default().to_ascii_lowercase();
        let weight = parts
            .find_map(|p| p.strip_prefix("q="))
            .map_or(Some(1.0), |q| q.parse::<f32>().ok())
            .unwrap_or(0.0);
        let found = offered.iter().position(|o| {
            let o = o.split(';').next().unwrap_or_default();
            o == kind || kind == "*/*" || kind.strip_suffix('*').is_some_and(|k| o.starts_with(k))
        });
        if let Some(at) = found
            && weight > best.0
        {
            best = (weight, at);
        }
    }
    best.1
}

pub(crate) const ENDPOINTS: [&str; 10] = [
    "object", "text", "visual", "digital", "set", "person", "group", "place", "event", "concept",
];

/// The endpoint each class of document has under `/la`.
fn endpoint(document: &Value) -> &'static str {
    match document["type"].as_str().unwrap_or_default() {
        "HumanMadeObject" => "object",
        "LinguisticObject" => "text",
        "VisualItem" => "visual",
        "DigitalObject" => "digital",
        "Set" => "set",
        "Person" => "person",
        "Group" => "group",
        "Place" => "place",
        "Activity" => "event",
        _ => "concept",
    }
}

fn given(asked: &HeaderMap, document: &Value, updated: Option<&str>) -> Response {
    let text = document.to_string();
    let mut out = answer::body(asked, linked_art::MEDIA_TYPE, text, updated);
    out.headers_mut().insert(
        header::VARY,
        HeaderValue::from_static("accept, accept-encoding"),
    );
    out
}

pub(crate) fn offered(settings: &Settings) -> bool {
    settings.formats.iter().any(|f| f.name == LINKED_ART)
}

/// The document of an entity, as the record that says most of it gives it.
fn entity_document(store: &Store, settings: &Settings, id: &str) -> Result<Option<Value>, Problem> {
    let told = |item: &Published| -> Result<Option<Value>, Problem> {
        let item = item.absolute(&settings.site.base_url);
        let all = linked_art::entities(&item, &settings.site);
        Ok(all.into_iter().find(|e| e.id == id).map(|e| e.document))
    };
    // An image, a file: only its own record tells of it.
    if let Some(record) = names::record_of(id) {
        return match store.get(record)? {
            Some(item) => told(&item),
            None => Ok(None),
        };
    }
    let mut best: Option<(usize, String, Value)> = None;
    for hit in store.citing(id, 0, LOOKED_AT)?.hits {
        if let Some(document) = told(&hit.item)? {
            let said = document.to_string().len();
            // The same one each time, whatever the order of the records.
            let better = best
                .as_ref()
                .is_none_or(|(most, from, _)| said > *most || said == *most && hit.item.id < *from);
            if better {
                best = Some((said, hit.item.id, document));
            }
        }
    }
    Ok(best.map(|b| b.2))
}

pub(crate) async fn entity(
    state: &AppState,
    id: String,
    asked: &HeaderMap,
) -> Result<Response, Problem> {
    let settings = state.settings();
    let found = ask(state, move |s| entity_document(s, &settings, &id)).await?;
    Ok(given(asked, &found.ok_or_else(Problem::not_found)?, None))
}

/// `/la/{type}/{id}`: a record or an entity, under the type Linked Art gives
/// it.
pub(crate) async fn typed(
    state: &AppState,
    (kind, id): (String, String),
    asked: &HeaderMap,
) -> Result<Response, Problem> {
    let settings = state.settings();
    if !offered(&settings) {
        return Err(Problem::not_found());
    }
    let (document, updated) = ask(state, move |s| match s.change(&id)? {
        Some(Change::Present(item)) => {
            let item = item.absolute(&settings.site.base_url);
            let document = linked_art::object(&item, &settings.site);
            Ok((document, Some(item.updated)))
        }
        Some(Change::Deleted { .. }) => Err(api::gone()),
        None => {
            let found = entity_document(s, &settings, &id)?;
            Ok((found.ok_or_else(Problem::not_found)?, None))
        }
    })
    .await?;
    if endpoint(&document) != kind {
        return Err(Problem::not_found());
    }
    Ok(given(asked, &document, updated.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_client_says_which_form_it_wants() {
        let offered = [
            "text/html",
            linked_art::MEDIA_TYPE,
            "text/turtle; charset=utf-8",
        ];
        let of = |accept: &'static str| {
            let mut asked = HeaderMap::new();
            asked.insert(header::ACCEPT, HeaderValue::from_static(accept));
            preferred(&asked, &offered)
        };
        assert_eq!(preferred(&HeaderMap::new(), &offered), 0);
        for (accept, expected) in [
            ("text/html,application/xhtml+xml,*/*;q=0.8", 0),
            ("*/*", 0),
            ("image/png", 0),
            (
                r#"application/ld+json;profile="https://linked.art/ns/v1/linked-art.json""#,
                1,
            ),
            ("text/html;q=0.5, application/ld+json;q=0.9", 1),
            ("Text/Turtle, */*;q=0.1", 2),
            ("application/*", 1),
            ("application/ld+json;q=x", 0),
        ] {
            assert_eq!(of(accept), expected, "{accept}");
        }
    }
}
