//! What a column may mean.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use silene_model::SensitiveKind;

macro_rules! targets {
    ($($variant:ident $name:literal),+ $(,)?) => {
        /// What a column holds. Its name is what a mapping file says.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Target { $($variant),+ }

        impl Target {
            pub fn all() -> &'static [Target] {
                &[$(Self::$variant),+]
            }

            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
        }
    };
}

targets! {
    Ignore "ignore", Extra "extra", Visibility "visibility", Modified "modified",
    Id "id", Inventory "inventory", CallNumber "call_number", Isbn "isbn", Issn "issn",
    Ark "ark", Doi "doi", OtherIdentifier "other_identifier",
    Title "title", Subtitle "subtitle", AlternativeTitle "alternative_title",
    FormerTitle "former_title", TranslatedTitle "translated_title", Type "type",
    Creator "creator", CreatorAttribution "creator_attribution",
    CreatorBirth "creator_birth", CreatorDeath "creator_death",
    Photographer "photographer", Contributor "contributor", Publisher "publisher",
    Printer "printer", Commissioner "commissioner", Finder "finder",
    OtherAgent "other_agent",
    CreationDate "creation_date", CreationDateBegin "creation_date_begin",
    CreationDateEnd "creation_date_end", PublicationDate "publication_date",
    CaptureDate "capture_date", AcquisitionDate "acquisition_date", FindDate "find_date",
    Period "period", Culture "culture",
    CreationPlace "creation_place", PublicationPlace "publication_place",
    FindPlace "find_place", CapturePlace "capture_place", PlaceShown "place_shown",
    AcquisitionMethod "acquisition_method", Provenance "provenance",
    Material "material", Technique "technique", Dimensions "dimensions",
    Height "height", Width "width", Depth "depth", Length "length",
    Diameter "diameter", Weight "weight", Extent "extent",
    Description "description", Abstract "abstract", Inscription "inscription",
    Bibliography "bibliography", Exhibition "exhibition",
    TableOfContents "table_of_contents", Note "note",
    Subject "subject", PersonShown "person_shown", Language "language",
    Collection "collection", Series "series", Edition "edition", Level "level",
    PartOf "part_of", Holder "holder", OnDisplay "on_display",
    Image "image", Thumbnail "thumbnail", Document "document", Page "page",
    IiifManifest "iiif_manifest",
    Rights "rights", Licence "licence", Credit "credit", RightsHolder "rights_holder",
    // Kept in the record: the policy withholds them.
    PreviousOwner "previous_owner", Condition "condition", InternalNote "internal_note",
    Coordinates "coordinates", Latitude "latitude", Longitude "longitude",
    // Told of without their value.
    Insurance "insurance", Price "price", Storage "storage", LoanTerms "loan_terms",
    Contact "contact", Patron "patron", Confidential "confidential",
}

impl Target {
    pub fn from_name(name: &str) -> Option<Self> {
        Self::all().iter().copied().find(|t| t.name() == name)
    }

    /// Never published without a decision of the operator, or never at all.
    pub fn is_sensitive(self) -> bool {
        self.withheld().is_some()
            || matches!(
                self,
                Self::PreviousOwner
                    | Self::Condition
                    | Self::InternalNote
                    | Self::Coordinates
                    | Self::Latitude
                    | Self::Longitude
            )
    }

    /// What is told of a column whose values are not even kept.
    pub(super) fn withheld(self) -> Option<SensitiveKind> {
        Some(match self {
            Self::Insurance => SensitiveKind::Insurance,
            Self::Price => SensitiveKind::Price,
            Self::Storage => SensitiveKind::Storage,
            Self::LoanTerms => SensitiveKind::LoanTerms,
            Self::Contact => SensitiveKind::Contact,
            Self::Patron => SensitiveKind::Patron,
            Self::Confidential => SensitiveKind::Other,
            _ => return None,
        })
    }

    /// One value of a record, not a list.
    pub(super) fn is_single(self) -> bool {
        matches!(
            self,
            Self::Id
                | Self::Title
                | Self::Modified
                | Self::Visibility
                | Self::CreationDate
                | Self::CreationDateBegin
                | Self::CreationDateEnd
                | Self::PublicationDate
                | Self::CaptureDate
                | Self::AcquisitionDate
                | Self::FindDate
                | Self::Holder
                | Self::OnDisplay
                | Self::Level
        )
    }

    /// Whether one cell often holds several.
    pub(super) fn is_list(self) -> bool {
        matches!(
            self,
            Self::Creator
                | Self::Photographer
                | Self::Contributor
                | Self::OtherAgent
                | Self::Publisher
                | Self::Type
                | Self::Material
                | Self::Technique
                | Self::Subject
                | Self::PersonShown
                | Self::Language
                | Self::Collection
                | Self::Culture
                | Self::Isbn
                | Self::Image
                | Self::OtherIdentifier
        )
    }

    pub(super) fn is_date(self) -> bool {
        matches!(
            self,
            Self::CreationDate
                | Self::CreationDateBegin
                | Self::CreationDateEnd
                | Self::PublicationDate
                | Self::CaptureDate
                | Self::AcquisitionDate
                | Self::FindDate
                | Self::CreatorBirth
                | Self::CreatorDeath
        )
    }

    pub(super) fn is_measure(self) -> bool {
        matches!(
            self,
            Self::Height | Self::Width | Self::Depth | Self::Length | Self::Diameter | Self::Weight
        )
    }
}

impl Serialize for Target {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Target {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Self::from_name(&name).ok_or_else(|| D::Error::custom(format!("no target named {name}")))
    }
}
