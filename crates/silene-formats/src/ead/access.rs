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
const UNSURE: &[&str] = &["not available", "not accessible", "unavailable"];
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
/// term closes.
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
        return if last_year(&words).is_some_and(past) {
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
        ] {
            assert_eq!(judge(text, None), want, "{text}");
        }
        let today = Some(Point::year(2026));
        assert_eq!(judge("Non communicable avant 1995", today), Access::Open);
        assert_eq!(judge("Non communicable avant 2045", today), Access::Closed);
        assert_eq!(judge("Non communicable avant 1995", None), Access::Closed);
        assert_eq!(judge("Closed", today), Access::Closed);
    }
}
