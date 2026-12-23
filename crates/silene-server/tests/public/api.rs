use super::*;
use serde_json::{Value, json};

fn titles(body: &Value) -> Vec<&str> {
    let items = body["items"].as_array().unwrap();
    items.iter().map(|i| i["title"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn searches() {
    let app = App::full();
    let body = app.get("/v1/search?q=PORT+kervenec").await.json();
    assert_eq!(body["total"], 6, "{body:#}");
    // Words in the title come before words somewhere: the two series answer
    // by the title of their fonds.
    let found = titles(&body);
    assert!(found[0].contains("ort de Kervenec"), "{found:?}");
    assert!(
        found[2..].contains(&"Les Ports de la côte nord"),
        "{found:?}"
    );
    let painting = app.get("/v1/search?maker=morel,+adrienne").await.json();
    assert_eq!(titles(&painting), ["Le Port de Kervenec au matin"]);
    let item = &painting["items"][0];
    assert_eq!(item["makers"], json!(["Morel, Adrienne"]));
    assert_eq!(item["date"], "vers 1884");
    assert_eq!(
        item["thumbnail"],
        "https://images.example.org/iiif/port/full/!300,300/0/default.jpg"
    );
    assert!(item.get("record").is_none());
    let whole = app.get("/v1/search?q=barques&include=record").await.json();
    assert_eq!(whole["total"], 2);
    assert!(whole["items"][0]["record"]["events"].is_array());
    // Marks are counted in characters, not bytes.
    let found = app.get("/v1/search?q=echouees").await.json();
    let snippet = &found["items"][0]["snippet"];
    let text: Vec<char> = snippet["text"].as_str().unwrap().chars().collect();
    let at = |i: usize| snippet["marks"][0][i].as_u64().unwrap() as usize;
    assert_eq!(text[at(0)..at(1)].iter().collect::<String>(), "échouées");
}

#[tokio::test]
async fn pages_a_list() {
    let app = App::full();
    let mut next = Some("/v1/search?source=archives&page_size=10&sort=title".to_owned());
    let (mut seen, mut pages) = (std::collections::BTreeSet::new(), 0);
    while let Some(path) = next {
        let page = app.get(&path).await;
        let body = page.json();
        assert_eq!(body["total"], 28);
        for item in body["items"].as_array().unwrap() {
            assert!(seen.insert(item["id"].as_str().unwrap().to_owned()));
        }
        pages += 1;
        next = body["links"]["next"]
            .as_str()
            .map(|n| n.strip_prefix(BASE).unwrap().to_owned());
        assert_eq!(page.header("link").contains("rel=\"next\""), next.is_some());
    }
    assert_eq!((seen.len(), pages), (28, 3));
}

#[tokio::test]
async fn refuses_what_it_does_not_understand() {
    let app = App::full();
    let long = format!("/v1/search?q={}", "a".repeat(600));
    let many = format!("/v1/search?{}", "maker=x&".repeat(11));
    for (path, parameter) in [
        ("/v1/search?qq=port", "qq"),
        ("/v1/search?page=0", "page"),
        ("/v1/search?page=x", "page"),
        ("/v1/search?page=501", "page"),
        ("/v1/search?page_size=101", "page_size"),
        ("/v1/search?q=a&q=b", "q"),
        ("/v1/search?sort=best", "sort"),
        ("/v1/search?facets=type,colour", "facets"),
        ("/v1/search?from=1900&to=1800", "from"),
        ("/v1/search?from=18.5", "from"),
        ("/v1/search?include=all", "include"),
        ("/v1/facets?page=2", "page"),
        ("/v1/suggest", "q"),
        ("/v1/suggest?q=a&limit=0", "limit"),
        ("/v1/records/musee_expo-2019?lang=fr", "lang"),
        (&long, "q"),
        (&many, "maker"),
    ] {
        let reply = app.get(path).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{path:.60}");
        assert_eq!(reply.header("content-type"), "application/problem+json");
        let problem = reply.json();
        assert_eq!(problem["parameter"], parameter, "{path:.60}");
        assert_eq!(problem["code"], "invalid_parameter");
        assert_eq!(problem["request_id"], reply.header("x-request-id"));
    }
    // Hostile text is only text.
    for path in [
        "/v1/search?q=%22+OR+*+NEAR(",
        "/v1/search?q=%00%ff",
        "/v1/search?maker=%27%3B+DROP+TABLE+docs",
        "/v1/suggest?q=%25%5F%22",
        "/v1/search?q=&title=",
    ] {
        assert_eq!(app.get(path).await.status, StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn gives_records() {
    let app = App::full();
    let id = public_id("musee", "1987.12.3");
    let body = app.get(&format!("/v1/records/{id}")).await.json();
    assert_eq!(
        body["record"]["titles"][0]["text"]["value"],
        "Le Port de Kervenec au matin"
    );
    assert_eq!(body["links"]["page"], format!("{BASE}/records/{id}"));
    let agent = &body["entities"][0];
    assert_eq!(
        (&agent["kind"], &agent["label"]),
        (&json!("agent"), &json!("Morel, Adrienne"))
    );
    let entity = app
        .get(&format!("/v1/entities/{}", agent["id"].as_str().unwrap()))
        .await
        .json();
    assert_eq!(
        entity["same_as"],
        json!(["https://authority.example.org/people/118"])
    );
    assert_eq!(titles(&entity), ["Le Port de Kervenec au matin"]);
    for (name, url) in body["links"]["formats"].as_object().unwrap() {
        let path = url.as_str().unwrap().strip_prefix(BASE).unwrap();
        let form = app.get(path).await;
        assert_eq!(form.status, StatusCode::OK);
        assert!(
            form.text().contains("Le Port de Kervenec au matin"),
            "{name}"
        );
    }
    let fonds = public_id("archives", "4 S");
    let parts = app
        .get(&format!("/v1/records/{fonds}/parts?page_size=2"))
        .await
        .json();
    assert_eq!(parts["total"], 2);
    assert_eq!(
        titles(&parts),
        [
            "Registres d’entrée des navires",
            "Plans des quais et des bassins"
        ]
    );
    for path in [
        &format!("/v1/records/{id}.pdf"),
        "/v1/records/nothing",
        "/v1/records/nothing/parts",
        "/v1/entities/agent-x",
    ] {
        assert_eq!(app.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
    catalogue::incremental(&app.store, "musee", &[], &["1987.12.3"], 1);
    for path in [
        format!("/v1/records/{id}"),
        format!("/v1/records/{id}.dc.xml"),
        format!("/v1/records/{id}/parts"),
        format!("/records/{id}"),
    ] {
        assert_eq!(app.get(&path).await.status, StatusCode::GONE, "{path}");
    }
}

#[tokio::test]
async fn counts_and_suggests() {
    let app = App::full();
    let body = app
        .get("/v1/facets?q=port&facets=source,maker")
        .await
        .json();
    assert_eq!(body["facets"].as_object().unwrap().len(), 2);
    let mut sources = body["facets"]["source"].as_array().unwrap().iter();
    let source = sources.find(|s| s["value"] == "musee").unwrap();
    assert_eq!(source["label"], "Musée de Kervenec");
    // Who is only a possible maker is not counted as one.
    let all = app.get("/v1/facets?facets=maker").await.json();
    let morel = all["facets"]["maker"].as_array().unwrap().iter();
    let morel: Vec<_> = morel.filter(|m| m["label"] == "Morel, Adrienne").collect();
    assert_eq!((morel.len(), &morel[0]["count"]), (1, &json!(1)));
    let found = app.get("/v1/suggest?q=adr").await.json();
    assert_eq!(found["suggestions"][0]["label"], "Morel, Adrienne");
    let collections = app.get("/v1/collections").await.json();
    let one = &collections["collections"][1];
    assert_eq!(one["id"], "peintures-du-xixe-siecle");
    let path = one["url"].as_str().unwrap().strip_prefix(BASE).unwrap();
    let page = app.get(path).await;
    assert!(page.text().contains("Le Port de Kervenec au matin"));
}

#[tokio::test]
async fn answers_only_what_changed() {
    let app = App::full();
    let path = "/v1/records/musee_expo-2019";
    let first = app.get(path).await;
    let (tag, date) = (first.header("etag"), first.header("last-modified"));
    assert_eq!(date, "Wed, 23 Dec 2026 12:00:01 GMT");
    let same = app.with(path, &[("if-none-match", tag)]).await;
    assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    assert!(same.body.is_empty() && same.header("etag") == tag);
    let several = format!("\"other\", {tag}");
    let same = app.with(path, &[("if-none-match", &several)]).await;
    assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    // The same record under another name of the catalogue is another answer.
    app.set(|s| {
        s.site.base_url = "https://elsewhere.example.org".into();
        s.hosts = vec!["catalogue.example.org".into()];
    });
    for condition in [("if-none-match", tag), ("if-modified-since", date)] {
        let moved = app.with(path, &[condition]).await;
        assert_eq!(moved.status, StatusCode::OK, "{condition:?}");
        assert!(moved.text().contains("elsewhere.example.org"));
    }
    app.set(|s| s.site.base_url = BASE.into());
    let mut changed = catalogue::exhibition();
    changed.on_display = Some("Salle 2".into());
    catalogue::incremental(&app.store, "musee", &[changed], &[], 1);
    for condition in [("if-none-match", tag), ("if-modified-since", date)] {
        let again = app.with(path, &[condition]).await;
        assert_eq!(again.status, StatusCode::OK, "{condition:?}");
    }
}

#[tokio::test]
async fn compresses() {
    let app = App::full();
    let path = "/v1/search?source=archives";
    let plain = app.get(path).await;
    for encoding in ["br", "gzip"] {
        let small = app.with(path, &[("accept-encoding", encoding)]).await;
        assert_eq!(small.header("content-encoding"), encoding);
        assert!(small.body.len() * 3 < plain.body.len());
        assert_eq!(small.header("etag"), plain.header("etag"));
    }
}
