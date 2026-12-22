#![allow(clippy::unwrap_used)]

mod shared;

use shared::{all, data, mutate, published, site, through};
use silene_formats::{ReadError, ead, xml};
use silene_model::*;
use silene_policy::Published;
use std::{
    io::{BufReader, Read},
    ops::ControlFlow,
    time::{Duration, Instant},
};

fn read(bytes: &[u8]) -> Result<Vec<SourceRecord>, ReadError> {
    let options = ead::Options {
        today: Some(Point::year(2026)),
        fallback_id: None,
    };
    all(|sink| ead::read(bytes, &options, sink)).map(|(records, _)| records)
}

fn hidden(r: &SourceRecord) -> bool {
    matches!(r.visibility, Visibility::Hidden(_))
}

fn titled<'a>(records: &'a [SourceRecord], title: &str) -> &'a SourceRecord {
    let found = records
        .iter()
        .find(|r| r.record.title().is_some_and(|t| t.value == title));
    found.unwrap_or_else(|| panic!("{title}"))
}

#[test]
fn a_real_finding_aid_in_ead_2002() {
    let records = read(&data("ead/rac-FA030.xml")).unwrap();
    let fonds = records.last().unwrap();
    assert_eq!(fonds.record.id, "FA030.xml");
    assert_eq!(
        fonds.record.title().unwrap().value,
        "George E. Vincent papers"
    );
    let bulletin = titled(&records, "Vincent Family Bulletin");
    let archival = bulletin.record.archival.as_ref().unwrap();
    assert_eq!(archival.level.as_deref(), Some("file"));
    assert_eq!(
        archival.ancestors[0].record_id.as_deref(),
        Some("FA030.xml")
    );
    // The condition of access of the fonds holds for its files.
    assert!(archival.access[0].value.starts_with("Open for research"));
    // Boxes are withheld by name.
    assert_eq!(bulletin.sensitive[0].kind, SensitiveKind::Storage);
    let internal = &bulletin.record.identifiers[0];
    assert_eq!(
        internal.kind,
        IdentifierKind::Other,
        "an ArchivesSpace address"
    );
}

#[test]
fn two_real_finding_aids_in_ead3() {
    let records = read(&data("ead/ead3-C1571.xml")).unwrap();
    assert_eq!(records.len(), 13);
    let letters = titled(&records, "Correspondence");
    let date = letters.record.events[0].date.as_ref().unwrap();
    assert_eq!(date.show(), "1945-2005");
    assert_eq!(letters.record.notes[0].text.value, "3 boxes One partial.");
    let records = read(&data("ead/ead3-mc00022.xml")).unwrap();
    assert_eq!(records.len(), 32);
    let deep = titled(&records, "Letters");
    let above = &deep.record.archival.as_ref().unwrap().ancestors;
    assert_eq!(above.len(), 2);
}

const AID: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE ead PUBLIC "+//ISBN 1-931666-00-8//DTD ead.dtd (Encoded Archival Description (EAD) Version 2002)//EN" "ead.dtd">
<ead><eadheader><eadid>FR-1</eadid></eadheader>
<archdesc level="fonds"><did><unitid>1 J</unitid><unittitle>Fonds Durand &amp; fils</unittitle>
  <unitdate normal="1850/1914">1850-1914</unitdate><physloc>Magasin 3</physloc>
  <origination><persname role="producteur">Durand, Zo&eacute;</persname></origination></did>
  <accessrestrict><p>Librement communicable.</p></accessrestrict>
<dsc><c01 level="series" id="s1"><did><unittitle>Lettres</unittitle></did>
    <c02><did><unitid>1 J 1</unitid><unittitle>Ouvertes</unittitle></did></c02>
    <c02><did><unitid>1 J 2</unitid><unittitle>Fermées</unittitle></did>
      <accessrestrict><p>Non communicable avant 2050.</p></accessrestrict>
      <c03><did><unittitle>Sous les fermées</unittitle></did></c03></c02>
    <c02 audience="internal"><did><unittitle>Interne</unittitle></did>
      <c03><did><unittitle>Sous interne</unittitle></did></c03></c02>
    <c02><did><unittitle>Échues</unittitle><note audience="internal"><p>CANARY</p></note></did>
      <accessrestrict><p>Non communicable avant 2010.</p></accessrestrict></c02>
</c01></dsc></archdesc></ead>"#;

#[test]
fn conditions_of_access_go_down_the_tree() {
    let records = read(AID.as_bytes()).unwrap();
    assert_eq!(records.len(), 8);
    for (title, expected) in [
        ("Lettres", false),
        ("Ouvertes", false),
        ("Fermées", true),
        ("Sous les fermées", true),
        ("Interne", true),
        ("Sous interne", true),
        ("Échues", false),
        ("Fonds Durand & fils", false),
    ] {
        assert_eq!(hidden(titled(&records, title)), expected, "{title}");
    }
    assert!(!format!("{records:?}").contains("CANARY"));
    assert!(!format!("{records:?}").contains("Magasin 3"));
    let fonds = &titled(&records, "Fonds Durand & fils").record;
    let maker = fonds.makers().next().unwrap();
    assert_eq!(maker.agent.first_name(), Some("Durand, Zoé"));
    // Without today's date, a term is a term.
    let blind = all(|sink| ead::read(AID.as_bytes(), &ead::Options::default(), sink));
    assert!(hidden(titled(&blind.unwrap().0, "Échues")));
}

#[test]
fn a_closed_unit_is_not_named_by_the_open_ones_below_it() {
    let aid = AID.replace(
        "<c03><did><unittitle>Sous les fermées</unittitle></did></c03>",
        "<c03><did><unittitle>Sous les fermées</unittitle></did>
           <accessrestrict><p>Librement communicable.</p></accessrestrict></c03>",
    );
    let records = read(aid.as_bytes()).unwrap();
    assert!(hidden(titled(&records, "Fermées")));
    let below = titled(&records, "Sous les fermées");
    assert!(!hidden(below));
    let said = format!("{:?}", below.record);
    assert!(said.contains("Lettres"), "{said}");
    assert!(!said.contains("\"Fermées\""), "{said}");
}

#[test]
fn refuses_what_it_cannot_judge_or_must_not_expand() {
    let late = AID.replace(
        "</dsc>",
        "</dsc><accessrestrict><p>Non communicable.</p></accessrestrict>",
    );
    assert!(read(late.as_bytes()).is_err(), "a condition after the fact");
    let entity = AID.replace("\"ead.dtd\">", "\"ead.dtd\" [<!ENTITY e \"x\">]>");
    assert!(read(entity.as_bytes()).is_err());
    assert!(read(b"<ead><eadheader/></ead>").is_err());
}

/// A finding aid of any size, never held in memory.
struct Endless {
    left: usize,
    ready: Vec<u8>,
    at: usize,
}

impl Read for Endless {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at == self.ready.len() {
            self.at = 0;
            self.ready = match self.left {
                0 => Vec::new(),
                1 => b"</dsc></archdesc></ead>".to_vec(),
                n => format!(
                    "<c level='file'><did><unitid>{n}</unitid><unittitle>File {n}</unittitle>\
                     <unitdate>1900-1910</unitdate></did><scopecontent><p>{}</p></scopecontent></c>",
                    "text ".repeat(100)
                )
                .into_bytes(),
            };
            self.left = self.left.saturating_sub(1);
        }
        let n = out.len().min(self.ready.len() - self.at);
        out[..n].copy_from_slice(&self.ready[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

fn resident() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|l| l.starts_with("VmRSS"));
    line.and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        .unwrap_or(0)
}

#[test]
fn a_hundred_thousand_components_in_bounded_memory() {
    const N: usize = 100_000;
    let input = Endless {
        left: N + 1,
        ready: b"<ead><archdesc level='fonds'><did><unitid>F</unitid></did><dsc>".to_vec(),
        at: 0,
    };
    let before = resident();
    let (mut seen, mut most) = (0, 0);
    let summary = ead::read(BufReader::new(input), &ead::Options::default(), &mut |r| {
        assert_eq!(r.record.notes.len(), usize::from(r.record.id != "F"));
        seen += 1;
        if seen % 1000 == 0 {
            most = most.max(resident());
        }
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!((summary.read, seen), (N + 1, N + 1));
    let grown = most.saturating_sub(before) / 1024;
    println!("60 MB of EAD read with {grown} MB more");
    assert!(grown < 64, "{grown} MB");
}

/// The tree of a finding aid, from its top, with what the policy publishes.
fn tree(records: Vec<SourceRecord>) -> Vec<(usize, Published)> {
    let mut nodes: Vec<(usize, Published)> = records
        .into_iter()
        .filter(|r| !hidden(r))
        .map(|r| {
            let depth = r.record.archival.as_ref().map_or(0, |a| a.ancestors.len());
            (depth, published(r))
        })
        .collect();
    nodes.rotate_right(1);
    nodes
}

fn written(bytes: &[u8]) -> String {
    let mut out = Vec::new();
    ead::write(tree(read(bytes).unwrap()), &site(), &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn finding_aids() -> Vec<String> {
    let mut out = vec![written(AID.as_bytes())];
    for name in ["rac-FA030", "ead3-mc00022", "atom"] {
        out.push(written(&data(&format!("ead/{name}.xml"))));
    }
    out
}

#[test]
fn what_is_written_reads_back_the_same() {
    let text = written(AID.as_bytes());
    assert!(!text.contains("Ferm") && !text.contains("nterne"));
    let back = read(text.as_bytes()).unwrap();
    let titles: Vec<&str> = back
        .iter()
        .map(|r| r.record.title().unwrap().value.as_str())
        .collect();
    assert_eq!(
        titles,
        ["Lettres", "Ouvertes", "Échues", "Fonds Durand & fils"]
    );
    let above = |r: &SourceRecord| r.record.archival.as_ref().unwrap().ancestors.len();
    assert_eq!(back.iter().map(above).collect::<Vec<_>>(), [1, 2, 2, 0]);
    let root = xml::parse(text.as_bytes()).unwrap();
    let date = root.descendants("unitdate")[0];
    assert_eq!(date.attr("normal"), Some("1850/1914"));
    let id = root.descendants("eadid")[0];
    assert!(
        id.attr("url")
            .unwrap()
            .starts_with("https://archives.example.org/")
    );

    let source = read(&data("ead/ead3-mc00022.xml")).unwrap();
    let back = read(written(&data("ead/ead3-mc00022.xml")).as_bytes()).unwrap();
    assert_eq!(source.len(), back.len());
}

#[test]
fn one_fonds_a_file() {
    let node = |depth| (depth, tree(read(AID.as_bytes()).unwrap()).remove(0).1);
    let mut sink = Vec::new();
    assert!(ead::write([], &site(), &mut sink).is_err());
    assert!(ead::write([node(1)], &site(), &mut sink).is_err());
    assert!(ead::write([node(0), node(0)], &site(), &mut sink).is_err());
    // A parent the policy refused leaves its children under the next one up.
    let mut out = Vec::new();
    ead::write([node(0), node(3), node(1)], &site(), &mut out).unwrap();
    let root = xml::parse(&out[..]).unwrap();
    assert_eq!(root.descendants("dsc")[0].all("c").count(), 2);
}

#[test]
#[ignore = "needs xmllint and the official schemas"]
fn finding_aids_written_are_valid() {
    shared::validate("ead.xsd", &finding_aids());
}

#[test]
fn many_conditions_above_many_units_are_read_soon() {
    let many = "<accessrestrict><p>Librement communicable.</p></accessrestrict>".repeat(1000);
    let units = "<c><did><unittitle>A</unittitle></did></c>".repeat(1000);
    let aid = format!(
        "<ead><eadheader><eadid>F</eadid></eadheader><archdesc level=\"fonds\">\
         <did><unittitle>F</unittitle></did>{many}<dsc>{units}</dsc></archdesc></ead>"
    );
    let options = ead::Options {
        today: Some(Point::year(2026)),
        fallback_id: None,
    };
    let start = Instant::now();
    let summary = ead::read(aid.as_bytes(), &options, &mut |r| {
        assert_eq!(r.record.archival.unwrap().access.len(), 1000);
        ControlFlow::Continue(())
    });
    assert_eq!(summary.unwrap().read, 1001);
    assert!(start.elapsed() < Duration::from_secs(30));
}

#[test]
fn damaged_input_never_panics() {
    let options = ead::Options {
        today: Some(Point::year(2026)),
        fallback_id: None,
    };
    for sound in [AID.as_bytes().to_vec(), data("ead/ead3-mc00022.xml")] {
        mutate(&sound, 600, |bytes| {
            through(|sink| ead::read(bytes, &options, sink));
        });
    }
}

#[test]
fn what_is_marked_internal_hides_all_it_holds() {
    let ead = |ead: &str, dsc: &str| {
        let xml = format!(
            "<ead {ead}><eadheader><eadid>f</eadid></eadheader><archdesc level='fonds'><did>\
             <unittitle>Papers</unittitle></did><dsc {dsc}><c01><did><unittitle>Letters</unittitle></did>\
             <c02><did><unittitle>One</unittitle></did></c02></c01></dsc></archdesc></ead>"
        );
        let records = read(xml.as_bytes()).unwrap();
        ["Papers", "Letters", "One"].map(|t| hidden(titled(&records, t)))
    };
    let internal = "audience='internal'";
    assert_eq!(ead("", ""), [false; 3]);
    // How ArchivesSpace writes a resource that is not published.
    assert_eq!(ead(internal, ""), [true; 3]);
    assert_eq!(ead("", internal), [false, true, true]);
}

#[test]
fn a_description_beside_its_measures_is_kept() {
    let xml = "<ead><archdesc level='fonds'><did><unitid>1985-0042</unitid><unittitle>Plans</unittitle>\
        <physdesc>Parchemin, <extent>3 plans</extent> et un cadre</physdesc></did></archdesc></ead>";
    let read = &read(xml.as_bytes()).unwrap()[0].record;
    assert_eq!(read.notes[0].text.value, "Parchemin, 3 plans et un cadre");
    assert_eq!(read.identifiers[0].kind, IdentifierKind::CallNumber);
}
