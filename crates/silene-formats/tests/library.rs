#![allow(clippy::unwrap_used)]

mod shared;

use shared::{all, data, mutate, published, site, through};
use silene_formats::{dc, marc, xml};
use silene_model::*;

fn marc(path: &str) -> Vec<SourceRecord> {
    let bytes = data(path);
    let (records, summary) =
        all(|sink| marc::read(&bytes[..], &marc::Options::default(), sink)).unwrap();
    assert_eq!(summary.failed, vec![], "{path}");
    records
}

fn agents(r: &Record, kind: EventKind) -> Vec<(&str, Role)> {
    r.events_of(kind)
        .flat_map(|e| &e.participations)
        .filter_map(|p| Some((p.agent.first_name()?, p.role)))
        .collect()
}

fn identifiers(r: &Record, kind: IdentifierKind) -> Vec<&str> {
    let of_kind = r.identifiers.iter().filter(|i| i.kind == kind);
    of_kind.map(|i| i.value.as_str()).collect()
}

#[test]
fn marc21_of_the_library_of_congress() {
    let records = marc("marc/loc-books.mrc");
    assert_eq!(records.len(), 5);
    let child = records
        .iter()
        .find(|r| r.record.id == "00000017")
        .map(|r| &r.record)
        .unwrap();
    assert_eq!(child.title().unwrap().value, "Child verse");
    assert_eq!(child.titles[1].kind, TitleKind::Subtitle);
    assert_eq!(
        agents(child, EventKind::Production),
        [("Tabb, John B.", Role::Creator)]
    );
    assert_eq!(
        agents(child, EventKind::Publication),
        [("Small, Maynard", Role::Publisher)]
    );
    let date = child.events_of(EventKind::Publication).next().unwrap();
    assert_eq!(date.date.as_ref().unwrap().begin, Some(Point::year(1899)));
    assert_eq!(child.languages, ["en"]);
    // The provenance of a copy is withheld by name, without its text.
    let owned = records.iter().find(|r| r.record.id == "00000311").unwrap();
    assert_eq!(owned.sensitive[0].path, "561");
}

#[test]
fn marc8_and_marcxml() {
    let title = b"10\x1faDe la solitude \xe1a la communaut\xe2e /\x1fcW\xb1odzis\xb1aw \xb5\xe8ui.";
    let bytes = iso2709("nam  22 a 4500", &[("001", b"1"), ("245", title)]);
    let options = marc::Options::default();
    let (records, _) = all(|sink| marc::read(&bytes[..], &options, sink)).unwrap();
    let told = serde_json::to_string(&records[0]).unwrap();
    assert!(told.contains("De la solitude à la communauté"), "{told}");
    assert!(told.contains("Włodzisław æüi"), "{told}");
    assert_eq!(marc("marc/loc-collection.xml").len(), 2);
}

#[test]
fn unimarc_of_the_bnf() {
    let records = marc("marc/bnf-unimarc.xml");
    assert_eq!(records.len(), 9);
    let get = |id: &str| {
        let found = records.iter().find(|r| r.record.id.contains(id));
        &found.unwrap().record
    };
    let diamonds = get("431210380");
    assert_eq!(
        identifiers(diamonds, IdentifierKind::Ark),
        ["ark:/12148/cb43121038d"]
    );
    assert!(identifiers(diamonds, IdentifierKind::CallNumber).contains(&"VM7-14843"));
    let album = get("403479540");
    assert_eq!(album.kind, Kind::Image);
    assert_eq!(
        agents(album, EventKind::Production),
        [("Doyon, Pierre-Noël", Role::Photographer)]
    );
    // An edition still open has no end.
    let works = get("388594950");
    let date = works.events_of(EventKind::Publication).next().unwrap();
    let date = date.date.as_ref().unwrap();
    assert_eq!((date.begin, date.end), (Some(Point::year(2002)), None));
    // Its author by the BnF's own number, whose check character is computed.
    let ids: Vec<&String> = works
        .events
        .iter()
        .flat_map(|e| &e.participations)
        .flat_map(|p| &p.agent.ids)
        .collect();
    assert!(
        ids.contains(&&"http://data.bnf.fr/ark:/12148/cb11907966z".to_owned()),
        "{ids:?}"
    );
}

#[test]
fn koha_suppressed_and_item_data() {
    let hidden = marc("marc/koha-sru-suppressed.xml");
    assert_eq!(hidden.len(), 1);
    assert!(matches!(hidden[0].visibility, Visibility::Hidden(_)));
    for name in [
        "marc21-public",
        "marc21-hidden-item",
        "marc21-item-nonpublic-note",
        "marc21-opac-hidden-subfield",
        "unimarc-public",
    ] {
        let path = format!("marc/koha-{name}.xml");
        let source = String::from_utf8(data(&path)).unwrap();
        let read = &marc(&path)[0];
        assert_eq!(read.visibility, Visibility::Unknown);
        let told = serde_json::to_string(read).unwrap();
        // Barcode, item note and canaries stay in the source.
        for held in ["SLN-0", "CANARY", "Vue publique"] {
            assert!(!told.contains(held), "{name}: {held}");
        }
        assert!(source.contains("SLN-0") || source.contains("silene-v1"));
    }
}

/// An ISO 2709 record, its directory included.
fn iso2709(leader: &str, fields: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut directory, mut body) = (String::new(), Vec::new());
    for (tag, value) in fields {
        directory += &format!("{tag}{:04}{:05}", value.len() + 1, body.len());
        body.extend(*value);
        body.push(0x1E);
    }
    let base = 24 + directory.len() + 1;
    let length = base + body.len() + 1;
    let mut out = format!("{length:05}{}{base:05}{}", &leader[..7], &leader[7..]).into_bytes();
    out.extend(directory.bytes());
    out.push(0x1E);
    out.extend(body);
    out.push(0x1D);
    out
}

#[test]
fn iso2709_in_its_old_alphabets() {
    let read = |bytes: &[u8], options: marc::Options| {
        all(|sink| marc::read(bytes, &options, sink)).unwrap().0
    };
    // UNIMARC in ISO 5426 (100$a, position 26: "01", or "50" for Unicode).
    let unimarc = iso2709(
        "nam0 22 i 450 ",
        &[
            ("001", b"42"),
            ("100", b"  \x1fa19990101d1999    m  y0frey0103    ba"),
            ("101", b"0 \x1fafre"),
            (
                "200",
                b"1 \x1faL'\xc2et\xc2e \xa8a la mer\x1ffZo\xc8e\x1fbTexte imprim\xc2e",
            ),
            ("210", b"  \x1faParis\x1fcSeuil\x1fdDL 1999"),
            ("700", b" 1\x1faDurand\x1fbZo\xc8e\x1f4070"),
            ("995", b"  \x1fpPATRON 12345"),
        ],
    );
    let got = read(&unimarc, marc::Options::default());
    let r = &got[0].record;
    let told = serde_json::to_string(&got[0]).unwrap();
    assert!(told.contains("L'été"), "{told}");
    assert_eq!(
        agents(r, EventKind::Production),
        [("Durand, Zoë", Role::Creator)]
    );
    assert!(!told.contains("PATRON"));
    assert!(got[0].unread.iter().any(|u| u.path == "995"));
    // Deleted by its leader.
    let deleted = iso2709("dam a22 a 4500", &[("001", b"7"), ("245", b"00\x1faGone")]);
    let got = read(&deleted, marc::Options::default());
    assert!(matches!(got[0].visibility, Visibility::Hidden(_)));
    // Three records, the middle one with a directory that lies.
    let good = iso2709("nam a22 a 4500", &[("001", b"1"), ("245", b"00\x1faOne")]);
    let mut bad = good.clone();
    bad[30] = b'x';
    let bytes = [&good[..], &bad, &good].concat();
    let (records, summary) =
        all(|sink| marc::read(&bytes[..], &marc::Options::default(), sink)).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(summary.failed.len(), 1);
}

#[test]
fn dublin_core_and_mods() {
    let list = data("dc/atom-list.xml");
    let (records, _) = all(|sink| dc::read(&list[..], sink)).unwrap();
    assert!(records.len() > 1);
    assert!(records.iter().all(|r| !r.record.id.is_empty()));
    let mods = data("dc/loc-mods.xml");
    let (records, _) = all(|sink| dc::read(&mods[..], sink)).unwrap();
    let r = &records[0].record;
    assert_eq!(r.title().unwrap().value, "Sound and fury");
    assert_eq!(identifiers(r, IdentifierKind::Isbn), ["0801486394"]);
    let author = &r
        .events_of(EventKind::Production)
        .next()
        .unwrap()
        .participations[0];
    assert_eq!(
        author.agent.ids,
        ["http://id.loc.gov/authorities/names/n92101908"]
    );
}

/// Everything the readers gave, written as Dublin Core.
fn dublin_core() -> Vec<String> {
    let mut records = marc("marc/bnf-unimarc.xml");
    records.extend(marc("marc/loc-books.mrc"));
    let mods = data("dc/loc-mods.xml");
    records.extend(all(|sink| dc::read(&mods[..], sink)).unwrap().0);
    let write = |r| dc::write(&published(r), &site());
    records.into_iter().map(write).collect()
}

#[test]
fn dublin_core_written_is_read_back() {
    for text in dublin_core() {
        let e = xml::parse(text.as_bytes()).unwrap();
        assert!(dc::is_record(&e.ns, &e.name));
        let back = dc::from_xml(&e).unwrap();
        assert!(back.record.title().is_some());
        assert_eq!(back.unread, vec![], "{text}");
    }
}

#[test]
fn a_doubtful_author_is_no_creator_in_dublin_core() {
    let mut record = Record {
        id: "1".into(),
        titles: vec![Title {
            text: "Portrait <de> femme".into(),
            kind: TitleKind::Preferred,
        }],
        ..Record::default()
    };
    let maker = |name: &str, attribution, certainty| Participation {
        agent: Agent::named(name),
        role: Role::Creator,
        attribution,
        certainty,
        ..Participation::default()
    };
    record.event_mut(EventKind::Production).participations = vec![
        maker("Sure", Attribution::Direct, Certainty::Stated),
        maker("Pupil", Attribution::WorkshopOf, Certainty::Stated),
        maker("Maybe", Attribution::Direct, Certainty::Uncertain),
    ];
    let text = dc::write(
        &published(SourceRecord::new(record, Visibility::Public)),
        &site(),
    );
    assert!(text.contains("<dc:creator>Sure</dc:creator>"));
    assert_eq!(text.matches("dc:creator>").count(), 2, "{text}");
    assert!(text.contains("<dc:description>Workshop of: Pupil</dc:description>"));
    assert!(text.contains("Portrait &lt;de&gt; femme"));
}

/// `SILENE_SCHEMAS` names a folder with the official `oai_dc.xsd` and those it
/// imports; `xmllint` must be installed.
#[test]
#[ignore = "needs xmllint and the official schemas"]
fn dublin_core_written_is_valid() {
    shared::validate("oai_dc.xsd", &dublin_core());
}

#[test]
fn damaged_input_never_panics() {
    let options = marc::Options::default();
    for path in [
        "marc/loc-books.mrc",
        "marc/bnf-unimarc.xml",
        "marc/koha-marc21-public.xml",
    ] {
        mutate(&data(path), 600, |bytes| {
            through(|sink| marc::read(bytes, &options, sink));
        });
    }
    for path in ["dc/atom-list.xml", "dc/loc-mods.xml"] {
        mutate(&data(path), 150, |bytes| {
            through(|sink| dc::read(bytes, sink));
        });
    }
}

/// Constructed: the code and the word of MARC for an attribution.
#[test]
fn an_attributed_name_is_no_plain_one() {
    let made = |r: &SourceRecord| {
        let made = r.record.events_of(EventKind::Production).next().unwrap();
        let of = |p: &Participation| (p.role, p.attribution, p.certainty);
        made.participations.iter().map(of).collect::<Vec<_>>()
    };
    let attributed = (Role::Creator, Attribution::AttributedTo, Certainty::Stated);
    for role in [
        "<roleTerm type='code'>att</roleTerm>",
        "<roleTerm type='text'>attributed name</roleTerm><roleTerm type='code'>att</roleTerm>",
        "<roleTerm type='text'>Attributed name</roleTerm>",
    ] {
        let mods = format!(
            "<mods xmlns='http://www.loc.gov/mods/v3'><titleInfo><title>T</title></titleInfo>\
             <name><namePart>Rembrandt</namePart><role>{role}</role></name></mods>"
        );
        let read = dc::from_xml(&xml::parse(mods.as_bytes()).unwrap()).unwrap();
        assert_eq!(made(&read), [attributed], "{role}");
    }
    let person: &[u8] = b"1 \x1faRembrandt\x1feattributed name.\x1f4att";
    let fields: [(&str, &[u8]); 3] = [("001", b"1"), ("245", b"00\x1faT"), ("700", person)];
    let bytes = iso2709("nam a22 a 4500", &fields);
    let options = marc::Options::default();
    let got = all(|sink| marc::read(&bytes[..], &options, sink));
    assert_eq!(made(&got.unwrap().0[0]), [attributed]);
}

/// Constructed: a role code that only its institution knows.
#[test]
fn an_unknown_role_is_told_with_its_code() {
    let person: &[u8] = b"1 \x1faLeroy, Luc\x1f4zz9";
    let fields: [(&str, &[u8]); 3] = [("001", b"1"), ("245", b"00\x1faT"), ("700", person)];
    let bytes = iso2709("nam a22 a 4500", &fields);
    let options = marc::Options::default();
    let got = all(|sink| marc::read(&bytes[..], &options, sink))
        .unwrap()
        .0;
    assert!(got[0].unread.iter().any(|u| u.path == "700$4 zz9"));
    let made = agents(&got[0].record, EventKind::Production);
    assert_eq!(made, [("Leroy, Luc", Role::Contributor)]);
}
