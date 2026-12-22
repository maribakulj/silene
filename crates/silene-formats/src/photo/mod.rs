//! Photographs: what their files say of them, and small copies that say
//! nothing.
//!
//! A sidecar wins over the file, and in the file XMP over IPTC-IIM over EXIF.

mod bag;
mod blocks;
mod derive;

pub use derive::derive;

use crate::{ReadError, ids, text::fold};
use bag::{Bag, Node};
use silene_model::*;
use std::collections::BTreeSet;

/// The vocabularies that describe: what is not read of them is reported.
const DESCRIPTIVE: [&str; 6] = ["dc:", "photoshop:", "core:", "ext:", "plus:", "rights:"];

const READ: &[&str] = &[
    "dc:title",
    "dc:description",
    "dc:creator",
    "dc:contributor",
    "dc:subject",
    "dc:rights",
    "dc:identifier",
    "dc:type",
    "photoshop:Headline",
    "photoshop:DateCreated",
    "photoshop:City",
    "photoshop:State",
    "photoshop:Country",
    "photoshop:Credit",
    "photoshop:Source",
    "photoshop:Instructions",
    "photoshop:CaptionWriter",
    "photoshop:TransmissionReference",
    "core:Location",
    "core:CreatorContactInfo",
    "core:IntellectualGenre",
    "core:AltTextAccessibility",
    "core:ExtDescrAccessibility",
    "ext:PersonInImage",
    "ext:PersonInImageWDetails",
    "ext:OrganisationInImageName",
    "ext:LocationCreated",
    "ext:LocationShown",
    "ext:ArtworkOrObject",
    "ext:Event",
    "ext:DigImageGUID",
    "ext:DigitalSourceType",
    "ext:ModelAge",
    "ext:AddlModelInfo",
    "plus:CopyrightOwner",
    "plus:Licensor",
    "plus:ModelReleaseStatus",
    "plus:ModelReleaseID",
    "plus:PropertyReleaseStatus",
    "plus:PropertyReleaseID",
    "plus:MinorModelAgeDisclosure",
    "rights:UsageTerms",
    "rights:WebStatement",
    "rights:Owner",
];

/// Of use to software, or said elsewhere in full.
const SILENT: &[&str] = &[
    "dc:format",
    "photoshop:ColorMode",
    "photoshop:ICCProfile",
    "photoshop:LegacyIPTCDigest",
    "photoshop:DocumentAncestors",
    "photoshop:SidecarForExtension",
    "photoshop:History",
    "photoshop:TextLayers",
    "photoshop:Urgency",
    "core:CountryCode",
    "rights:Marked",
    "plus:Version",
];

/// What cameras and software write where a caption is expected.
const NOT_CAPTIONS: &[&str] = &[
    "olympus digital camera",
    "sony dsc",
    "default",
    "dav",
    "minolta digital camera",
    "konica minolta digital camera",
    "samsung digital camera",
    "digital camera",
    "created with gimp",
    "untitled",
];

/// The record of one photograph. `id` is its key and its place, such as its
/// path within the folder: it is also the address of its
/// [`MediaKind::LocalFile`], which is never published. `sidecar` is the XMP
/// file beside it.
pub fn read(bytes: &[u8], sidecar: Option<&[u8]>, id: &str) -> Result<SourceRecord, ReadError> {
    let Some(blocks) = blocks::find(bytes) else {
        return Err(ReadError::Malformed {
            format: "a photograph",
            reason: "neither JPEG, PNG, WebP nor TIFF".to_owned(),
        });
    };
    let (width, height) = derive::size(bytes).unzip();
    let record = Record {
        id: id.to_owned(),
        domain: Domain::Photo,
        kind: Kind::Image,
        media: vec![Media {
            url: id.to_owned(),
            kind: MediaKind::LocalFile,
            width,
            height,
            ..Media::default()
        }],
        ..Record::default()
    };
    let mut out = SourceRecord::new(record, Visibility::Unknown);
    for name in &blocks.unread {
        out.not_read(*name, "a block of the file Silene does not read");
    }
    let mut exif = bag::Exif::default();
    if !blocks.exif.is_empty() {
        match bag::exif(blocks.exif) {
            Some(read) => exif = read,
            None => out.not_read("EXIF", "damaged"),
        }
    }
    let or = |own: Vec<u8>, other: Vec<u8>| if own.is_empty() { other } else { own };
    let (xmp, iim) = (or(blocks.xmp, exif.xmp), or(blocks.iim, exif.iim));
    let mut bags = Vec::new();
    for (name, packet) in [("sidecar", sidecar.unwrap_or_default()), ("XMP", &xmp)] {
        if packet.is_empty() {
            continue;
        }
        match bag::xmp(packet) {
            Ok(bag) => bags.push(bag),
            Err(e) => out.not_read(name, e.to_string()),
        }
    }
    bags.extend([bag::iim(&iim), exif.bag]);
    let from = Metadata(bags);
    let r = &mut out.record;
    titles(&from, r);
    notes(&from, r);
    capture(&from, r);
    subjects(&from, r);
    rights(&from, r);
    withhold(&from, &mut out);
    let all: BTreeSet<&String> = from.0.iter().flat_map(|b| &b.0).map(|(n, _)| n).collect();
    for name in all {
        let known = READ.contains(&name.as_str()) || SILENT.contains(&name.as_str());
        if !known && DESCRIPTIVE.iter().any(|v| name.starts_with(v)) {
            out.not_read(name, "no place for it in the record");
        }
    }
    Ok(out)
}

/// In the order in which they are believed.
struct Metadata(Vec<Bag>);

impl Metadata {
    fn node(&self, name: &str) -> Option<&Node> {
        self.0.iter().find_map(|bag| bag.get(name))
    }

    fn texts(&self, name: &str) -> Vec<Text> {
        self.node(name).map(Node::texts).unwrap_or_default()
    }

    fn first(&self, name: &str) -> Option<Text> {
        self.node(name).and_then(Node::first)
    }

    fn structures(&self, name: &str) -> Vec<&Node> {
        self.node(name).map(Node::structures).unwrap_or_default()
    }
}

fn named(name: Text) -> Agent {
    Agent {
        names: vec![name],
        ..Agent::default()
    }
}

/// The addresses among the texts of a node.
fn addresses(node: Option<&Node>) -> Vec<String> {
    let texts = node.map(Node::texts).unwrap_or_default();
    let texts = texts.into_iter().map(|t| t.value);
    texts.filter(|v| ids::is_web(v)).collect()
}

/// "Pont Neuf, Paris, France"
fn joined(parts: Vec<Text>) -> Option<Text> {
    let lang = parts.first()?.lang.clone();
    let mut names: Vec<String> = parts.into_iter().map(|t| t.value).collect();
    names.dedup();
    let value = names.join(", ");
    Some(Text { value, lang })
}

fn titles(from: &Metadata, r: &mut Record) {
    let file = r.id.rsplit('/').next().unwrap_or_default();
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let mut texts = from.texts("dc:title");
    // Software puts the name of the file there.
    texts.retain(|t| t.value != file && t.value != stem);
    let own = texts.len();
    texts.extend(from.first("photoshop:Headline"));
    for (i, text) in texts.into_iter().enumerate() {
        let kind = match i {
            0 => TitleKind::Preferred,
            // The same in other languages.
            _ if i < own => TitleKind::Translated,
            _ => TitleKind::Alternative,
        };
        if r.titles.iter().all(|t| t.text.value != text.value) {
            r.titles.push(Title { text, kind });
        }
    }
}

fn notes(from: &Metadata, r: &mut Record) {
    for text in from.texts("dc:description") {
        if !NOT_CAPTIONS.contains(&fold(&text.value).as_str()) {
            r.notes.push(Note {
                text,
                ..Note::default()
            });
        }
    }
    for name in [
        "dc:identifier",
        "ext:DigImageGUID",
        "photoshop:TransmissionReference",
    ] {
        for text in from.texts(name) {
            let id = ids::identify(&text.value, IdentifierKind::Other);
            r.identifiers.push(id);
        }
    }
    for name in ["core:IntellectualGenre", "dc:type"] {
        let texts = from.texts(name).into_iter();
        r.types.extend(texts.map(|text| Concept {
            labels: vec![text],
            ids: Vec::new(),
            ..Concept::default()
        }));
    }
    // Among others, that a machine made the picture.
    for text in from.texts("ext:DigitalSourceType") {
        let mut kind = Concept::label(text.value.rsplit('/').next().unwrap_or_default());
        kind.ids
            .extend(addresses(from.node("ext:DigitalSourceType")));
        r.types.push(kind);
    }
    for (name, label) in [
        ("ext:Event", "Event"),
        ("photoshop:Source", "Source"),
        ("core:AltTextAccessibility", "Alternative text"),
        ("core:ExtDescrAccessibility", "Extended description"),
        ("plus:ModelReleaseStatus", "Model release"),
        ("plus:PropertyReleaseStatus", "Property release"),
    ] {
        let mut texts = from.texts(name);
        for text in &mut texts {
            if let Some(status) = release(&text.value) {
                *text = Text::with_lang(status, Some("en"));
            }
        }
        if !texts.is_empty() {
            r.extra.insert(label.to_owned(), texts);
        }
    }
}

/// The controlled values of PLUS for releases.
fn release(value: &str) -> Option<&'static str> {
    Some(match value.rsplit(['/', ':']).next()? {
        "MR-NON" | "PR-NON" => "None",
        "MR-NAP" | "PR-NAP" => "Not applicable",
        "MR-UMR" | "PR-UPR" => "Unlimited releases",
        "MR-LMR" | "PR-LPR" => "Limited or incomplete releases",
        _ => return None,
    })
}

/// Who took it, when and where.
fn capture(from: &Metadata, r: &mut Record) {
    let mut event = Event::new(EventKind::Capture);
    for (name, role) in [
        ("dc:creator", Role::Photographer),
        ("dc:contributor", Role::Contributor),
    ] {
        let people = from.texts(name).into_iter().map(|name| Participation {
            agent: named(name),
            role,
            ..Participation::default()
        });
        event.participations.extend(people);
    }
    // Never the date of a change, nor of a scan.
    let date = from
        .first("photoshop:DateCreated")
        .or_else(|| from.first("exif:DateTimeOriginal"));
    event.date = date.map(|text| match Point::parse_iso(&text.value) {
        Some(day) => DateSpan::stated(None, Some(day), Some(day)),
        None => DateSpan::parse(text),
    });
    let created = from.structures("ext:LocationCreated");
    event.places.extend(created.into_iter().filter_map(place));
    let coordinate = |name: &str| from.first(name).and_then(|t| angle(&t.value));
    let position = coordinate("exif:GPSLatitude")
        .zip(coordinate("exif:GPSLongitude"))
        .and_then(position);
    if position.is_some() {
        if event.places.is_empty() {
            event.places.push(Place::default());
        }
        let place = &mut event.places[0];
        place.coordinates = place.coordinates.or(position);
    }
    if !event.is_empty() {
        r.events.push(event);
    }
}

/// `None` for what is not on Earth, and for the 0, 0 of a receiver without a
/// signal.
fn position((latitude, longitude): (f64, f64)) -> Option<(f64, f64)> {
    let there = latitude.abs() <= 90.0 && longitude.abs() <= 180.0;
    (there && (latitude, longitude) != (0.0, 0.0)).then_some((latitude, longitude))
}

/// "48.8566", or as XMP writes it "48,51.396N" and "48,51,23N".
fn angle(text: &str) -> Option<f64> {
    let text = text.trim();
    let bare = text.trim_end_matches(['N', 'S', 'E', 'W']);
    let sign = if text.ends_with(['S', 'W']) {
        -1.0
    } else {
        1.0
    };
    let mut degrees = 0.0;
    for (part, of) in bare.split(',').zip([1.0, 60.0, 3600.0]) {
        degrees += part.trim().parse::<f64>().ok()? / of;
    }
    degrees.is_finite().then_some(sign * degrees)
}

fn place(node: &Node) -> Option<Place> {
    let names = [
        "ext:LocationName",
        "ext:Sublocation",
        "ext:City",
        "ext:ProvinceState",
        "ext:CountryName",
    ];
    let coordinate = |name: &str| node.field_text(name).and_then(|t| angle(&t.value));
    let place = Place {
        names: joined(names.iter().filter_map(|n| node.field_text(n)).collect())
            .into_iter()
            .collect(),
        ids: addresses(node.field("ext:LocationId")),
        coordinates: coordinate("exif:GPSLatitude")
            .zip(coordinate("exif:GPSLongitude"))
            .and_then(position),
        ..Place::default()
    };
    (place != Place::default()).then_some(place)
}

fn subjects(from: &Metadata, r: &mut Record) {
    let mut add = |kind: SubjectKind, depicted: bool| {
        let subject = Subject { kind, depicted };
        if !r.subjects.contains(&subject) {
            r.subjects.push(subject);
        }
    };
    for text in from.texts("dc:subject") {
        // Some software writes all of them in one.
        for word in text.value.split(';').map(str::trim) {
            if !word.is_empty() {
                let concept = Concept {
                    labels: vec![Text::with_lang(word, text.lang.as_deref())],
                    ids: Vec::new(),
                    ..Concept::default()
                };
                add(SubjectKind::Concept { concept }, false);
            }
        }
    }
    let mut people = Vec::new();
    for person in from.structures("ext:PersonInImageWDetails") {
        if let Some(name) = person.field_text("ext:PersonName") {
            let agent = Agent {
                kind: AgentKind::Person,
                ids: addresses(person.field("ext:PersonId")),
                ..named(name.clone())
            };
            people.push(name.value);
            add(SubjectKind::Agent { agent }, true);
        }
    }
    for (name, kind) in [
        ("ext:PersonInImage", AgentKind::Person),
        ("ext:OrganisationInImageName", AgentKind::Group),
    ] {
        for name in from.texts(name) {
            if !people.contains(&name.value) {
                let agent = Agent {
                    kind,
                    ..named(name)
                };
                add(SubjectKind::Agent { agent }, true);
            }
        }
    }
    let shown = from.structures("ext:LocationShown");
    for place in shown.into_iter().filter_map(place) {
        add(SubjectKind::Place { place }, true);
    }
    // The older fields do not say whether the place is shown.
    let older = [
        "core:Location",
        "photoshop:City",
        "photoshop:State",
        "photoshop:Country",
    ];
    if let Some(name) = joined(older.iter().filter_map(|n| from.first(n)).collect()) {
        let place = Place {
            names: vec![name],
            ..Place::default()
        };
        add(SubjectKind::Place { place }, false);
    }
    for work in from.structures("ext:ArtworkOrObject") {
        let parts = [
            "ext:AOCreator",
            "ext:AOTitle",
            "ext:AODateCreated",
            "ext:AOSource",
            "ext:AOSourceInvNo",
        ];
        if let Some(label) = joined(parts.iter().filter_map(|n| work.field_text(n)).collect()) {
            let link = Link {
                label: Some(label),
                ..Link::default()
            };
            add(SubjectKind::Work { link }, true);
        }
    }
}

fn rights(from: &Metadata, r: &mut Record) {
    for work in from.structures("ext:ArtworkOrObject") {
        let statement = work.field_text("ext:AOCopyrightNotice");
        if statement.is_some() {
            r.rights.push(Right {
                scope: RightScope::Work,
                statement,
                ..Right::default()
            });
        }
    }
    let image = Right {
        scope: RightScope::Image,
        ..Right::default()
    };
    let owner = from
        .structures("plus:CopyrightOwner")
        .into_iter()
        .find_map(|o| o.field_text("plus:CopyrightOwnerName"))
        .or_else(|| from.first("rights:Owner"));
    let right = Right {
        statement: from.first("dc:rights"),
        credit: from.first("photoshop:Credit"),
        uri: addresses(from.node("rights:WebStatement")).pop(),
        holder: owner.map(named),
        ..image.clone()
    };
    if right != image {
        r.rights.push(right);
    }
    for terms in from.texts("rights:UsageTerms") {
        r.rights.push(Right {
            statement: Some(terms),
            ..image.clone()
        });
    }
    // Who gives licences: a name and a site, not a telephone.
    let mut licensors = Vec::new();
    for licensor in from.structures("plus:Licensor") {
        licensors.extend(licensor.field_text("plus:LicensorName"));
        licensors.extend(licensor.field_text("plus:LicensorURL"));
    }
    if !licensors.is_empty() {
        r.extra.insert("Licensor".to_owned(), licensors);
    }
}

fn withhold(from: &Metadata, out: &mut SourceRecord) {
    if let Some(text) = from.first("photoshop:Instructions") {
        let folded = fold(&text.value);
        let forbidding = [
            "embargo",
            "do not publish",
            "not for publication",
            "not for release",
            "ne pas publier",
            "ne pas diffuser",
            "nicht veroffentlichen",
        ];
        if forbidding.iter().any(|word| folded.contains(word)) {
            out.visibility = Visibility::Hidden("its instructions restrict publication".to_owned());
        }
    }
    for (name, kind) in [
        ("core:CreatorContactInfo", SensitiveKind::Contact),
        ("photoshop:Instructions", SensitiveKind::Other),
        ("photoshop:CaptionWriter", SensitiveKind::Other),
        ("plus:MinorModelAgeDisclosure", SensitiveKind::Other),
        ("plus:ModelReleaseID", SensitiveKind::Other),
        ("plus:PropertyReleaseID", SensitiveKind::Other),
        ("ext:ModelAge", SensitiveKind::Other),
        ("ext:AddlModelInfo", SensitiveKind::Other),
    ] {
        if from.node(name).is_some() {
            out.withhold(kind, name);
        }
    }
    let licensors = from.structures("plus:Licensor");
    let contacts = licensors.iter().flat_map(|l| l.contacts());
    for name in contacts.map(|(name, _)| name).collect::<BTreeSet<_>>() {
        out.withhold(SensitiveKind::Contact, format!("plus:Licensor/{name}"));
    }
}
