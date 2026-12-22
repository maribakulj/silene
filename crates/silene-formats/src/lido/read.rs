use super::walk::{Walk, language};
use crate::{
    ReadError, ReadSummary, Sink,
    xml::{self, Element},
};
use silene_model::*;
use std::{io::BufRead, ops::ControlFlow};

const NO_FIELD: &str = "no field for it";

fn malformed(reason: &str) -> ReadError {
    ReadError::Malformed {
        format: "LIDO",
        reason: reason.to_owned(),
    }
}

/// Reads every `lido:lido` of a document, whatever wraps them (`lidoWrap`, an
/// OAI-PMH answer…), one at a time.
///
/// LIDO has no word for "may be published": the records come out as
/// [`Visibility::Unknown`] and an operator has to answer for the source.
pub fn read(input: impl BufRead, sink: Sink) -> Result<ReadSummary, ReadError> {
    let mut summary = ReadSummary::default();
    let mut position = 0;
    xml::read_elements(
        input,
        |ns, name| name == "lido" && (ns.contains("lido-schema.org") || ns.is_empty()),
        |e| {
            position += 1;
            match from_xml(&e) {
                Ok(record) => {
                    summary.read += 1;
                    sink(record)
                }
                Err(e) => {
                    summary.failed.push((position, e.to_string()));
                    ControlFlow::Continue(())
                }
            }
        },
    )?;
    Ok(summary)
}

/// Reads one `lido:lido` element already parsed. Same rules as [`read`].
pub fn from_xml(lido: &Element) -> Result<SourceRecord, ReadError> {
    if lido.name != "lido" {
        return Err(malformed("not a lido element"));
    }
    let walk = Walk::default();
    let mut record = Record {
        domain: Domain::Museum,
        ..Record::default()
    };
    for e in lido.all("lidoRecID") {
        walk.attr(e, "type");
        let source = walk.attr(e, "source").map(str::to_owned);
        let Some(value) = walk.value(e) else { continue };
        if record.id.is_empty() {
            record.id.clone_from(&value);
        }
        record.identifiers.push(Identifier {
            value,
            kind: IdentifierKind::Local,
            source,
        });
    }
    if record.id.is_empty() {
        return Err(malformed("a record without lidoRecID"));
    }
    for described in lido.all("descriptiveMetadata") {
        let lang = described.lang().map(language);
        for set in described
            .descendants("titleWrap")
            .into_iter()
            .flat_map(|w| w.all("titleSet"))
        {
            for e in set.all("appellationValue") {
                if let Some(text) = walk.text(e, lang.as_deref()) {
                    record.titles.push(Title {
                        text,
                        kind: TitleKind::Preferred,
                    });
                }
            }
        }
    }
    let mut out = SourceRecord::new(record, Visibility::Unknown);
    for path in walk.leftovers(lido) {
        out.not_read(path, NO_FIELD);
    }
    out.unread.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"<OAI-PMH xmlns="http://www.openarchives.org/OAI/2.0/"><record><metadata>
      <l:lido xmlns:l="http://www.lido-schema.org"><l:lidoRecID l:type="local" l:source="S">a/1</l:lidoRecID>
      <l:descriptiveMetadata xml:lang="fre"><l:objectIdentificationWrap><l:titleWrap><l:titleSet>
      <l:appellationValue>La Tour</l:appellationValue></l:titleSet></l:titleWrap>
      <l:x l:type="t">kept in sight</l:x></l:objectIdentificationWrap></l:descriptiveMetadata></l:lido>
      </metadata></record><record><l:lido xmlns:l="http://www.lido-schema.org"/></record></OAI-PMH>"#;

    #[test]
    fn reads_inside_a_wrapper_and_reports_the_rest() {
        let mut got = Vec::new();
        let summary = read(DOC.as_bytes(), &mut |r| {
            got.push(r);
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!((summary.read, summary.failed.len()), (1, 1));
        assert_eq!(got[0].record.id, "a/1");
        assert_eq!(got[0].visibility, Visibility::Unknown);
        assert_eq!(
            got[0].record.title(),
            Some(&Text::with_lang("La Tour", Some("fr")))
        );
        let paths: Vec<_> = got[0].unread.iter().map(|u| u.path.as_str()).collect();
        let x = "descriptiveMetadata/objectIdentificationWrap/x";
        assert_eq!(paths, [x.to_owned(), format!("{x}/@type")]);
    }
}
