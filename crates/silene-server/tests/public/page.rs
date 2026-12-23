use super::*;
use silene_formats::xml;
use silene_model::{Media, MediaKind};

#[tokio::test]
async fn every_link_leads_somewhere_and_nothing_comes_from_outside() {
    let app = App::full();
    let mut waiting = vec!["/".to_owned(), "/?q=port&lang=en".to_owned()];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(path) = waiting.pop() {
        if seen.len() >= 400 || !seen.insert(path.clone()) {
            continue;
        }
        let reply = app.get(&path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        if !reply.header("content-type").starts_with("text/html") {
            continue;
        }
        let html = read(reply.text());
        waiting.extend(links(&html));
        assert!(
            !html.contains(">None<") && !html.contains("\"None\""),
            "{path}"
        );
        assert!(
            !html.contains("<script>") && !html.contains(" style=\""),
            "{path}"
        );
        for source in html.split("src=\"").skip(1) {
            assert!(source.starts_with("https://images.example.org/"), "{path}");
        }
        assert_eq!(html.matches("<h1").count(), 1, "{path}");
    }
    assert!(seen.len() > 100, "{} pages", seen.len());
}

/// Silene publishes data; the page to search them is a choice.
#[tokio::test]
async fn without_a_search_page_the_records_keep_theirs() {
    assert!(!Settings::default().search_page);
    let app = App::full();
    app.state.set_settings(Settings {
        search_page: false,
        ..settings()
    });
    let front = app.get("/").await;
    assert_eq!(front.status, StatusCode::OK);
    let page = read(front.text());
    for text in ["/v1/search</code>", "/oai</code>", "/docs", "noindex"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    // Nothing is searched, whatever the address asks.
    let asked = read(app.get("/?q=port&creator=x&page=2").await.text());
    let examples = |page: &str| {
        links(page)
            .into_iter()
            .filter(|l| l.starts_with("/records/"))
            .collect::<Vec<_>>()
    };
    assert_eq!(examples(&asked), examples(&page));
    assert_eq!(examples(&page).len(), 3);

    let painting = format!("/records/{}", public_id("musee", "1987.12.3"));
    let mut waiting = vec!["/".to_owned(), "/?lang=en".to_owned(), painting];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(path) = waiting.pop() {
        if seen.len() >= 200 || !seen.insert(path.clone()) {
            continue;
        }
        let reply = app.get(&path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        if !reply.header("content-type").starts_with("text/html") {
            continue;
        }
        let html = read(reply.text());
        assert!(!html.contains("<form"), "{path}");
        assert_eq!(html.matches("noindex").count(), 1, "{path}");
        for link in links(&html) {
            // To the front page, never to a search it does not make.
            assert!(
                !link.starts_with("/?") || link.starts_with("/?lang="),
                "{path}: {link}"
            );
            waiting.push(link);
        }
    }
    assert!(seen.iter().any(|p| p.starts_with("/entities/")));

    let missing = app.get("/records/none").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.text().matches("noindex").count(), 1);

    // What the API gives as an address leads to the records all the same.
    let known = app.get("/v1/collections").await.json();
    let url = known["collections"][0]["url"].as_str().unwrap().to_owned();
    let path = url.strip_prefix(BASE).unwrap();
    assert!(path.starts_with("/v1/search?collection="), "{url}");
    assert!(app.get(path).await.json()["total"].as_u64().unwrap() > 0);
}

/// "//other.example" is the page of another site.
#[tokio::test]
async fn an_address_never_becomes_a_link_to_elsewhere() {
    let app = App::full();
    for path in [
        "//other.example/",
        "///other.example/a?lang=en",
        "/\\other.example/",
    ] {
        let reply = app.get(path).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
        let page = read(reply.text());
        for link in page.split("href=\"").skip(1) {
            let link = link.replace('\\', "/");
            assert!(!link.starts_with("//"), "{path}: {link:.40}");
        }
    }
}

#[tokio::test]
async fn shows_a_painting_with_its_reserves() {
    let app = App::full();
    let path = format!("/records/{}", public_id("musee", "1987.12.3"));
    let page = read(app.get(&path).await.text());
    for text in [
        "<html lang=\"fr\">",
        "Kervenec Harbour, Morning",
        "vers 1884",
        "(1851 – 1919)",
        "atelier de <a",
        "54,5\u{A0}cm",
        "Numéro d’inventaire",
        "© Musée de Kervenec, photo J. Prigent",
        "Allègement du vernis.",
        "href=\"/v1/records/",
    ] {
        assert!(page.contains(text), "{text}");
    }
    let drawing = format!("/records/{}", public_id("musee", "1990.4"));
    let drawing = read(app.get(&drawing).await.text());
    assert!(drawing.contains("attribué à <a") && drawing.contains("(incertain)"));
    assert!(!drawing.contains("\"creator\""), "not stated as the author");
    let english = read(app.get(&format!("{path}?lang=en")).await.text());
    for text in ["Inventory number", "workshop of <a", "54.5\u{A0}cm"] {
        assert!(english.contains(text), "{text}");
    }
    let kept = |l: &String| l.starts_with("/entities/") && l.ends_with("lang=en");
    assert!(links(&english).iter().any(kept));
}

#[tokio::test]
async fn shows_where_a_file_stands() {
    let app = App::full();
    let path = |id: &str| format!("/records/{}", public_id("archives", id));
    let page = read(app.get(&path("4 S 12")).await.text());
    let above = page.split("<nav class=\"path\"").nth(1).unwrap();
    let above = links(above.split("</nav>").next().unwrap());
    assert_eq!(above, [path("4 S"), path("4 S 1-25")]);
    let files = |html: &str| html.matches("Registre d’entrée des navires, 18").count();
    let series = app.get(&above[1]).await;
    assert_eq!(files(series.text()), 20);
    let second = app.get(&format!("{}?page=2", above[1])).await;
    assert_eq!(files(second.text()), 5);
}

#[tokio::test]
async fn an_exhibition_hints_at_nothing_unpublished() {
    let app = App::full();
    let page = read(app.get("/records/musee_expo-2019").await.text());
    assert!(page.contains("Le Port de Kervenec au matin</a>"));
    assert!(!page.contains("Une œuvre prêtée") && !page.contains("not-published"));
    assert!(page.contains("\"startDate\":\"2019-05-04\""));
}

#[tokio::test]
async fn text_from_a_source_is_only_text() {
    let app = App::full();
    let hostile = "</script><script>alert(1)</script><!--";
    let mut record = catalogue::simple("x", hostile);
    record.on_display = Some(hostile.into());
    let media = |url: &str, kind| Media {
        url: url.into(),
        kind,
        ..Media::default()
    };
    record.media = vec![
        media("javascript:alert(1)", MediaKind::Page),
        media(
            "https://images.example.org/\"onerror=\"alert(1)",
            MediaKind::Image,
        ),
    ];
    catalogue::full(&app.store, "hostile", [record]);
    for path in [
        "/",
        "/records/hostile_x",
        "/?q=alert",
        "/?q=%3Cscript%3Ealert(1)%3C/script%3E",
    ] {
        let html = app.get(path).await.text().to_owned();
        assert!(
            !html.contains("<script>") && !html.contains("<!--"),
            "{path}"
        );
        assert!(
            !html.contains(" onerror=") && !html.contains("\"\"onerror"),
            "{path}"
        );
        assert!(!read(&html).contains("href=\"javascript:"), "{path}");
        assert!(html.matches("</script>").count() <= 1, "{path}");
    }
}

#[tokio::test]
async fn filters_can_be_added_and_removed() {
    let app = App::full();
    let page = app
        .get("/?q=port&type=Peinture&utm_source=newsletter")
        .await;
    assert_eq!(page.status, StatusCode::OK);
    let html = read(page.text());
    assert!(html.contains("1\u{A0}résultat pour"));
    let links = links(&html);
    for link in ["/?q=port", "/?q=port&type=Peinture&type=Livre"] {
        assert!(links.contains(&link.to_owned()), "{link}");
    }
    assert!(html.contains("name=\"type\" value=\"Peinture\""));
    assert!(!html.contains("utm_source"));
}

#[tokio::test]
async fn errors_are_pages_in_the_visitors_language() {
    let app = App::full();
    for (path, language, status, text) in [
        ("/nowhere", "fr", 404, "Page introuvable"),
        ("/nowhere", "en-GB,en;q=0.9,fr;q=0.1", 404, "Page not found"),
        ("/records/none", "de", 404, "Page introuvable"),
        ("/?page=9999", "en", 400, "Request not understood"),
        ("/?from=abc", "fr", 400, "Demande incomprise"),
    ] {
        let reply = app.with(path, &[("accept-language", language)]).await;
        assert_eq!(reply.status, status, "{path}");
        assert!(reply.header("content-type").starts_with("text/html"));
        assert!(reply.text().contains(text), "{path} {language}");
    }
    let home = app.get("/").await;
    let vary: Vec<_> = home.headers.get_all("vary").iter().collect();
    assert!(format!("{vary:?}").contains("accept-language"));
}

#[tokio::test]
async fn pages_are_well_formed() {
    let app = App::full();
    for path in [
        "/",
        "/?q=port",
        "/v1/docs",
        "/nowhere",
        "/records/musee_expo-2019",
    ] {
        let html = app.get(path).await.text().to_owned();
        let html = html
            .replace("<!doctype html>", "")
            .replace(" selected>", ">");
        // XML can read it once the void elements are closed.
        let mut out = String::new();
        for piece in html.split_inclusive('>') {
            let tag = piece.rsplit('<').next().unwrap_or_default();
            let void = ["meta", "link", "img", "input"];
            match piece.strip_suffix('>') {
                Some(start) if void.iter().any(|v| tag.starts_with(v)) => {
                    out.push_str(start);
                    out.push_str("/>");
                }
                _ => out.push_str(piece),
            }
        }
        if let Err(error) = xml::parse(out.trim().as_bytes()) {
            panic!("{path}: {error}");
        }
    }
}

#[tokio::test]
async fn what_the_institution_validated_is_told_apart() {
    let app = App::full();
    let id = public_id("musee", "1987.12.3");
    let record = app.get(&format!("/v1/records/{id}")).await.json();
    let entity = record["entities"][0]["id"].as_str().unwrap().to_owned();
    let page = format!("/entities/{entity}?lang=en");
    let label = "link validated by the institution";
    assert!(!app.get(&page).await.text().contains(label));

    let iri = "http://viaf.org/viaf/9847974";
    let link = |validated: bool| {
        let of = move |cited: &silene_model::Cited<'_>| match cited {
            silene_model::Cited::Agent { .. } if validated => vec![silene_model::Match {
                iri: iri.to_owned(),
                ..Default::default()
            }],
            _ => Vec::new(),
        };
        let scope = silene_store::Scope::Source("musee");
        app.store.revise(scope, &|r| r.matched(&of)).unwrap()
    };
    assert!(link(true) > 0);
    app.wait(1);
    let shown = read(app.get(&page).await.text());
    assert!(shown.contains(label) && shown.contains(iri));
    let told = app.get(&format!("/v1/entities/{entity}")).await.json();
    assert_eq!(told["validated"], serde_json::json!([iri]));
    assert_eq!(
        told["same_as"],
        serde_json::json!(["https://authority.example.org/people/118"])
    );
    assert!(link(false) > 0);
    app.wait(1);
    assert!(!read(app.get(&page).await.text()).contains(iri));
}
