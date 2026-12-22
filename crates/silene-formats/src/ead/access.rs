//! Whether a condition of access, written for readers, closes a unit.

use crate::text::fold;
use silene_model::Point;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Access {
    Open,
    Closed,
    /// Restricts a part it does not name, or is not understood.
    Unclear,
}

/// Said to deny a restriction: taken out before looking for one.
const DENIED: &[&str] = &[
    "no restriction",
    "no access restriction",
    "no known access restriction",
    "no known restriction",
    "not restricted",
    "without restriction",
    "without any restriction",
    "unrestricted",
    "sans restriction",
    "aucune restriction",
    "pas de restriction",
    "ohne einschrankung",
    "keine einschrankung",
];
const CLOSED: &[&str] = &[
    "non communicable",
    "non-communicable",
    "non consultable",
    "pas communicable",
    "pas consultable",
    "incommunicable",
    "communicable a partir",
    "communicable en ",
    "communicable apres",
    "communicable dans",
    "communicable seulement",
    "communicable au terme",
    "communicable au bout",
    "communicables a partir",
    "communicables apres",
    "communication interdite",
    "consultation interdite",
    "acces interdit",
    "acces restreint",
    "communication restreinte",
    "a restriction",
    "acces reserve",
    "communication reservee",
    "derogation",
    "autorisation",
    "delai de communicabilite",
    "delai legal",
    "de la communication",
    "confidentiel",
    "embargo",
    "restricted",
    "restrictions apply",
    "closed",
    "not open",
    "not public",
    "non public",
    "pas public",
    "non libre",
    "pas libre",
    "sealed",
    "confidential",
    "permission",
    "may not be consulted",
    "access denied",
    "gesperrt",
    "sperrfrist",
    "schutzfrist",
    "riservato",
    "restringido",
];
/// The original may not be handled, or a copy is missing: the unit itself may
/// well be known to all.
const UNSURE: &[&str] = &[
    "not available",
    "not accessible",
    "non accessible",
    "pas accessible",
    "inaccessible",
    "unavailable",
];
/// The condition bears on some of the unit only.
const PARTIAL: &[&str] = &[
    "some ",
    "portions",
    "part of",
    "certain ",
    "certains",
    "certaines",
    "partiellement",
    "en partie",
    "une partie",
    "sauf",
    "except",
    "a l'exclusion",
    "hormis",
    "boxes ",
    "a few",
    "select materials",
    "original",
    "open for research",
    "open to research",
    "librement communicable",
];
const OPEN: &[&str] = &[
    "open",
    "communicable",
    "consultable",
    "libre",
    "public",
    "available",
    "accessible",
    "frei",
];

/// `today` lets a term that has passed stop closing the unit; without it any
/// term closes. The year of a law or of a gift is no term.
pub(super) fn judge(text: &str, today: Option<Point>) -> Access {
    let mut words = fold(text);
    let before = words.len();
    for phrase in DENIED {
        words = words.replace(phrase, " ");
    }
    let denied = words.len() != before;
    let has = |list: &[&str]| list.iter().any(|p| words.contains(p));
    if has(CLOSED) {
        let past = |y| today.is_some_and(|t| y < t.year);
        return if last_year(&words).is_some_and(past) && has_term(&words) {
            Access::Open
        } else if has(PARTIAL) && !words.contains("not open") {
            Access::Unclear
        } else {
            Access::Closed
        };
    }
    if has(UNSURE) {
        return Access::Unclear;
    }
    if denied || has(OPEN) {
        Access::Open
    } else {
        Access::Unclear
    }
}

/// Words that end a closure by the year that follows them, after a word that
/// closes.
const UNTIL: &[&str] = &["until", "till", "jusqu'en", "jusqu'au", "jusqu'a", "bis"];
/// Those that do so just after "communicable" or "open", as said here.
const AFTER_NOT: &[&str] = &["avant", "before", "until"];
const AFTER_YES: &[&str] = &["a partir", "en", "des", "apres", "after", "from", "on"];
/// What stands between such a word and its year.
const OF_A_DATE: &[&str] = &[
    "le",
    "la",
    "l'annee",
    "du",
    "de",
    "des",
    "d'",
    "au",
    "the",
    "of",
    "end",
    "fin",
    "1er",
    "zum",
    "31st",
    "1st",
    "janvier",
    "fevrier",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "aout",
    "septembre",
    "octobre",
    "novembre",
    "decembre",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "januar",
    "februar",
    "marz",
    "juni",
    "juli",
    "oktober",
    "dezember",
];

/// Whether a year is said to end the closure.
fn has_term(text: &str) -> bool {
    let words: Vec<&str> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    (0..words.len()).any(|at| {
        let word = words[at];
        if last_year(word).is_none() {
            return false;
        }
        let of_a_date =
            |w: &&&str| OF_A_DATE.contains(*w) || (w.len() <= 2 && w.parse::<u8>().is_ok());
        let skipped = words[..at].iter().rev().take_while(of_a_date).count();
        let mut before = &words[..at - skipped];
        // "a partir", "communicable en", "communicable des".
        let of_a_date = &words[at - skipped..at];
        if before.last().is_some_and(|w| is_open(w)) && of_a_date.first() == Some(&"des") {
            before = &words[..=at - skipped];
        }
        let (term, before) = match before {
            [before @ .., "a", "partir"] => ("a partir", before),
            [before @ .., term] => (*term, before),
            [] => return false,
        };
        let said = before.iter().rposition(|w| is_open(w));
        let just = said.is_some_and(|i| i + 1 == before.len());
        let refused = said
            .and_then(|i| before.get(i.checked_sub(1)?))
            .is_some_and(|w| matches!(*w, "non" | "pas" | "not"));
        (just && refused && AFTER_NOT.contains(&term))
            || (just && !refused && AFTER_YES.contains(&term))
            || (UNTIL.contains(&term)
                && CLOSED
                    .iter()
                    .any(|c| before.join(" ").contains(c.trim_end())))
    })
}

fn is_open(word: &str) -> bool {
    let word = word.trim_end_matches('s');
    matches!(word, "communicable" | "consultable" | "open")
}

fn last_year(text: &str) -> Option<i32> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|w| w.len() == 4)
        .filter_map(|w| w.parse().ok())
        .filter(|y| (1800..2300).contains(y))
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn judges_what_finding_aids_write() {
        for (text, want) in [
            ("Open for research.", Access::Open),
            ("Open for research use without restrictions.", Access::Open),
            ("There are no access restrictions.", Access::Open),
            ("Communicable", Access::Open),
            ("Librement communicable.", Access::Open),
            ("Aucune restriction d'accès.", Access::Open),
            ("Non communicable avant 2045", Access::Closed),
            ("Communicable à partir du 1er janvier 2051.", Access::Closed),
            ("Délai de communicabilité : 50 ans.", Access::Closed),
            (
                "Consultation sur autorisation du propriétaire.",
                Access::Closed,
            ),
            ("Closed until 2060.", Access::Closed),
            ("Restricted until January 1, 2040", Access::Closed),
            ("Access restricted. Contact the archivist.", Access::Closed),
            (
                "Open for research. Boxes 3-5 are restricted.",
                Access::Unclear,
            ),
            ("The CD is not available for patron use.", Access::Unclear),
            ("Not open for research.", Access::Closed),
            (
                "Communicable, sauf les dossiers non communicables.",
                Access::Unclear,
            ),
            ("Selon le règlement de la salle de lecture", Access::Unclear),
            ("Not public.", Access::Closed),
            ("Accès non libre", Access::Closed),
            ("Original non accessible.", Access::Unclear),
        ] {
            assert_eq!(judge(text, None), want, "{text}");
        }
        let today = Some(Point::year(2026));
        assert_eq!(judge("Non communicable avant 1995", today), Access::Open);
        assert_eq!(judge("Non communicable avant 2045", today), Access::Closed);
        assert_eq!(judge("Non communicable avant 1995", None), Access::Closed);
        assert_eq!(judge("Closed", today), Access::Closed);
        for (text, want) in [
            ("Communicable à partir du 1er janvier 2011.", Access::Open),
            ("Restricted until January 1, 2010", Access::Open),
            ("Closed until 31.12.2025", Access::Open),
            ("Not open before 2010", Access::Open),
            ("Gesperrt bis 2010", Access::Open),
            // Years that end nothing: a law, a gift, the papers' own.
            (
                "Non communicable : 75 ans, loi n° 2008-696 du 15 juillet 2008.",
                Access::Closed,
            ),
            (
                "Access restricted. Gift of the family, 1987.",
                Access::Closed,
            ),
            (
                "Délai de communicabilité de 100 ans à compter de 1995.",
                Access::Closed,
            ),
            (
                "Dossiers de 1950 à 1970 : non communicables.",
                Access::Closed,
            ),
            ("Papers until 1990 are restricted.", Access::Closed),
            ("Non communicable avant 1995 ni avant 2045", Access::Closed),
            ("Non communicable à partir de 1990", Access::Closed),
        ] {
            assert_eq!(judge(text, today), want, "{text}");
        }
    }
}
