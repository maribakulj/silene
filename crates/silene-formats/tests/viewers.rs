//! IIIF manifests of records made here.

mod shared;

use serde_json::{Value, json};
use shared::{published, site};
use silene_formats::iiif;
use silene_model::*;
use silene_policy::Published;

const ADDRESS: &str = "https://archives.example.org/iiif/r-1/manifest";

fn image(url: &str, kind: MediaKind, size: Option<(u32, u32)>) -> Media {
    Media {
        url: url.to_owned(),
        kind,
        width: size.map(|s| s.0),
        height: size.map(|s| s.1),
        ..Media::default()
    }
}

fn record(id: &str, media: Vec<Media>) -> Record {
    let mut made = Event::new(EventKind::Production);
    made.date = Some(DateSpan::parse("vers 1650"));
    for (name, attribution) in [
        ("Anne Martin", Attribution::Direct),
        ("Jean Petit", Attribution::AttributedTo),
    ] {
        made.participations.push(Participation {
            agent: Agent {
                names: vec![Text::new(name)],
                ..Agent::default()
            },
            role: Role::Creator,
            attribution,
            ..Participation::default()
        });
    }
    let title = |text, lang, kind| Title {
        text: Text::with_lang(text, lang),
        kind,
    };
    let right = |scope, uri: &str, credit: &str| Right {
        scope,
        uri: Some(uri.to_owned()),
        credit: Some(Text::new(credit)),
        ..Right::default()
    };
    Record {
        id: id.to_owned(),
        titles: vec![
            title("Vue de Rome", Some("fr"), TitleKind::Preferred),
            title("View of Rome", Some("en"), TitleKind::Translated),
            title("La Vue", None, TitleKind::Alternative),
        ],
        events: vec![made],
        types: vec![Concept::label("dessin")],
        notes: vec![Note {
            text: Text::with_lang("Le Tibre <au> soir", Some("de-1996")),
            ..Note::default()
        }],
        rights: vec![
            right(RightScope::Work, "https://example.org/w", "Domaine public"),
            right(
                RightScope::Image,
                "https://www.creativecommons.org/licenses/by/4.0/",
                "Photo X",
            ),
        ],
        media,
        ..Record::default()
    }
}

fn item(id: &str, media: Vec<Media>) -> Published {
    published(SourceRecord::new(record(id, media), Visibility::Public))
}

fn items() -> Vec<Published> {
    let service2 = "https://images.example.org/iiif/2/a%2Fb/info.json";
    let service3 = "https://images.example.org/iiif/3/c";
    let plain = "https://images.example.org/a.jpg";
    let mut untitled = record("4", vec![image(plain, MediaKind::Image, Some((0, 5)))]);
    untitled.titles.clear();
    untitled.rights.clear();
    vec![
        item(
            "1",
            vec![
                image(plain, MediaKind::Image, None),
                image(service2, MediaKind::IiifImage, Some((4000, 3000))),
                image(service3, MediaKind::IiifImage, None),
                image(plain, MediaKind::Thumbnail, Some((200, 150))),
            ],
        ),
        item("2", vec![image(plain, MediaKind::Image, Some((800, 600)))]),
        item(
            "3",
            vec![image(
                "https://other.example.org/m.json",
                MediaKind::IiifManifest,
                None,
            )],
        ),
        published(SourceRecord::new(untitled, Visibility::Public)),
        item("5", Vec::new()),
    ]
}

fn collection(items: &[Published]) -> Value {
    let address = |p: &Published| format!("https://archives.example.org/iiif/{}/manifest", p.id);
    let title = Text::with_lang("Dessins", Some("fr"));
    iiif::collection(
        items,
        &site(),
        "https://archives.example.org/iiif/c",
        &title,
        address,
    )
}

#[test]
fn image_services_first() {
    let items = items();
    let m = iiif::manifest(&items[0], &site(), ADDRESS).unwrap();
    assert_eq!(
        m["label"],
        json!({"fr": ["Vue de Rome"], "en": ["View of Rome"]})
    );
    assert_eq!(m["summary"], json!({"none": ["Le Tibre <au> soir"]}));
    assert_eq!(m["rights"], "http://creativecommons.org/licenses/by/4.0/");
    assert_eq!(
        m["requiredStatement"]["value"],
        json!({"none": ["Photo X"]})
    );
    assert_eq!(m["homepage"][0]["id"], site().record_url("r-1"));
    let creators = &m["metadata"][0]["value"]["none"];
    assert_eq!(
        *creators,
        json!(["Anne Martin", "Attributed to: Jean Petit"])
    );
    assert_eq!(m["metadata"][1]["value"]["none"], json!(["vers 1650"]));

    assert_eq!(m["items"].as_array().unwrap().len(), 2);
    let first = &m["items"][0];
    assert_eq!(
        (&first["width"], &first["height"]),
        (&json!(4000), &json!(3000))
    );
    let annotation = &first["items"][0]["items"][0];
    assert_eq!(annotation["target"], first["id"]);
    let body = &annotation["body"];
    let base = "https://images.example.org/iiif/2/a%2Fb";
    assert_eq!(body["id"], format!("{base}/full/full/0/default.jpg"));
    assert_eq!(body["service"][0]["@id"], base);
    let other = &m["items"][1]["items"][0]["items"][0]["body"];
    assert_eq!(other["service"][0]["type"], "ImageService3");
    assert!(other.get("width").is_none(), "an unknown size is not told");
}

#[test]
fn plain_images_and_none() {
    let items = items();
    let m = iiif::manifest(&items[1], &site(), ADDRESS).unwrap();
    assert_eq!(m["items"][0]["width"], 800);
    assert!(
        m["items"][0]["items"][0]["items"][0]["body"]
            .get("service")
            .is_none()
    );
    let untitled = iiif::manifest(&items[3], &site(), ADDRESS).unwrap();
    assert_eq!(untitled["label"], json!({"none": ["r-4"]}));
    assert!(untitled.get("rights").is_none());
    assert!(iiif::manifest(&items[2], &site(), ADDRESS).is_none());
    assert!(iiif::manifest(&items[4], &site(), ADDRESS).is_none());

    let c = collection(&items);
    let ids: Vec<_> = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["id"])
        .collect();
    assert_eq!(
        ids,
        [
            "https://archives.example.org/iiif/r-1/manifest",
            "https://archives.example.org/iiif/r-2/manifest",
            "https://other.example.org/m.json",
            "https://archives.example.org/iiif/r-4/manifest",
        ]
    );
}

/// `SILENE_SCHEMAS` names a folder with `iiif_3_0.json`, the schema of the
/// IIIF consortium's presentation validator; Python needs `jsonschema`.
#[test]
#[ignore = "needs Python's jsonschema and the official schema"]
fn manifests_are_valid() {
    let schemas = std::env::var("SILENE_SCHEMAS").expect("SILENE_SCHEMAS");
    let items = items();
    let manifests = items
        .iter()
        .filter_map(|i| iiif::manifest(i, &site(), ADDRESS));
    let all: Vec<Value> = manifests.chain([collection(&items)]).collect();
    assert_eq!(all.len(), 4);
    let code = "import json, sys, jsonschema\n\
        schema = json.load(open(sys.argv[1]))\n\
        check = jsonschema.Draft7Validator(schema, format_checker=jsonschema.FormatChecker())\n\
        for doc in json.loads(sys.argv[2]): check.validate(doc)\n\
        broken = json.loads(sys.argv[2])[0]; del broken['items'][0]['width']\n\
        assert not check.is_valid(broken)";
    let run = std::process::Command::new("python3")
        .args(["-I", "-c", code, &format!("{schemas}/iiif_3_0.json")])
        .arg(serde_json::to_string(&all).unwrap())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{said}");
}
