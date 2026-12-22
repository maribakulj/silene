//! What an agent did, from the codes of MARC 21 and UNIMARC.

use silene_model::{Certainty, Concept, Role, Text};

struct Relator {
    marc21: &'static str,
    unimarc: &'static str,
    role: Role,
    en: &'static str,
    fr: &'static str,
}

macro_rules! relators {
    ($($marc21:literal $unimarc:literal $role:ident $en:literal $fr:literal)*) => {
        &[$(Relator { marc21: $marc21, unimarc: $unimarc, role: Role::$role, en: $en, fr: $fr }),*]
    };
}

/// An empty code: the other format has no such role. Only the roles a
/// catalogue names as authorship are `Creator`.
const RELATORS: &[Relator] = relators! {
    "act" "005" Contributor "actor" "acteur"
    "adp" "010" Contributor "adapter" "adaptateur"
    "anm" "018" Contributor "animator" "auteur de l'animation"
    "ann" "020" Contributor "annotator" "annotateur"
    "arr" "030" Contributor "arranger" "arrangeur"
    "art" "040" Creator "artist" "artiste"
    "asg" "050" Other "assignee" "cessionnaire de droits"
    "asn" "060" Other "associated name" "nom associé"
    "auc" "065" Other "auctioneer" "commissaire-priseur"
    "aut" "070" Creator "author" "auteur"
    "aqt" "072" Contributor "author in quotations" "auteur d'une citation"
    "aft" "075" Contributor "author of afterword" "postfacier"
    "aui" "080" Contributor "author of introduction" "préfacier"
    "aud" "090" Contributor "author of dialog" "dialoguiste"
    "ant" "100" Other "bibliographic antecedent" "auteur de l'œuvre adaptée"
    "bnd" "110" Contributor "binder" "relieur"
    "bdd" "120" Contributor "binding designer" "concepteur de la reliure"
    "bkd" "130" Contributor "book designer" "maquettiste"
    "bjd" "140" Contributor "bookjacket designer" "concepteur de la jaquette"
    "bpd" "150" Contributor "bookplate designer" "concepteur de l'ex-libris"
    "bsl" "160" Publisher "bookseller" "libraire"
    "cll" "170" Contributor "calligrapher" "calligraphe"
    "ctg" "180" Creator "cartographer" "cartographe"
    "cns" "190" Other "censor" "censeur"
    "cng" "195" Contributor "cinematographer" "directeur de la photographie"
    "chr" "200" Creator "choreographer" "chorégraphe"
    "clb" "205" Contributor "collaborator" "collaborateur"
    "ctb" "205" Contributor "contributor" "collaborateur"
    "cmm" "210" Contributor "commentator" "commentateur"
    "cwt" "212" Contributor "commentator for written text" "commentateur"
    "com" "220" Contributor "compiler" "compilateur"
    "cmp" "230" Creator "composer" "compositeur"
    "cmt" "240" Contributor "compositor" "compositeur d'imprimerie"
    "ccp" "245" Creator "conceptor" "concepteur"
    "cnd" "250" Contributor "conductor" "chef d'orchestre"
    "csl" "255" Contributor "consultant" "consultant"
    "" "257" Contributor "continuator" "continuateur"
    "cph" "260" Other "copyright holder" "titulaire du droit d'auteur"
    "crr" "270" Contributor "corrector" "correcteur"
    "cur" "273" Curator "curator" "commissaire d'exposition"
    "dnc" "275" Contributor "dancer" "danseur"
    "dte" "280" Other "dedicatee" "dédicataire"
    "dto" "290" Other "dedicator" "dédicateur"
    "dgg" "295" Other "degree granting institution" "organisme de soutenance"
    "drt" "300" Creator "director" "réalisateur"
    "fmd" "300" Creator "film director" "réalisateur"
    "tld" "300" Creator "television director" "réalisateur"
    "sgd" "300" Contributor "stage director" "metteur en scène"
    "dis" "305" Creator "dissertant" "candidat"
    "dst" "310" Publisher "distributor" "distributeur"
    "dnr" "320" PreviousOwner "donor" "donateur"
    "edt" "340" Contributor "editor" "éditeur scientifique"
    "edc" "340" Contributor "editor of compilation" "éditeur scientifique"
    "egr" "350" Contributor "engraver" "graveur"
    "etr" "360" Contributor "etcher" "aquafortiste"
    "exp" "365" Other "expert" "expert"
    "flm" "370" Contributor "film editor" "monteur"
    "frg" "380" Contributor "forger" "faussaire"
    "fmo" "390" PreviousOwner "former owner" "ancien possesseur"
    "own" "390" PreviousOwner "owner" "possesseur"
    "sll" "" PreviousOwner "seller" "vendeur"
    "len" "" PreviousOwner "lender" "prêteur"
    "dpt" "" PreviousOwner "depositor" "déposant"
    "fnd" "400" Other "funder" "mécène"
    "gra" "410" Contributor "graphic technician" "technicien graphique"
    "ill" "440" Contributor "illustrator" "illustrateur"
    "ilu" "430" Contributor "illuminator" "enlumineur"
    "hnr" "420" Other "honoree" "personne honorée"
    "ins" "450" Other "inscriber" "auteur de l'envoi"
    "ive" "460" Contributor "interviewee" "personne interviewée"
    "ivr" "470" Contributor "interviewer" "intervieweur"
    "lbt" "480" Creator "librettist" "librettiste"
    "lee" "490" Other "licensee" "licencié"
    "lso" "500" Other "licensor" "concédant de licence"
    "ltg" "510" Contributor "lithographer" "lithographe"
    "lyr" "520" Creator "lyricist" "parolier"
    "mte" "530" Contributor "metal-engraver" "graveur sur métal"
    "mus" "545" Contributor "musician" "musicien"
    "nrt" "550" Contributor "narrator" "narrateur"
    "opn" "555" Contributor "opponent" "membre du jury"
    "orm" "557" Organizer "organizer" "organisateur"
    "org" "560" Other "originator" "instigateur"
    "oth" "570" Other "other" "autre"
    "ppm" "580" Contributor "papermaker" "fabricant du papier"
    "prf" "590" Contributor "performer" "interprète"
    "rth" "595" Contributor "research team head" "directeur de la recherche"
    "pht" "600" Photographer "photographer" "photographe"
    "pre" "605" Contributor "presenter" "présentateur"
    "prt" "610" Printer "printer" "imprimeur"
    "pop" "620" Printer "printer of plates" "imprimeur des planches"
    "pro" "630" Contributor "producer" "producteur"
    "prn" "" Contributor "production company" "société de production"
    "prd" "633" Contributor "production personnel" "membre de l'équipe de production"
    "prg" "635" Contributor "programmer" "programmeur"
    "pfr" "640" Contributor "proofreader" "correcteur sur épreuves"
    "pbl" "650" Publisher "publisher" "éditeur"
    "pbd" "651" Contributor "publishing director" "directeur de publication"
    "rcp" "660" Other "addressee" "destinataire de lettres"
    "rce" "670" Contributor "recording engineer" "ingénieur du son"
    "rth" "673" Contributor "research team head" "responsable de l'équipe de recherche"
    "rev" "675" Contributor "reviewer" "critique"
    "rtm" "677" Contributor "research team member" "membre de l'équipe de recherche"
    "rbr" "680" Contributor "rubricator" "rubricateur"
    "aus" "690" Creator "screenwriter" "scénariste"
    "sad" "695" Contributor "scientific advisor" "conseiller scientifique"
    "scr" "700" Contributor "scribe" "copiste"
    "scl" "705" Creator "sculptor" "sculpteur"
    "sec" "710" Contributor "secretary" "secrétaire"
    "sgn" "720" Other "signer" "signataire"
    "sng" "721" Contributor "singer" "chanteur"
    "spn" "723" Other "sponsor" "parrain"
    "pat" "723" Commissioner "patron" "commanditaire"
    "ths" "727" Contributor "thesis advisor" "directeur de thèse"
    "trl" "730" Contributor "translator" "traducteur"
    "tyd" "740" Contributor "type designer" "concepteur de caractères"
    "tyg" "750" Contributor "typographer" "typographe"
    "voc" "755" Contributor "vocalist" "vocaliste"
    "wde" "760" Contributor "wood-engraver" "graveur sur bois"
    "wam" "770" Contributor "writer of accompanying material" "auteur du matériel d'accompagnement"
    "arc" "" Creator "architect" "architecte"
    "cre" "" Creator "creator" "créateur"
    "col" "" Other "collector" "collectionneur"
    "drm" "" Contributor "draftsman" "dessinateur"
    "his" "" Other "host institution" "établissement d'accueil"
    "isb" "" Other "issuing body" "collectivité éditrice"
    "ltr" "" Other "letterer" "lettreur"
    "mfr" "" Contributor "manufacturer" "fabricant"
    "prm" "" Contributor "printmaker" "graveur"
    "rst" "" Restorer "restorationist" "restaurateur"
    "wit" "" Other "witness" "témoin"
};

fn labels(r: &Relator) -> Concept {
    Concept {
        labels: vec![
            Text::with_lang(r.en, Some("en")),
            Text::with_lang(r.fr, Some("fr")),
        ],
        ids: Vec::new(),
        ..Concept::default()
    }
}

/// From a three-letter code or its address, or a UNIMARC number.
pub fn by_code(code: &str) -> Option<(Role, Concept)> {
    let code = code.trim().trim_end_matches('/');
    let code = code.rsplit('/').next().unwrap_or(code).to_lowercase();
    if code.is_empty() {
        return None;
    }
    // A film's credits and a book's name some roles alike: the first wins.
    RELATORS
        .iter()
        .find(|r| r.marc21 == code || r.unimarc == code)
        .map(|r| (r.role, labels(r)))
}

/// From the word a catalogue writes ("author,", "traducteur"). An unknown
/// word is a role all the same: the caller keeps it.
pub fn by_term(term: &str) -> Option<Role> {
    let term = term
        .trim()
        .trim_end_matches(['.', ',', ':', ';'])
        .to_lowercase();
    RELATORS
        .iter()
        .find(|r| r.en == term || r.fr == term)
        .map(|r| r.role)
        .or(match term.as_str() {
            "auteur du texte" | "autrice" | "writer" | "auteur ou responsable intellectuel" => {
                Some(Role::Creator)
            }
            "ed" | "ill" | "tr" | "trans" | "comp" | "joint editor" | "publisher's editor"
            | "editor in chief" => Some(Role::Contributor),
            "joint author" | "co-author" => Some(Role::Creator),
            _ => None,
        })
}

/// The code or the word for an author given as a guess: its label, and how
/// much is held of it.
pub fn doubtful(word: &str) -> Option<(Concept, Certainty)> {
    let word = word.rsplit('/').next()?.to_lowercase();
    let (label, certainty) = match word.trim_matches([' ', '.', ',']) {
        "att" | "attributed name" => ("attributed name", Certainty::Stated),
        "dub" | "dubious author" => ("dubious author", Certainty::Uncertain),
        _ => return None,
    };
    Some((Concept::label(label), certainty))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_words_give_roles() {
        assert_eq!(by_code("aut").map(|r| r.0), Some(Role::Creator));
        assert_eq!(by_code("070").map(|r| r.0), Some(Role::Creator));
        assert_eq!(by_code("730").map(|r| r.0), Some(Role::Contributor));
        assert_eq!(by_code("390").map(|r| r.0), Some(Role::PreviousOwner));
        assert_eq!(
            by_code("http://id.loc.gov/vocabulary/relators/trl").map(|r| r.0),
            Some(Role::Contributor)
        );
        assert_eq!(by_code(""), None);
        assert_eq!(by_term("Author,"), Some(Role::Creator));
        assert_eq!(by_term("traducteur"), Some(Role::Contributor));
        assert_eq!(by_term("gardener"), None);
    }

    #[test]
    fn no_code_has_two_meanings() {
        let mut seen = std::collections::BTreeMap::new();
        for r in RELATORS.iter().filter(|r| !r.marc21.is_empty()) {
            if let Some(role) = seen.insert(r.marc21, r.role) {
                assert_eq!(role, r.role, "{}", r.marc21);
            }
        }
    }
}
