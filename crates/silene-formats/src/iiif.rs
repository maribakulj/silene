//! IIIF Presentation 3: what viewers open to show the pictures of a record.

use crate::{Site, dc};
use serde_json::{Map, Value, json};
use silene_model::*;
use silene_policy::Published;
use std::io;

const CONTEXT: &str = "http://iiif.io/api/presentation/3/context.json";

/// Whether a record has a picture for [`manifest`] to show.
pub fn has_pictures(item: &Published) -> bool {
    !pictures(&item.record).is_empty()
}

/// The image services of a record if it has any, else its plain images.
fn pictures(r: &Record) -> Vec<&Media> {
    let of = |kind| r.media.iter().filter(move |m| m.kind == kind);
    let services: Vec<_> = of(MediaKind::IiifImage).collect();
    match services.is_empty() {
        true => of(MediaKind::Image).collect(),
        false => services,
    }
}

/// The manifest of a record's pictures, to be served at
/// [`Site::manifest_url`]. Without a picture it is valid, and empty.
pub fn manifest(item: &Published, site: &Site) -> String {
    let r = &item.record;
    let address = &site.manifest_url(&item.id);
    let pictures = pictures(r);
    let canvases = pictures.iter().enumerate();
    let mut out = json!({
        "@context": CONTEXT,
        "id": address,
        "type": "Manifest",
        "label": label(item),
        "items": canvases.map(|(i, m)| canvas(m, address, i + 1)).collect::<Vec<_>>(),
        "homepage": [{
            "id": site.record_url(&item.id),
            "type": "Text",
            "label": label(item),
            "format": "text/html",
        }],
        "provider": [provider(site)],
    });
    let mut put = |name: &str, value: Value| out[name] = value;
    let description = r.notes.iter().find(|n| n.kind == NoteKind::Description);
    if let Some(note) = description {
        put("summary", texts([&note.text]));
    }
    let metadata = metadata(r);
    if !metadata.is_empty() {
        put("metadata", metadata.into());
    }
    if let Some(thumbnail) = r.media.iter().find(|m| m.kind == MediaKind::Thumbnail) {
        put("thumbnail", json!([resource(thumbnail)]));
    }
    // The rights in the pictures alone: those in the work are in the metadata.
    let rights = || r.rights.iter().filter(|r| r.scope == RightScope::Image);
    if let Some(uri) = rights().find_map(|r| licence(r.uri.as_deref()?)) {
        put("rights", uri.into());
    }
    let said: Vec<&Text> = rights()
        .flat_map(|r| r.credit.iter().chain(&r.statement))
        .collect();
    if !said.is_empty() {
        put(
            "requiredStatement",
            pair("Credit", "Crédit", texts(said.iter().copied())),
        );
    }
    out.to_string()
}

/// The collection of the manifests of `items`, to be served at `id_url`. A
/// record with a manifest of its own is linked to that one, and one without a
/// picture is left out.
pub fn collection(
    id_url: &str,
    label: &str,
    items: impl IntoIterator<Item = Published>,
    site: &Site,
    out: &mut dyn io::Write,
) -> io::Result<()> {
    let head = json!({
        "@context": CONTEXT,
        "id": id_url,
        "type": "Collection",
        "label": { "none": [label] },
        "provider": [provider(site)],
    })
    .to_string();
    write!(out, "{},\"items\":[", head.trim_end_matches('}'))?;
    let mut comma = "";
    for link in items.into_iter().filter_map(|item| reference(&item, site)) {
        write!(out, "{comma}{link}")?;
        comma = ",";
    }
    write!(out, "]}}")
}

fn reference(item: &Published, site: &Site) -> Option<Value> {
    let first = |kind| item.record.media.iter().find(|m| m.kind == kind);
    let id = match first(MediaKind::IiifManifest) {
        Some(own) => own.url.clone(),
        None if has_pictures(item) => site.manifest_url(&item.id),
        None => return None,
    };
    let mut out = json!({ "id": id, "type": "Manifest", "label": label(item) });
    if let Some(thumbnail) = first(MediaKind::Thumbnail) {
        out["thumbnail"] = json!([resource(thumbnail)]);
    }
    Some(out)
}

fn provider(site: &Site) -> Value {
    json!({ "id": site.base_url, "type": "Agent", "label": { "none": [site.name] } })
}

fn canvas(m: &Media, address: &str, number: usize) -> Value {
    let id = format!("{address}/canvas/{number}");
    let mut body = resource(m);
    if m.kind == MediaKind::IiifImage {
        let base = m.url.trim_end_matches("/info.json").trim_end_matches('/');
        // The address alone tells the version, when it does; the level is the
        // least there is. The viewer reads the rest from the service.
        let (service, size) = if base.contains("/iiif/3/") || base.contains("/iiif/v3/") {
            let service = json!({ "id": base, "type": "ImageService3", "profile": "level0" });
            (service, "max")
        } else {
            let profile = "http://iiif.io/api/image/2/level0.json";
            let service = json!({ "@id": base, "@type": "ImageService2", "profile": profile });
            (service, "full")
        };
        body["id"] = format!("{base}/full/{size}/0/default.jpg").into();
        body["format"] = "image/jpeg".into();
        body["service"] = json!([service]);
    }
    // A canvas must have a size. That of an image which does not tell its own
    // is only a frame: the image is drawn whole within it.
    let (width, height) = size(m).unwrap_or((1000, 1000));
    let mut out = json!({
        "id": id,
        "type": "Canvas",
        "width": width,
        "height": height,
        "items": [{
            "id": format!("{id}/page"),
            "type": "AnnotationPage",
            "items": [{
                "id": format!("{id}/annotation"),
                "type": "Annotation",
                "motivation": "painting",
                "body": body,
                "target": id,
            }],
        }],
    });
    if let Some(text) = &m.label {
        out["label"] = texts([text]);
    }
    out
}

fn size(m: &Media) -> Option<(u32, u32)> {
    m.width.zip(m.height).filter(|(w, h)| *w > 0 && *h > 0)
}

fn resource(m: &Media) -> Value {
    let mut out = json!({ "id": m.url, "type": "Image" });
    if let Some((width, height)) = size(m) {
        out["width"] = width.into();
        out["height"] = height.into();
    }
    if let Some(mime) = m.mime.as_deref().filter(|m| m.starts_with("image/")) {
        out["format"] = mime.into();
    }
    out
}

/// The title, in every language it has.
fn label(item: &Published) -> Value {
    let r = &item.record;
    let translated = r.titles.iter().filter(|t| t.kind == TitleKind::Translated);
    let title = r.title().into_iter();
    let mut all: Vec<&Text> = title.chain(translated.map(|t| &t.text)).collect();
    all.dedup();
    if all.is_empty() {
        let untitled = r.identifiers.first().map_or(&item.id, |id| &id.value);
        return json!({ "none": [untitled] });
    }
    texts(all)
}

/// Texts by language.
fn texts<'a>(all: impl IntoIterator<Item = &'a Text>) -> Value {
    let mut out = Map::new();
    for text in all {
        let letters = |l: &&str| {
            let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphabetic());
            l.split('-').all(part)
        };
        let lang = text.lang.as_deref().filter(letters).unwrap_or("none");
        let held = out.entry(lang).or_insert_with(|| json!([]));
        if let Value::Array(held) = held {
            held.push(text.value.as_str().into());
        }
    }
    out.into()
}

fn pair(en: &str, fr: &str, value: Value) -> Value {
    json!({ "label": { "en": [en], "fr": [fr] }, "value": value })
}

fn metadata(r: &Record) -> Vec<Value> {
    let mut out = Vec::new();
    let mut put = |en, fr, values: Vec<Text>| {
        if !values.is_empty() {
            out.push(pair(en, fr, texts(&values)));
        }
    };
    let makers = r.events.iter().flat_map(|e| &e.participations);
    let makers = makers.filter_map(|p| match p.role {
        _ if p.is_maker() => p.agent.names.first().cloned(),
        Role::Creator | Role::Photographer => {
            let name = p.agent.names.first()?;
            Some(Text::new(format!("{}: {}", dc::attribution(p), name.value)))
        }
        _ => None,
    });
    put("Creator", "Auteur", makers.collect());
    let made = [
        EventKind::Production,
        EventKind::Capture,
        EventKind::Publication,
    ];
    let dates = made
        .into_iter()
        .flat_map(|kind| r.events_of(kind))
        .filter_map(|e| e.date.as_ref())
        .map(|d| d.display.clone().unwrap_or_else(|| Text::new(d.show())));
    put("Date", "Date", dates.collect());
    let first = |all: &[Concept]| {
        let labels = all.iter().filter_map(|c| c.labels.first());
        labels.cloned().collect::<Vec<_>>()
    };
    put("Type", "Type", first(&r.types));
    let matter = [first(&r.materials), first(&r.techniques)].concat();
    put("Material and technique", "Matière et technique", matter);
    let ids = r.identifiers.iter().map(|id| Text::new(&*id.value));
    put("Identifier", "Identifiant", ids.collect());
    let work = r.rights.iter().filter(|r| r.scope == RightScope::Work);
    let work = work.flat_map(|r| {
        let uri = r.uri.as_deref().map(Text::new);
        r.statement
            .clone()
            .or(uri)
            .into_iter()
            .chain(r.credit.clone())
    });
    put("Rights in the work", "Droits sur l’œuvre", work.collect());
    out
}

/// The standard takes these addresses alone, and in their first form.
fn licence(uri: &str) -> Option<String> {
    let (_, rest) = uri.split_once("://")?;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let taken = [
        "creativecommons.org/licenses/",
        "creativecommons.org/publicdomain/",
        "rightsstatements.org/vocab/",
    ];
    let known = taken.iter().any(|start| rest.starts_with(start));
    known.then(|| format!("http://{rest}"))
}
