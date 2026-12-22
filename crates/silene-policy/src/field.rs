use serde::{Deserialize, Deserializer, Serialize, Serializer};
use silene_model::Domain;

/// What an operator approves or withholds, in the words of their trade.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Titles,
    Identifiers,
    Types,
    Descriptions,
    Extent,
    Inscriptions,
    Bibliography,
    OtherNotes,
    Makers,
    Dates,
    Places,
    Publishers,
    Materials,
    Techniques,
    Dimensions,
    Subjects,
    /// People shown or named as subjects.
    People,
    SubjectPlaces,
    Languages,
    Holder,
    Collections,
    OnDisplay,
    Relations,
    Images,
    Links,
    Rights,
    Edition,
    Hierarchy,
    ArchivalContext,
    Access,
    Exhibitions,
    AcquisitionDate,
    AcquisitionMethod,
    Provenance,
    /// Donors, sellers, lenders.
    PreviousOwners,
    FindPlaces,
    Restorations,
    OtherEvents,
    /// Latitude and longitude, of any place.
    Coordinates,
    Modified,
    /// One of the institution's own fields, by name.
    Extra(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    /// Proposed for publication.
    Safe,
    /// Not proposed; the operator may add it.
    Review,
    /// Not proposed; adding it asks for a separate confirmation.
    Sensitive,
}

macro_rules! names {
    ($($variant:ident => $name:literal),* $(,)?) => {
        impl Field {
            /// Every field but the institution's own.
            pub fn all() -> Vec<Field> { vec![$(Field::$variant),*] }

            /// The stable name used in configuration and translations.
            pub fn name(&self) -> String {
                match self {
                    $(Field::$variant => $name.to_owned(),)*
                    Field::Extra(name) => format!("extra:{name}"),
                }
            }

            pub fn from_name(name: &str) -> Option<Field> {
                match name {
                    $($name => Some(Field::$variant),)*
                    _ => name.strip_prefix("extra:").filter(|n| !n.is_empty()).map(|n| Field::Extra(n.to_owned())),
                }
            }
        }
    };
}

names! {
    Titles => "titles", Identifiers => "identifiers", Types => "types",
    Descriptions => "descriptions", Extent => "extent", Inscriptions => "inscriptions",
    Bibliography => "bibliography", OtherNotes => "other_notes", Makers => "makers",
    Dates => "dates", Places => "places", Publishers => "publishers",
    Materials => "materials", Techniques => "techniques", Dimensions => "dimensions",
    Subjects => "subjects", People => "people", SubjectPlaces => "subject_places",
    Languages => "languages", Holder => "holder", Collections => "collections",
    OnDisplay => "on_display", Relations => "relations", Images => "images",
    Links => "links", Rights => "rights", Edition => "edition", Hierarchy => "hierarchy",
    ArchivalContext => "archival_context", Access => "access", Exhibitions => "exhibitions",
    AcquisitionDate => "acquisition_date", AcquisitionMethod => "acquisition_method",
    Provenance => "provenance", PreviousOwners => "previous_owners",
    FindPlaces => "find_places", Restorations => "restorations",
    OtherEvents => "other_events", Coordinates => "coordinates", Modified => "modified",
}

impl Field {
    pub fn risk(&self, domain: Domain) -> Risk {
        use Field::*;
        match self {
            PreviousOwners | FindPlaces | Coordinates => Risk::Sensitive,
            // In a photograph the people may be living, and never asked.
            People if domain == Domain::Photo => Risk::Sensitive,
            People | OtherNotes | OtherEvents | Provenance | AcquisitionMethod
            | AcquisitionDate | Restorations | OnDisplay | Extra(_) => Risk::Review,
            // Showing the picture is a decision about its rights.
            Images if matches!(domain, Domain::Photo | Domain::Gallery) => Risk::Review,
            _ => Risk::Safe,
        }
    }
}

impl Serialize for Field {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for Field {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Field::from_name(&name)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown field {name:?}")))
    }
}
