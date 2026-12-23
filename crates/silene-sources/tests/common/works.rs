//! 240 constructed records in a search engine asked at each visit, what the
//! public may know of them worked out here, and both compared.

use crate::common::{CANARY, quietly};
use serde_json::{Value, json};
use silene_formats::mapping::{Column, Mapping, Target};
use silene_model::Domain;
use silene_policy::{Exclusion, Field, Policy, Selector};
use silene_sources::config::{Connection, Credential, Kind, Source};
use silene_sources::direct::Direct;
use silene_sources::failure::Code;
use silene_sources::schedule::Schedule;
use silene_store::{Facet, Page, Query, Sort};
use std::collections::{BTreeMap, BTreeSet};

const PLACES: [&str; 5] = [
    "du lac",
    "de l'abbaye",
    "des forêts",
    "du port",
    "du marché",
];
const AUTHORS: [&str; 3] = ["Anne Martin", "Paul \"Petit\" Leroy", "Zoé Brun"];
const COLLECTIONS: [&str; 4] = ["Gravures", "Dessins", "Plans & cartes", "Réserve"];
const MATERIALS: [&str; 3] = ["papier", "encre", "carton (gris)"];

struct Work {
    id: String,
    title: String,
    author: &'static str,
    collection: &'static str,
    materials: BTreeSet<&'static str>,
    year: i32,
    fields: Value,
    public: bool,
}

fn works() -> Vec<Work> {
    let work = |i: usize| {
        let hidden = i % 12 == 5;
        let id = match i % 10 {
            0 => format!("ark:/12148/w{i}"),
            _ => format!("w{i}"),
        };
        let title = match hidden {
            true => format!("Vue {CANARY} {i}"),
            false => format!("Vue {} {i}", PLACES[i % 5]),
        };
        let author = AUTHORS[i % 3];
        let collection = COLLECTIONS[(i / 3) % 4];
        let materials = BTreeSet::from([MATERIALS[i % 3], MATERIALS[(i / 5) % 3]]);
        let year = 1700 + i32::try_from(i).unwrap();
        let mut fields = json!({
            "id": id, "titre": title, "auteur": author, "collection": collection,
            "matieres": materials, "annee": year,
            "diffusion": match (hidden, i % 7) {
                (true, 0) => "Non",
                (true, _) => "non",
                (false, 0) => "OUI",
                (false, _) => "oui",
            },
        });
        // Never approved, nor even mapped for the second.
        if i.is_multiple_of(9) {
            fields["note_interne"] = format!("{CANARY} assurance").into();
            fields["brouillon"] = CANARY.into();
        }
        let mut public = !hidden && collection != "Réserve";
        if i == 7 {
            // Says nothing of what may be shown.
            fields.as_object_mut().unwrap().remove("diffusion");
            public = false;
        }
        if i == 8 {
            fields["lecteur"] = "Jean Dupont".into();
            public = false;
        }
        Work {
            id,
            title,
            author,
            collection,
            materials,
            year,
            fields,
            public,
        }
    };
    (0..240).map(work).collect()
}

fn fill(kind: Kind, url: &str, works: &[Work]) {
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .build()
        .unwrap();
    let send = |to: String, kind: &str, body: String| {
        let post = client.post(format!("{url}{to}"));
        let answer = post.header("content-type", kind).body(body).send().unwrap();
        let ok = answer.status().is_success();
        let text = answer.text().unwrap();
        assert!(ok && !text.contains("\"errors\":true"), "{text}");
    };
    if kind == Kind::Solr {
        let delete = json!({"delete": {"query": "*:*"}}).to_string();
        send(
            "books/update?commit=true".to_owned(),
            "application/json",
            delete,
        );
        let all: Vec<_> = works.iter().map(|w| &w.fields).collect();
        let all = serde_json::to_string(&all).unwrap();
        send(
            "books/update?commit=true".to_owned(),
            "application/json",
            all,
        );
        return;
    }
    let gone = client.delete(format!("{url}/books")).send().unwrap();
    assert!(gone.status().is_success());
    let line = |w: &Work| format!("{}\n{}\n", json!({"index": {"_id": w.id}}), w.fields);
    let all: String = works.iter().map(line).collect();
    send(
        "/books/_bulk?refresh=true".to_owned(),
        "application/x-ndjson",
        all,
    );
}

fn source(kind: Kind, url: &str) -> Source {
    let mut columns: BTreeMap<String, Column> = [
        ("id", Target::Id),
        ("titre", Target::Title),
        ("auteur", Target::Creator),
        ("collection", Target::Collection),
        ("matieres", Target::Material),
        ("annee", Target::CreationDate),
        ("diffusion", Target::Visibility),
        ("note_interne", Target::InternalNote),
        ("lecteur", Target::Patron),
    ]
    .map(|(name, target)| (name.to_owned(), target.into()))
    .into();
    columns.get_mut("titre").unwrap().language = Some("fr".to_owned());
    let mut connection = Connection::new(kind, url);
    connection.options.direct = true;
    connection.options.sets = vec!["books".to_owned()];
    let mut policy = Policy::proposed(Domain::Museum);
    policy.exclusions.push(Exclusion {
        selector: Selector::Collection,
        values: vec!["réserve".to_owned()],
    });
    Source {
        key: "musee".to_owned(),
        name: "Musée".to_owned(),
        domain: Domain::Museum,
        connection,
        mapping: Some(Mapping {
            domain: Domain::Museum,
            public_values: vec!["oui".to_owned()],
            columns,
        }),
        policy,
        schedule: Schedule::default(),
    }
}

fn open(source: &Source) -> Direct {
    let secrets = BTreeMap::<String, Credential>::new();
    quietly(&secrets, |access| Direct::open(source, access)).unwrap()
}

/// Every record of the answer, page by page.
fn all(direct: &Direct, query: &Query) -> (Page, Vec<String>) {
    let mut query = Query {
        limit: 17,
        facet_size: 50,
        ..query.clone()
    };
    let first = direct.search(&query).unwrap();
    let mut titles = Vec::new();
    loop {
        let page = direct.search(&query).unwrap();
        assert!(!format!("{page:?}").contains(CANARY));
        assert_eq!(page.total, first.total);
        titles.extend(
            page.hits
                .iter()
                .map(|h| h.item.record.titles[0].text.value.clone()),
        );
        query.offset += query.limit;
        if u64::from(query.offset) >= page.total {
            return (first, titles);
        }
    }
}

/// Fills the engine at `url`, then asks it at `asked`.
pub fn ask_directly(kind: Kind, url: &str, asked: &str) {
    let works = works();
    fill(kind, url, &works);
    let source = source(kind, asked);
    let direct = open(&source);

    let check = |what: &str, query: Query, expected: &dyn Fn(&Work) -> bool| {
        let expected: BTreeSet<&str> = works
            .iter()
            .filter(|w| w.public && expected(w))
            .map(|w| w.title.as_str())
            .collect();
        let (page, titles) = all(&direct, &query);
        let found: BTreeSet<&str> = titles.iter().map(String::as_str).collect();
        assert_eq!(found, expected, "{what}");
        assert_eq!(titles.len(), expected.len(), "{what}: none twice");
        assert_eq!(page.total, expected.len() as u64, "{what}: the count");
        page
    };
    let words = |text: &str| Query {
        text: Some(text.to_owned()),
        ..Query::default()
    };
    let with = |facet, values: &[&str]| Query {
        filters: vec![(facet, values.iter().map(|v| (*v).to_owned()).collect())],
        facets: Facet::ALL.to_vec(),
        ..Query::default()
    };

    check("everything", Query::default(), &|_| true);
    check("words", words("vue lac"), &|w| w.title.contains("lac"));
    check("words of two fields", words("lac Martin"), &|w| {
        w.title.contains("lac") && w.author.contains("Martin")
    });
    let title = Query {
        title: Some("lac".to_owned()),
        ..Query::default()
    };
    check("the title", title, &|w| w.title.contains("lac"));
    let title = Query {
        title: Some("Martin".to_owned()),
        ..Query::default()
    };
    check("the title only", title, &|_| false);
    let years = Query {
        from_year: Some(1750),
        to_year: Some(1759),
        ..Query::default()
    };
    check("years", years, &|w| (1750..=1759).contains(&w.year));

    // What is typed is never a language, nor a way to what is withheld.
    for typed in [
        CANARY,
        "assurance",
        "Dupont",
        "diffusion:non",
        "brouillon:*",
        "note_interne:assurance",
        "{!func}1",
        "{!lucene}*:*",
        "*:*",
        "\\",
        "\"",
        "((",
        "lac) OR (*:*",
        "_exists_:lecteur",
        "zz OR lac OR *:*",
        "/.*/",
    ] {
        for query in [
            words(typed),
            Query {
                title: Some(typed.to_owned()),
                ..Query::default()
            },
        ] {
            let (page, _) = all(&direct, &query);
            let open = works.iter().filter(|w| w.public).count() as u64;
            // Some of these hold words of public titles, which may be found.
            assert!(page.total < open, "{typed}: {}", page.total);
            if !typed.contains("lac") {
                assert_eq!(page.total, 0, "{typed}");
            }
        }
    }

    // The counts, each facet setting its own choice aside.
    let count = |page: &Page, facet: Facet| -> BTreeMap<String, usize> {
        let values = page.facets.get(&facet).into_iter().flatten();
        values
            .map(|v| (v.value.clone(), usize::try_from(v.count).unwrap()))
            .collect()
    };
    let expected = |of: &dyn Fn(&Work) -> Vec<&str>, among: &dyn Fn(&Work) -> bool| {
        let mut out = BTreeMap::new();
        for work in works.iter().filter(|w| w.public && among(w)) {
            for value in of(work) {
                *out.entry(value.to_owned()).or_insert(0) += 1;
            }
        }
        out
    };
    let page = check("an author", with(Facet::Maker, &[AUTHORS[1]]), &|w| {
        w.author == AUTHORS[1]
    });
    assert_eq!(
        count(&page, Facet::Maker),
        expected(&|w| vec![w.author], &|_| true)
    );
    assert_eq!(
        count(&page, Facet::Material),
        expected(&|w| w.materials.iter().copied().collect(), &|w| w.author
            == AUTHORS[1])
    );
    assert_eq!(
        count(&page, Facet::Collection),
        expected(&|w| vec![w.collection], &|w| w.author == AUTHORS[1])
    );
    assert_eq!(
        count(&page, Facet::Source).get("musee"),
        Some(&(page.total as usize))
    );
    assert!(!page.facets.contains_key(&Facet::Subject));
    check(
        "two materials",
        with(Facet::Material, &[MATERIALS[0], MATERIALS[2]]),
        &|w| w.materials.contains(MATERIALS[0]) || w.materials.contains(MATERIALS[2]),
    );
    check(
        "signs in a value",
        with(Facet::Collection, &["Plans & cartes"]),
        &|w| w.collection == "Plans & cartes",
    );
    check(
        "what is excluded",
        with(Facet::Collection, &["Réserve"]),
        &|_| false,
    );
    check(
        "another source",
        with(Facet::Source, &["ailleurs"]),
        &|_| false,
    );
    let refused = direct.search(&with(Facet::Subject, &["x"])).unwrap_err();
    assert_eq!(refused.code, Code::NotOffered);
    for sort in direct.sorts() {
        let (_, titles) = all(
            &direct,
            &Query {
                sort,
                ..Query::default()
            },
        );
        assert_eq!(titles.len(), works.iter().filter(|w| w.public).count());
        let years: Vec<_> = titles
            .iter()
            .map(|t| t.rsplit(' ').next().unwrap().parse::<i32>().unwrap())
            .collect();
        match sort {
            Sort::Oldest => assert!(years.is_sorted()),
            Sort::Newest => assert!(years.iter().rev().is_sorted()),
            Sort::Title => assert!(titles.is_sorted()),
            _ => {}
        }
    }

    // One record at a time: what is hidden is no different from what is not
    // there.
    for work in &works {
        let id = silene_formats::names::direct_id("musee", &work.id).unwrap();
        let found = direct.get(&id).unwrap();
        assert_eq!(found.is_some(), work.public, "{}", work.id);
        if let Some(item) = found {
            assert_eq!(item.id, id);
            assert_eq!(item.record.titles[0].text.value, work.title);
            assert!(!format!("{item:?}").contains(CANARY));
        }
    }
    for id in [
        "musee_absent",
        "autre_w1",
        "musee_*",
        "musee_w1) OR (*:*",
        "musee_~2a",
        "",
    ] {
        assert_eq!(direct.get(id).unwrap(), None, "{id}");
    }

    // A field nobody approved: not shown, and not to be guessed either.
    let mut closed = source.clone();
    closed.policy.fields.remove(&Field::Makers);
    closed.policy.fields.remove(&Field::Dates);
    let direct = open(&closed);
    assert_eq!(direct.search(&words("Martin")).unwrap().total, 0);
    assert!(!direct.facets().contains(&Facet::Maker) && !direct.has_years());
    assert!(
        direct
            .search(&with(Facet::Maker, &["Anne Martin"]))
            .is_err()
    );
    let years = Query {
        from_year: Some(1750),
        ..Query::default()
    };
    assert_eq!(direct.search(&years).unwrap_err().code, Code::NotOffered);

    // The collections chosen, whatever their case.
    let mut chosen = source.clone();
    chosen.policy.collections = Some(BTreeSet::from(["dessins".to_owned()]));
    let expected = works
        .iter()
        .filter(|w| w.public && w.collection == "Dessins");
    let total = open(&chosen).search(&Query::default()).unwrap().total;
    assert_eq!(total, expected.count() as u64);

    // Rules the engine cannot follow.
    let mut silent = source.clone();
    let mapping = silent.mapping.as_mut().unwrap();
    mapping.columns.remove("diffusion");
    let secrets = BTreeMap::<String, Credential>::new();
    let refused = quietly(&secrets, |access| Direct::open(&silent, access)).unwrap_err();
    assert_eq!(refused.code, Code::NotSearchable);
}
