//! From the columns of a table to a record: a mapping, proposed from the names
//! and the values, that a person corrects and confirms.

mod apply;
mod suggest;
mod target;
mod values;

pub use apply::apply;
pub use suggest::suggest;
pub use target::Target;

use serde::{Deserialize, Serialize};
use silene_model::Domain;
use std::collections::BTreeMap;

/// How each column of a source is read. A column it does not name is reported
/// with every record that fills it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mapping {
    #[serde(default)]
    pub domain: Domain,
    /// The values of the [`Target::Visibility`] column that mean "public";
    /// any other hides the record.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub public_values: Vec<String>,
    pub columns: BTreeMap<String, Column>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub target: Target,
    /// What stands between the values of one cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<String>,
    /// BCP 47, of the text of the column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The name visitors read, for [`Target::Extra`] and the notes; without
    /// it, the column's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl From<Target> for Column {
    fn from(target: Target) -> Self {
        Self {
            target,
            separator: None,
            language: None,
            unit: None,
            label: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// The name says it, and the values do not contradict it.
    Sure,
    /// To be confirmed by a person.
    Doubtful,
    /// Nothing is known of the column.
    None,
}

/// What a suggestion rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Name,
    NameAndValues,
    Values,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub path: String,
    pub target: Target,
    pub confidence: Confidence,
    pub reason: Reason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// A few values; none for a sensitive column.
    #[serde(default)]
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub domain: Domain,
    pub columns: Vec<Suggestion>,
    #[serde(default)]
    pub public_values: Vec<String>,
}

impl Proposal {
    /// Only what is sure; the rest is ignored until a person decides.
    pub fn mapping(&self) -> Mapping {
        let column = |s: &Suggestion| match s.confidence {
            Confidence::Sure => Column {
                target: s.target,
                separator: s.separator.clone(),
                language: s.language.clone(),
                unit: s.unit.clone(),
                label: None,
            },
            _ => Target::Ignore.into(),
        };
        let columns = self.columns.iter();
        Mapping {
            domain: self.domain,
            public_values: self.public_values.clone(),
            columns: columns.map(|s| (s.path.clone(), column(s))).collect(),
        }
    }
}
