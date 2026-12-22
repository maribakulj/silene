//! A small made-up catalogue: every name, title and number in it is invented.

#![allow(clippy::unwrap_used, dead_code)]

use silene_model::*;
use silene_policy::*;
use silene_store::{Mode, Store};

pub fn apply(policy: &Policy, record: Record) -> Option<PublicRecord> {
    let context = Context {
        today: Point::year(2026),
    };
    let source = SourceRecord::new(record, Visibility::Public);
    policy.apply(source, &context).published()
}

pub fn public(record: Record) -> PublicRecord {
    let policy = Policy {
        fields: Field::all().into_iter().collect(),
        ..Policy::default()
    };
    apply(&policy, record).unwrap()
}

/// Replaces a whole source.
pub fn full(store: &Store, source: &str, records: impl IntoIterator<Item = Record>) {
    let mut reading = store.begin(source, Mode::Full, 1).unwrap();
    for record in records {
        reading.put(&public(record)).unwrap();
    }
    reading.commit(None, true).unwrap();
}

pub fn incremental(store: &Store, source: &str, changed: &[Record], gone: &[&str], revision: u32) {
    let mut reading = store.begin(source, Mode::Incremental, revision).unwrap();
    for record in changed {
        reading.put(&public(record.clone())).unwrap();
    }
    for id in gone {
        reading.delete(id).unwrap();
    }
    reading.commit(None, true).unwrap();
}

pub fn simple(id: &str, title: &str) -> Record {
    Record {
        id: id.into(),
        titles: vec![titled(title, None)],
        ..Record::default()
    }
}

fn titled(value: &str, lang: Option<&str>) -> Title {
    Title {
        text: Text::with_lang(value, lang),
        kind: TitleKind::Preferred,
    }
}

fn other(value: &str, lang: Option<&str>, kind: TitleKind) -> Title {
    Title {
        kind,
        ..titled(value, lang)
    }
}

fn concept(label: &str, id: Option<&str>) -> Concept {
    Concept {
        ids: id.map(str::to_owned).into_iter().collect(),
        ..Concept::label(label)
    }
}

fn note(kind: NoteKind, text: &str) -> Note {
    Note {
        kind,
        text: Text::with_lang(text, Some("fr")),
        label: None,
    }
}

fn to(id: &str) -> Link {
    Link {
        record_id: Some(id.into()),
        ..Link::default()
    }
}

fn number(value: &str, kind: IdentifierKind) -> Identifier {
    Identifier {
        value: value.into(),
        kind,
        source: None,
    }
}

fn about(name: &str) -> Subject {
    Subject::concept(Concept::label(name))
}

fn who(name: &str, role: Role) -> Participation {
    Participation {
        agent: Agent::named(name),
        role,
        ..Participation::default()
    }
}

fn dimension(kind: &str, value: f64) -> Dimension {
    Dimension {
        kind: Concept::label(kind),
        value: Some(value),
        unit: Some("cm".into()),
        ..Dimension::default()
    }
}

fn iiif(name: &str) -> Media {
    Media {
        url: format!("https://images.example.org/iiif/{name}"),
        kind: MediaKind::IiifImage,
        ..Media::default()
    }
}

pub fn painting() -> Record {
    let morel = Agent {
        kind: AgentKind::Person,
        ids: vec!["https://authority.example.org/people/118".into()],
        birth: Some(DateSpan::parse("1851")),
        death: Some(DateSpan::parse("1919")),
        ..Agent::named("Morel, Adrienne")
    };
    Record {
        id: "1987.12.3".into(),
        domain: Domain::Museum,
        kind: Kind::HumanMadeObject,
        types: vec![concept(
            "Peinture",
            Some("http://vocab.getty.edu/aat/300033618"),
        )],
        titles: vec![
            titled("Le Port de Kervenec au matin", Some("fr")),
            other(
                "Kervenec Harbour, Morning",
                Some("en"),
                TitleKind::Translated,
            ),
        ],
        identifiers: vec![
            number("1987.12.3", IdentifierKind::Inventory),
            number("ark:/99999/kv12", IdentifierKind::Ark),
        ],
        notes: vec![
            note(
                NoteKind::Description,
                "Trois barques échouées sur la vase, à marée basse. Au fond, la jetée et le phare \
                 se détachent dans la brume. La lumière vient de la gauche, presque rasante.",
            ),
            note(NoteKind::Inscription, "Signé en bas à droite : A. Morel"),
            note(
                NoteKind::Bibliography,
                "Catalogue raisonné, 2004, n° 87, p. 112.",
            ),
        ],
        events: vec![
            Event {
                participations: vec![
                    Participation {
                        agent: morel,
                        role: Role::Creator,
                        ..Participation::default()
                    },
                    Participation {
                        attribution: Attribution::WorkshopOf,
                        extent: Some("cadre".into()),
                        role_label: Some(Concept::label("encadreur")),
                        ..who("Lesage, Paul", Role::Contributor)
                    },
                ],
                date: Some(DateSpan::parse("vers 1884")),
                places: vec![Place::named("Kervenec")],
                cultures: vec![Concept::label("France")],
                ..Event::new(EventKind::Production)
            },
            Event {
                label: Some(Concept::label("Don")),
                date: Some(DateSpan::parse("1987")),
                ..Event::new(EventKind::Acquisition)
            },
            Event {
                date: Some(DateSpan::parse("2003")),
                descriptions: vec!["Allègement du vernis.".into()],
                ..Event::new(EventKind::Modification)
            },
        ],
        materials: vec![concept("Huile", None), concept("Toile", None)],
        techniques: vec![concept("Peinture à l’huile", None)],
        dimensions: vec![dimension("hauteur", 54.5), dimension("largeur", 73.0)],
        subjects: vec![
            Subject {
                depicted: true,
                ..about("Port")
            },
            Subject {
                depicted: true,
                ..about("Bateau")
            },
            about("Marine"),
        ],
        holder: Some(Agent::named("Musée de Kervenec")),
        collections: vec![Concept::label("Peintures du XIXe siècle")],
        on_display: Some("Salle 4".into()),
        media: vec![iiif("port")],
        rights: vec![
            Right {
                scope: RightScope::Work,
                statement: Some("Domaine public".into()),
                uri: Some("https://creativecommons.org/publicdomain/mark/1.0/".into()),
                ..Right::default()
            },
            Right {
                scope: RightScope::Image,
                credit: Some("© Musée de Kervenec, photo J. Prigent".into()),
                ..Right::default()
            },
        ],
        extra: [("Cadre".to_owned(), vec!["Bois doré, d’origine".into()])].into(),
        ..Record::default()
    }
}

pub fn drawing() -> Record {
    Record {
        id: "1990.4".into(),
        domain: Domain::Museum,
        kind: Kind::HumanMadeObject,
        types: vec![Concept::label("Dessin")],
        titles: vec![titled("Étude de barques", Some("fr"))],
        events: vec![Event {
            participations: vec![Participation {
                attribution: Attribution::AttributedTo,
                certainty: Certainty::Uncertain,
                ..who("Morel, Adrienne", Role::Creator)
            }],
            date: Some(DateSpan::parse("1880-1890")),
            ..Event::new(EventKind::Production)
        }],
        materials: vec![concept("Papier", None), concept("Fusain", None)],
        ..Record::default()
    }
}

pub fn book() -> Record {
    Record {
        id: "4417".into(),
        domain: Domain::Library,
        kind: Kind::Publication,
        types: vec![Concept::label("Livre")],
        titles: vec![
            titled("Les Ports de la côte nord", Some("fr")),
            other(
                "histoire, techniques, paysages",
                Some("fr"),
                TitleKind::Subtitle,
            ),
        ],
        identifiers: vec![
            number("978-2-00-000001-1", IdentifierKind::Isbn),
            number("R 387.1 LEG", IdentifierKind::CallNumber),
        ],
        notes: vec![
            note(NoteKind::Extent, "312 p. : ill. ; 24 cm"),
            note(
                NoteKind::Abstract,
                "Des grèves d’échouage aux bassins à flot : deux siècles de travaux, de commerce et de vie quotidienne.",
            ),
        ],
        events: vec![Event {
            participations: vec![
                who("Le Goff, Hervé", Role::Creator),
                Participation {
                    role_label: Some(Concept::label("préfacier")),
                    ..who("Tanguy, Rozenn", Role::Contributor)
                },
                who("Éditions du Môle", Role::Publisher),
            ],
            date: Some(DateSpan::parse("1998")),
            places: vec![Place::named("Kervenec")],
            ..Event::new(EventKind::Publication)
        }],
        subjects: vec![
            about("Port"),
            about("Navigation"),
            about("Histoire maritime"),
        ],
        languages: vec!["fr".into()],
        edition: Some(Edition {
            statement: Some("2e édition revue".into()),
            series: vec!["Rivages".into()],
        }),
        collections: vec![Concept::label("Fonds local")],
        ..Record::default()
    }
}

pub fn photograph() -> Record {
    Record {
        id: "PH-0231".into(),
        domain: Domain::Photo,
        kind: Kind::Image,
        types: vec![Concept::label("Photographie")],
        titles: vec![titled(
            "Pêcheuses de coquillages devant le phare",
            Some("fr"),
        )],
        events: vec![Event {
            participations: vec![who("Kerouac, Marie", Role::Photographer)],
            date: Some(DateSpan::parse("12 août 1907")),
            places: vec![Place::named("Kervenec, plage du phare")],
            ..Event::new(EventKind::Capture)
        }],
        techniques: vec![Concept::label("Négatif au gélatino-bromure d’argent")],
        dimensions: vec![Dimension {
            display: Some("9 × 12 cm".into()),
            ..Dimension::default()
        }],
        subjects: vec![
            about("Pêche"),
            Subject {
                kind: SubjectKind::Agent {
                    agent: Agent::named("Tanguy, Jeanne"),
                },
                depicted: true,
            },
            Subject {
                kind: SubjectKind::Place {
                    place: Place::named("Phare de Kervenec"),
                },
                depicted: true,
            },
        ],
        media: vec![iiif("peche")],
        ..Record::default()
    }
}

pub fn exhibition() -> Record {
    Record {
        id: "expo-2019".into(),
        domain: Domain::Gallery,
        kind: Kind::Exhibition,
        types: vec![Concept::label("Exposition")],
        titles: vec![titled("Regards sur le port", Some("fr"))],
        notes: vec![note(
            NoteKind::Description,
            "Peintures et photographies du port, de 1880 à 1910.",
        )],
        events: vec![Event {
            participations: vec![
                who("Prigent, Anne", Role::Curator),
                who("Musée de Kervenec", Role::Organizer),
            ],
            date: Some(DateSpan::stated(
                Some("du 4 mai au 29 septembre 2019".into()),
                Point::parse_iso("2019-05-04"),
                Point::parse_iso("2019-09-29"),
            )),
            places: vec![Place::named("Halle aux poissons")],
            ..Event::new(EventKind::Exhibition)
        }],
        relations: vec![
            Relation::Shows {
                link: to("1987.12.3"),
            },
            Relation::Shows {
                link: Link {
                    label: Some("Une œuvre prêtée".into()),
                    ..to("not-published")
                },
            },
        ],
        media: vec![iiif("affiche")],
        ..Record::default()
    }
}

fn unit(id: &str, level: &str, title: &str, parent: Option<&str>) -> Record {
    Record {
        domain: Domain::Archive,
        kind: Kind::ArchivalUnit,
        identifiers: vec![number(id, IdentifierKind::CallNumber)],
        archival: Some(Archival {
            level: Some(level.into()),
            ..Archival::default()
        }),
        relations: parent
            .map(|p| Relation::PartOf { link: to(p) })
            .into_iter()
            .collect(),
        titles: vec![titled(title, Some("fr"))],
        ..simple(id, title)
    }
}

/// A fonds, two series, and a series of 25 files.
pub fn fonds() -> Vec<Record> {
    let mut fonds = unit("4 S", "fonds", "Service du port de Kervenec", None);
    fonds.notes = vec![note(
        NoteKind::Description,
        "Registres d’entrée des navires, plans des quais, correspondance avec la préfecture maritime.",
    )];
    if let Some(a) = &mut fonds.archival {
        a.history = vec![
            "Le service du port est créé en 1821. Ses papiers sont versés en 1954 et en 1978."
                .into(),
        ];
        a.arrangement = vec!["Classement par activité, puis par date.".into()];
        a.access = vec!["Librement communicable.".into()];
    }
    fonds.events = vec![Event {
        participations: vec![who("Service du port de Kervenec", Role::Creator)],
        date: Some(DateSpan::parse("1821-1954")),
        ..Event::new(EventKind::Production)
    }];
    let mut out = vec![
        fonds,
        unit(
            "4 S 1-25",
            "série",
            "Registres d’entrée des navires",
            Some("4 S"),
        ),
        unit(
            "4 S 26-40",
            "série",
            "Plans des quais et des bassins",
            Some("4 S"),
        ),
    ];
    for n in 1..=25 {
        let year = 1820 + n;
        let mut file = unit(
            &format!("4 S {n}"),
            "article",
            &format!("Registre d’entrée des navires, {year}"),
            Some("4 S 1-25"),
        );
        file.events = vec![Event {
            date: Some(DateSpan::parse(year.to_string().as_str())),
            ..Event::new(EventKind::Production)
        }];
        out.push(file);
    }
    out
}

/// Titles that a page could break on.
pub fn difficult() -> Vec<Record> {
    vec![
        Record {
            titles: vec![titled("مرفأ الصيد القديم", Some("ar"))],
            languages: vec!["ar".into()],
            ..simple("d1", "")
        },
        simple(
            "d2",
            "Donaudampfschifffahrtselektrizitätenhauptbetriebswerkbauunterbeamtengesellschaft",
        ),
        simple("d3", "Le <script>alert(1)</script> & l’\"échappement\""),
        Record {
            id: "d4".into(),
            identifiers: vec![number("SP-9", IdentifierKind::Inventory)],
            kind: Kind::NaturalObject,
            ..Record::default()
        },
    ]
}

/// One of each trade, in five sources.
pub fn fill(store: &Store) {
    full(store, "musee", [painting(), drawing(), exhibition()]);
    full(store, "bibliotheque", [book()]);
    full(store, "photo", [photograph()]);
    full(store, "archives", fonds());
    full(store, "essais", difficult());
}
