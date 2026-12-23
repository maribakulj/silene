//! The pictures derived from a folder of photographs.

use super::*;
use silene_model::{Media, MediaKind, Record};
use silene_policy::{Field, Policy};
use silene_store::{Mode, Picture};

const JPEG: [u8; 6] = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2];

/// Publishes one photograph and gives the identifier of its picture.
fn publish(app: &App, revision: u32, fields: impl Fn(&Field) -> bool) -> String {
    let id = app.store.media_id("photos", "a", 0, b"original").unwrap();
    let media = |kind, size: Picture| Media {
        url: size.url(&id),
        kind,
        ..Media::default()
    };
    let record = Record {
        media: vec![
            media(MediaKind::Image, Picture::Preview),
            media(MediaKind::Thumbnail, Picture::Thumbnail),
        ],
        ..catalogue::simple("a", "Une vue")
    };
    let policy = Policy {
        revision,
        fields: Field::all().into_iter().filter(|f| fields(f)).collect(),
        ..Policy::default()
    };
    let mut reading = app.store.begin("photos", Mode::Full, revision).unwrap();
    if !reading.has_media(&id).unwrap() {
        reading.put_media(&id, &JPEG, &JPEG).unwrap();
    }
    if let Some(public) = catalogue::apply(&policy, record) {
        reading.put(&public).unwrap();
    }
    reading.commit(None, true).unwrap();
    id
}

#[tokio::test]
async fn a_picture_follows_its_record() {
    let app = App::empty();
    let id = publish(&app, 1, |_| true);
    let paths = Picture::ALL.map(|p| p.url(&id));
    for path in &paths {
        let reply = app.get(path).await;
        assert_eq!((reply.status, &reply.body[..]), (StatusCode::OK, &JPEG[..]));
        assert_eq!(reply.header("content-type"), "image/jpeg");
        assert_eq!(reply.header("x-content-type-options"), "nosniff");
        assert_eq!(reply.header("cache-control"), "no-cache");
        let same = app
            .with(path, &[("if-none-match", reply.header("etag"))])
            .await;
        assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    }
    // Others receive full addresses, our own page short ones.
    let full = format!("{BASE}{}", paths[0]);
    let json = app.get("/v1/records/photos_a").await.json();
    assert_eq!(json["record"]["media"][0]["url"], full);
    let list = app.get("/v1/search?include=record").await.json();
    assert_eq!(list["items"][0]["thumbnail"], format!("{BASE}{}", paths[1]));
    assert_eq!(list["items"][0]["record"]["media"][0]["url"], full);
    for path in [
        "/v1/records/photos_a.json",
        "/v1/records/photos_a.dc.xml",
        "/v1/records/photos_a.lido.xml",
        "/v1/records/photos_a.jsonld",
        "/v1/records/photos_a.ttl",
        "/records/photos_a/manifest",
        "/v1/export/nt",
        "/oai?verb=ListRecords&metadataPrefix=oai_dc&until=2027-01-01",
    ] {
        app.wait(5);
        let text = app.get(path).await.text().to_owned();
        assert!(text.contains(&full), "{path}: {text}");
        assert!(
            !text.contains("\"/media/") && !text.contains(">/media/"),
            "{path}"
        );
    }
    let page = read(app.get("/records/photos_a").await.text());
    assert!(page.contains(&format!("src=\"{}\"", paths[0])));

    app.state.set_published(false).unwrap();
    assert_eq!(
        app.get(&paths[0]).await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );
    app.state.set_published(true).unwrap();
    for bad in [
        "/media/x/preview.jpg".to_owned(),
        format!("/media/{id}/original.jpg"),
        format!("/media/{id}/..%2Fpreview.jpg"),
        "/media/..%2F..%2Fsilene.db/preview.jpg".to_owned(),
    ] {
        assert_eq!(app.get(&bad).await.status, StatusCode::NOT_FOUND, "{bad}");
    }

    // The field withdrawn, the record refused, the source retired.
    let closed = async |what: &str| {
        for path in &paths {
            let reply = app
                .with(path, &[("if-none-match", &format!("\"{id}\""))])
                .await;
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "{what}");
        }
    };
    publish(&app, 2, |f| *f != Field::Images);
    assert_eq!(app.get("/records/photos_a").await.status, StatusCode::OK);
    closed("without the images").await;
    publish(&app, 3, |_| true);
    assert_eq!(app.get(&paths[0]).await.status, StatusCode::OK);
    catalogue::incremental(&app.store, "photos", &[], &["a"], 3);
    closed("without the record").await;
    publish(&app, 4, |_| true);
    app.store.forget_source("photos").unwrap();
    closed("without the source").await;
    publish(&app, 5, |_| true);
    assert_eq!(app.get(&paths[0]).await.status, StatusCode::OK);
    app.store.hide("photos", "a", None).unwrap();
    closed("hidden").await;
    publish(&app, 6, |_| true);
    closed("hidden, and read again").await;
}
