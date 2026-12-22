//! What the CIDOC CRM and Linked Art writers share: how a statement of the
//! record is read, and the concepts of the AAT that name its parts. Each
//! identifier was read back from vocab.getty.edu on 2026-12-22.

use silene_model::*;

pub(crate) const AAT: &str = "http://vocab.getty.edu/aat/";

/// The number of a concept of the AAT, and its label.
pub(crate) type Term = (u32, &'static str);

/// How far a participation goes: only the first makes the agent an actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stance {
    /// The source says they did it.
    Did,
    /// Someone attributes it to them: an opinion, shown as such.
    Attributed,
    /// Somebody else did it, under their influence.
    Influenced,
}

pub(crate) fn stance(p: &Participation) -> Stance {
    match p.attribution {
        Attribution::Direct if !doubted(p) => Stance::Did,
        Attribution::Direct | Attribution::AttributedTo | Attribution::FormerlyAttributedTo => {
            Stance::Attributed
        }
        Attribution::WorkshopOf
        | Attribution::CircleOf
        | Attribution::FollowerOf
        | Attribution::MannerOf
        | Attribution::After => Stance::Influenced,
    }
}

pub(crate) fn doubted(p: &Participation) -> bool {
    matches!(p.certainty, Certainty::Uncertain | Certainty::Superseded)
}

/// The qualifier of an attribution that is not plain.
pub(crate) fn qualifier(p: &Participation) -> Term {
    match p.attribution {
        _ if p.certainty == Certainty::Superseded => (300404270, "formerly attributed to"),
        Attribution::Direct => (300404272, "possibly by"),
        Attribution::AttributedTo => (300404269, "attributed to"),
        Attribution::FormerlyAttributedTo => (300404270, "formerly attributed to"),
        Attribution::WorkshopOf => (300404274, "workshop of"),
        Attribution::CircleOf => (300404283, "circle of"),
        Attribution::FollowerOf => (300404282, "follower of"),
        Attribution::MannerOf => (300404288, "manner of"),
        Attribution::After => (300404286, "after"),
    }
}

pub(crate) fn title_term(kind: TitleKind) -> Term {
    match kind {
        TitleKind::Preferred => (300404670, "preferred terms"),
        TitleKind::Alternative => (300417227, "alternate titles"),
        TitleKind::Former => (300417203, "former titles"),
        TitleKind::Translated => (300417194, "translated titles"),
        TitleKind::Subtitle => (300312006, "subtitles (titles or names)"),
    }
}

pub(crate) fn identifier_term(kind: IdentifierKind) -> Term {
    match kind {
        IdentifierKind::Inventory => (300312355, "accession numbers"),
        IdentifierKind::CallNumber => (300311706, "call numbers"),
        IdentifierKind::Isbn => (300417443, "ISBN"),
        IdentifierKind::Issn => (300417430, "ISSN"),
        IdentifierKind::Doi => (300417432, "DOI"),
        IdentifierKind::Local => (300435704, "record identifiers"),
        IdentifierKind::Ark | IdentifierKind::Other => (300404012, "unique identifiers"),
    }
}

pub(crate) fn note_term(kind: NoteKind) -> Term {
    match kind {
        NoteKind::Description => (300435416, "descriptive note"),
        NoteKind::Abstract => (300026032, "abstracts (summaries)"),
        NoteKind::Extent => (300435452, "physical description"),
        NoteKind::Materials => (300435429, "materials/technique description"),
        NoteKind::Inscription => (300435414, "inscription description"),
        NoteKind::Provenance => (300435438, "provenance description"),
        NoteKind::Exhibition => (300435424, "exhibitions description"),
        NoteKind::Bibliography => (300311705, "citations (bibliographic references)"),
        NoteKind::TableOfContents => (300195187, "tables of contents"),
        NoteKind::Condition => (300435425, "condition/examination description"),
        NoteKind::Internal | NoteKind::Other => (300435415, "remarks"),
    }
}

/// The kind of an activity the CRM has no class for.
pub(crate) fn event_term(kind: EventKind) -> Option<Term> {
    match kind {
        EventKind::Publication => Some((300054686, "publishing")),
        EventKind::Provenance => Some((300055863, "provenance (history of ownership)")),
        EventKind::Exhibition => Some((300054766, "exhibitions (events)")),
        _ => None,
    }
}

pub(crate) const BRIEF_TEXT: Term = (300418049, "brief texts");
pub(crate) const CREATOR: Term = (300435446, "creator description");
pub(crate) const NATIONALITY: Term = (300379842, "nationality");
pub(crate) const COLLECTION: Term = (300025976, "collections (object groupings)");
pub(crate) const EXHIBITION: Term = (300054766, "exhibitions (events)");
pub(crate) const CREDIT: Term = (300435418, "credit line");
pub(crate) const RIGHTS: Term = (300435434, "copyright/licensing statement");
pub(crate) const LOCATION: Term = (300435449, "current location description");
pub(crate) const DIMENSIONS: Term = (300435430, "dimensions description");
pub(crate) const EDITION: Term = (300435435, "edition description");
pub(crate) const ACCESS: Term = (300133046, "access");
pub(crate) const ARRANGEMENT: Term = (300444118, "arrangement description");
pub(crate) const CULTURE: Term = (300055768, "culture (concept)");
pub(crate) const CURATING: Term = (300054277, "curating");
pub(crate) const REMARKS: Term = (300435415, "remarks");
pub(crate) const DIGITAL_IMAGE: Term = (300215302, "digital images");
pub(crate) const WEB_PAGE: Term = (300264578, "Web pages (documents)");

pub(crate) fn aat(term: Term) -> String {
    format!("{AAT}{}", term.0)
}

/// Whether the whole is known by what it says rather than by its matter: an
/// edition, a file of a photo library. A print or a tape someone keeps is an
/// object.
pub(crate) fn is_conceptual(r: &Record) -> bool {
    match r.kind {
        Kind::Publication => true,
        Kind::Image | Kind::Audiovisual => {
            r.domain == Domain::Photo && r.materials.is_empty() && r.techniques.is_empty()
        }
        _ => false,
    }
}

/// The first or last instant of a bound.
pub(crate) fn instant(point: Point, last: bool) -> String {
    match last {
        true => format!("{}T23:59:59Z", point.last_day().to_iso()),
        false => format!("{}T00:00:00Z", point.first_day().to_iso()),
    }
}

/// What a date's bounds do not say by themselves.
pub(crate) fn reserve(date: &DateSpan) -> Option<&'static str> {
    match date.certainty {
        Certainty::Uncertain => Some("uncertain"),
        Certainty::Superseded => Some("no longer held"),
        _ if date.approximate => Some("approximate"),
        Certainty::Derived => Some("computed from the date as written"),
        Certainty::Stated => None,
    }
}

/// The name of an exhibition, when it has one of its own.
pub(crate) fn exhibition_name(event: &Event) -> Option<&Concept> {
    let label = event.label.as_ref()?;
    let generic = |v: &str| crate::vocab::meaning("event", v).is_some();
    let named = event.kind == EventKind::Exhibition
        && !label.labels.is_empty()
        && !label.labels.iter().any(|l| generic(&l.value));
    named.then_some(label)
}

/// An address the formats accept: what may not stand in one is escaped, and
/// what is no address at all gives nothing.
pub(crate) fn address(text: &str) -> Option<String> {
    let text = text.trim();
    let mut out = String::with_capacity(text.len());
    let mut fragment = false;
    for (at, c) in text.char_indices() {
        let hex = |n: usize| {
            text.as_bytes()
                .get(at + n)
                .is_some_and(u8::is_ascii_hexdigit)
        };
        let bad = match c {
            '%' => !(hex(1) && hex(2)),
            '#' => std::mem::replace(&mut fragment, true),
            '<' | '>' | '"' | '{' | '}' | '|' | '\\' | '^' | '`' | '[' | ']' => true,
            c => c.is_whitespace() || c.is_control(),
        };
        if bad {
            let mut bytes = [0; 4];
            for b in c.encode_utf8(&mut bytes).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    oxiri::Iri::parse(out).ok().map(oxiri::Iri::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_escaped_or_refused() {
        let of = |t: &str| address(t);
        assert_eq!(
            of("http://a.org/x y[1]#a#b").unwrap(),
            "http://a.org/x%20y%5B1%5D#a%23b"
        );
        assert_eq!(of("http://a.org/50%").unwrap(), "http://a.org/50%25");
        assert_eq!(of("http://a.org/é").unwrap(), "http://a.org/é");
        for no in ["", "rec/12", "::", "http://a:b/"] {
            assert_eq!(of(no), None, "{no}");
        }
    }

    #[test]
    fn instants_cover_the_whole_year() {
        let year = Point::year(-269);
        assert_eq!(instant(year, false), "-0269-01-01T00:00:00Z");
        assert_eq!(instant(year, true), "-0269-12-31T23:59:59Z");
    }
}
