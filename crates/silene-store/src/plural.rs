//! One form for the singular and the plural of a word, in French and English.
//!
//! No dictionary: a few rules, and lists of the words they would take for
//! another ("cours" is not the plural of "cour", nor "Georges" of "George").
//! A doubtful plural is left as it is written. Words come folded.

use std::{
    collections::{BTreeSet, HashSet},
    sync::LazyLock,
};

/// A final "s" that makes another word, or another name, when it goes.
const WHOLE: &str = " adams andrews angers apres barnes brooks carlos congres cours divers \
    edwards evans fils fonds georges goods gres hughes jacobs legs lens marcos mars \
    martins matthews mets mors news ours peters philips phillips plus pres ramos revers \
    richards roberts rogers santos sens simons stevens vers wells williams always pays ";

/// Endings where a final "s" seldom means a plural ("corpus", "tapis",
/// "matelas"): only these are plurals.
const PLURAL_US: &str = " absolus adieus apercus bambous barbus bisous bleus bossus caribous clous \
    contenus coucous cous ecrous ecus elus fichus flous fous gourous hindous inconnus \
    individus kangourous matous menus moustachus nus pneus recus revenus sapajous tatous tissus \
    toutous tribus trous verrous voyous ";
const PLURAL_IS: &str = " abris accomplis alibis amis apprentis balais beffrois bikinis \
    bistouris canaris colibris confettis convois cris defis delais demis emplois ennemis \
    ennuis envois essais etablis favoris fourmis geais graffitis infinis jeudis lois lundis mardis \
    maris midis nazis octrois oublis ouistitis palefrois parois partis plis quais raviolis remblais \
    replis rois safaris samedis samourais samurais skis taxis tournois vendredis ";
const PLURAL_AS: &str = " acacias agendas alpagas areas arenas auras bananas bandanas begonias cameras camelias cantatas \
    cinemas cobras cupolas dahlias dioramas divas dramas extras fantasias formulas fuchsias gorillas \
    guerillas hortensias ideas kippas lamas magnolias mandalas medias operas pagodas \
    pandas panoramas personas petunias piazzas pizzas pyjamas replicas schemas sepias sofas sonatas stigmas \
    stupas tiaras toccatas umbrellas verandas villas visas zebras ";

/// "-aux" is the plural of "-al", but for these.
const FROM_AIL: &str =
    " baux coraux emaux fermaux gemmaux soupiraux travaux vantaux ventaux vitraux ";
const FROM_AU: &str = " aloyaux boyaux esquimaux fabliaux gluaux gruaux hoyaux joyaux landaux \
    materiaux noyaux sarraux tuyaux ";
const WHOLE_AUX: &str = " chaux clairvaux faux marivaux roncevaux surtaux taux vaux ";
/// "-eux" and "-oux" are mostly adjectives, which do not change.
const PLURAL_X: &str = " adieux aveux bijoux cailloux camaieux cheveux choux enjeux epieux essieux \
    feux genoux hebreux hiboux jeux joujoux lieux milieux moyeux neveux pneux poux voeux ";

/// Words in "-y" that are names, or that French writes in "-ie" for another
/// thing.
const WHOLE_Y: &str =
    " barry betty charly emily jenny july lucy mary nancy party sally valery willy ";

/// English words in "-ss" take the "e" of their plural and of French
/// ("class", "classe", "classes"), but for these.
const WHOLE_SS: &str = " bass boss cross ";

/// The rest, by pairs. English words that end like a French singular take the
/// French form, so that "arch", "arche" and "arches" meet.
const PAIRS: [(&str, &str); 72] = [
    ("aieux", "aieul"),
    ("arch", "arche"),
    ("basses", "bass"),
    ("beaches", "beach"),
    ("benches", "bench"),
    ("boatmen", "boatman"),
    ("boxes", "box"),
    ("branch", "branche"),
    ("buses", "bus"),
    ("calves", "calf"),
    ("canvases", "canvas"),
    ("children", "child"),
    ("churches", "church"),
    ("cieux", "ciel"),
    ("coaches", "coach"),
    ("craftsmen", "craftsman"),
    ("crosses", "cross"),
    ("echoes", "echo"),
    ("feet", "foot"),
    ("fishermen", "fisherman"),
    ("flies", "fly"),
    ("footmen", "footman"),
    ("foxes", "fox"),
    ("geese", "goose"),
    ("gentlemen", "gentleman"),
    ("halves", "half"),
    ("heroes", "hero"),
    ("horsemen", "horseman"),
    ("huntsmen", "huntsman"),
    ("knives", "knife"),
    ("leaves", "leaf"),
    ("lenses", "lens"),
    ("lives", "life"),
    ("loaves", "loaf"),
    ("matches", "match"),
    ("men", "man"),
    ("mermen", "merman"),
    ("mesdames", "madame"),
    ("messieurs", "monsieur"),
    ("mice", "mouse"),
    ("mosquitoes", "mosquito"),
    ("noblemen", "nobleman"),
    ("oxen", "ox"),
    ("patches", "patch"),
    ("peaches", "peach"),
    ("policemen", "policeman"),
    ("porch", "porche"),
    ("potatoes", "potato"),
    ("sandwiches", "sandwich"),
    ("scarves", "scarf"),
    ("seamen", "seaman"),
    ("shelves", "shelf"),
    ("sketches", "sketch"),
    ("skies", "sky"),
    ("speeches", "speech"),
    ("spies", "spy"),
    ("sportsmen", "sportsman"),
    ("statesmen", "statesman"),
    ("stitches", "stitch"),
    ("teeth", "tooth"),
    ("thieves", "thief"),
    ("tomatoes", "tomato"),
    ("torch", "torche"),
    ("tradesmen", "tradesman"),
    ("volcanoes", "volcano"),
    ("watches", "watch"),
    ("witches", "witch"),
    ("wives", "wife"),
    ("wolves", "wolf"),
    ("women", "woman"),
    ("workmen", "workman"),
    ("yeux", "oeil"),
];

fn listed(list: &'static str, word: &str) -> bool {
    static LISTS: LazyLock<HashSet<(&str, &str)>> = LazyLock::new(|| {
        let all = [
            WHOLE, WHOLE_AUX, WHOLE_SS, WHOLE_Y, PLURAL_US, PLURAL_IS, PLURAL_AS, PLURAL_X,
            FROM_AIL, FROM_AU,
        ];
        let words = |list: &'static str| list.split_ascii_whitespace().map(move |w| (list, w));
        all.into_iter().flat_map(words).collect()
    });
    LISTS.contains(&(list, word))
}

/// The form `word` shares with its singular, when it is not itself.
pub(crate) fn singular(word: &str) -> Option<String> {
    if let Ok((_, one)) = PAIRS.binary_search_by(|p| p.0.cmp(word)).map(|i| &PAIRS[i]) {
        return Some((*one).to_owned());
    }
    let long = word.len() >= 4;
    if !(long || word == "nus") || !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let without = |ending: &str| word.strip_suffix(ending);
    if let Some(start) = without("aux") {
        return if listed(WHOLE_AUX, word) {
            None
        } else if start.ends_with('e') || listed(FROM_AU, word) {
            Some(format!("{start}au"))
        } else if listed(FROM_AIL, word) {
            Some(format!("{start}ail"))
        } else {
            Some(format!("{start}al"))
        };
    }
    if let Some(one) = without("x") {
        return listed(PLURAL_X, word).then(|| one.to_owned());
    }
    if let Some(start) = without("y") {
        let consonant = !start.ends_with(['a', 'e', 'i', 'o', 'u', 'y']);
        return (consonant && !listed(WHOLE_Y, word)).then(|| format!("{start}ie"));
    }
    if let Some(one) = without("shes") {
        return Some(format!("{one}sh"));
    }
    if word.ends_with("ss") {
        return (!listed(WHOLE_SS, word)).then(|| format!("{word}e"));
    }
    let one = without("s")?;
    let plural = match one.as_bytes().last()? {
        b'u' => listed(PLURAL_US, word),
        b'i' => listed(PLURAL_IS, word),
        b'a' => listed(PLURAL_AS, word),
        b'y' if !listed(WHOLE, word) => {
            return Some(singular(one).unwrap_or_else(|| one.to_owned()));
        }
        _ => !listed(WHOLE, word),
    };
    plural.then(|| one.to_owned())
}

/// The singulars of the words of `folded` that are not written there as such:
/// what is indexed beside them.
pub(crate) fn singulars(folded: &str) -> String {
    let found: BTreeSet<String> = folded.split(' ').filter_map(singular).collect();
    found.into_iter().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(word: &str) -> String {
        singular(word).unwrap_or_else(|| word.to_owned())
    }

    #[test]
    fn singular_and_plural_meet() {
        for pair in [
            "peinture peintures",
            "tableau tableaux",
            "journal journaux",
            "cheval chevaux",
            "vitrail vitraux",
            "travail travaux",
            "bijou bijoux",
            "genou genoux",
            "jeu jeux",
            "nu nus",
            "tissu tissus",
            "photo photos",
            "musee musees",
            "oeil yeux",
            "noyau noyaux",
            "loi lois",
            "opera operas",
            "festival festivals",
            "detail details",
            "bleu bleus",
            "church churches",
            "city cities",
            "galerie galeries",
            "gallery galleries",
            "glass glasses",
            "class classes",
            "box boxes",
            "woman women",
            "knife knives",
            "leaf leaves",
            "brush brushes",
            "key keys",
            "baby babies",
            "photography photographies",
            "arch arches",
            "manuscript manuscripts",
            "hero heros",
        ] {
            let (a, b) = pair.split_once(' ').unwrap_or_default();
            assert_eq!(one(a), one(b), "{pair}");
        }
    }

    #[test]
    fn other_words_stay_apart() {
        for pair in [
            "cour cours",
            "fil fils",
            "fond fonds",
            "ver vers",
            "sen sens",
            "mar mars",
            "george georges",
            "richard richards",
            "martin martins",
            "thoma thomas",
            "pari paris",
            "tapi tapis",
            "coloni colonis",
            "campu campus",
            "venu venus",
            "tau taux",
            "fau faux",
            "religieu religieux",
            "marie mary",
            "partie party",
            "congre congres",
            "roy roi",
            "bach bache",
            "march marche",
            "cros cross",
            "bras bra",
            "corpu corpus",
            "our ours",
        ] {
            let (a, b) = pair.split_once(' ').unwrap_or_default();
            assert_ne!(one(a), one(b), "{pair}");
        }
        for word in ["1987", "富", "नदियाँ", "x"] {
            assert_eq!(singular(word), None);
        }
    }

    #[test]
    fn pairs_are_in_order() {
        assert!(PAIRS.is_sorted_by(|a, b| a.0 < b.0));
    }
}
