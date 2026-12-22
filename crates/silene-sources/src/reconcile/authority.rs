use super::Slot;
use serde::{Deserialize, Serialize};
use url::Url;

/// A reference list Silene can ask, or whose addresses it can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Authority {
    /// Also answered offline, from Silene's own table.
    Aat,
    Ulan,
    Idref,
    Viaf,
    Gnd,
    Wikidata,
    Geonames,
}

struct About {
    name: &'static str,
    title: &'static str,
    /// Who hears the words that are sent.
    service: &'static str,
    licence: &'static str,
    slots: &'static [Slot],
    /// How its addresses begin, without the scheme: the one to write, then
    /// the others.
    addresses: &'static [&'static str],
    /// The address to write, around the code.
    iri: (&'static str, &'static str),
}

impl Authority {
    pub const ALL: [Authority; 7] = [
        Self::Aat,
        Self::Ulan,
        Self::Idref,
        Self::Viaf,
        Self::Gnd,
        Self::Wikidata,
        Self::Geonames,
    ];

    fn about(self) -> About {
        use Slot::{Agent, Material, Place, Subject, Technique, Type};
        match self {
            Self::Aat => About {
                name: "aat",
                title: "Art & Architecture Thesaurus (Getty)",
                service: "https://services.getty.edu/vocab/reconcile/",
                licence: "ODC-By 1.0",
                slots: &[Type, Material, Technique, Subject],
                addresses: &["vocab.getty.edu/aat/", "vocab.getty.edu/page/aat/"],
                iri: ("http://vocab.getty.edu/aat/", ""),
            },
            Self::Ulan => About {
                name: "ulan",
                title: "Union List of Artist Names (Getty)",
                service: "https://services.getty.edu/vocab/reconcile/",
                licence: "ODC-By 1.0",
                slots: &[Agent],
                addresses: &["vocab.getty.edu/ulan/", "vocab.getty.edu/page/ulan/"],
                iri: ("http://vocab.getty.edu/ulan/", ""),
            },
            Self::Idref => About {
                name: "idref",
                title: "IdRef (ABES)",
                service: "https://www.idref.fr/Sru/Solr",
                licence: "Licence Ouverte (Etalab)",
                slots: &[Agent, Place, Subject],
                addresses: &["www.idref.fr/", "idref.fr/"],
                iri: ("http://www.idref.fr/", "/id"),
            },
            Self::Viaf => About {
                name: "viaf",
                title: "VIAF (OCLC)",
                service: "https://viaf.org/viaf/AutoSuggest",
                licence: "ODC-By 1.0",
                slots: &[Agent],
                addresses: &["viaf.org/viaf/", "www.viaf.org/viaf/"],
                iri: ("http://viaf.org/viaf/", ""),
            },
            Self::Gnd => About {
                name: "gnd",
                title: "Gemeinsame Normdatei (DNB)",
                service: "https://services.dnb.de/sru/authorities",
                licence: "CC0 1.0",
                slots: &[Agent, Subject],
                addresses: &["d-nb.info/gnd/"],
                iri: ("https://d-nb.info/gnd/", ""),
            },
            Self::Wikidata => About {
                name: "wikidata",
                title: "Wikidata",
                service: "https://wikidata-reconciliation.wmcloud.org/",
                licence: "CC0 1.0",
                slots: &[Agent, Place],
                addresses: &["www.wikidata.org/entity/", "www.wikidata.org/wiki/"],
                iri: ("http://www.wikidata.org/entity/", ""),
            },
            Self::Geonames => About {
                name: "geonames",
                title: "GeoNames",
                service: "https://secure.geonames.org/searchJSON",
                licence: "CC BY 4.0",
                slots: &[Place],
                addresses: &["sws.geonames.org/", "www.geonames.org/", "geonames.org/"],
                iri: ("https://sws.geonames.org/", "/"),
            },
        }
    }

    /// The stable name, for settings, addresses and exports.
    pub fn name(self) -> &'static str {
        self.about().name
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == name)
    }

    /// Its own name, the same in every language.
    pub fn title(self) -> &'static str {
        self.about().title
    }

    pub(super) fn service(self) -> &'static str {
        self.about().service
    }

    /// Under which its entries can be reused; all but CC0 want it named.
    pub fn licence(self) -> &'static str {
        self.about().licence
    }

    /// The machine that hears the words sent, to be shown before they are.
    pub fn host(self) -> &'static str {
        let service = self.service().trim_start_matches("https://");
        service.split('/').next().unwrap_or(service)
    }

    /// Whether it knows this kind of thing.
    pub fn answers(self, slot: Slot) -> bool {
        self.about().slots.contains(&slot)
    }

    /// Whether the operator needs an account there (free, for GeoNames).
    pub fn needs_account(self) -> bool {
        self == Self::Geonames
    }

    /// One spelling for an address of this authority; `None` for any other.
    pub fn iri(self, address: &str) -> Option<String> {
        let address = Url::parse(address.trim()).ok()?;
        if !matches!(address.scheme(), "http" | "https") {
            return None;
        }
        let bare = format!("{}{}", address.host_str()?, address.path());
        let about = self.about();
        let rest = about.addresses.iter().find_map(|a| bare.strip_prefix(a))?;
        let code = rest.split('/').next()?;
        let safe = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
        let fits = match self {
            Self::Wikidata => {
                let digits = code.strip_prefix('Q')?;
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            }
            _ => code.bytes().all(safe) && code.bytes().any(|b| b.is_ascii_digit()),
        };
        (fits && code.len() <= 40).then(|| format!("{}{code}{}", about.iri.0, about.iri.1))
    }

    /// The address of one of its codes.
    pub(super) fn of_code(self, code: &str) -> Option<String> {
        let about = self.about();
        self.iri(&format!("https://{}{code}", about.addresses[0]))
    }

    /// The authority an address belongs to, and its one spelling.
    pub fn of(address: &str) -> Option<(Self, String)> {
        Self::ALL
            .into_iter()
            .find_map(|a| a.iri(address).map(|iri| (a, iri)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_have_one_spelling() {
        for (given, want) in [
            (
                "https://www.idref.fr/026837013",
                "http://www.idref.fr/026837013/id",
            ),
            (
                "http://www.idref.fr/02732976X/id",
                "http://www.idref.fr/02732976X/id",
            ),
            (
                "https://www.wikidata.org/wiki/Q42",
                "http://www.wikidata.org/entity/Q42",
            ),
            (
                "http://www.geonames.org/2996944/lyon.html",
                "https://sws.geonames.org/2996944/",
            ),
            (
                "http://d-nb.info/gnd/4037215-7",
                "https://d-nb.info/gnd/4037215-7",
            ),
        ] {
            assert_eq!(Authority::of(given).unwrap().1, want);
        }
        for not in [
            "https://example.org/Q42",
            "javascript:alert(1)",
            "http://www.wikidata.org/entity/P31",
            "http://vocab.getty.edu/tgn/7011179",
            "https://viaf.org/viaf/AutoSuggest",
            "Q42",
        ] {
            assert_eq!(Authority::of(not), None, "{not}");
        }
    }
}
