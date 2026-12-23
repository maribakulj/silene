//! From the columns of a table to a record: a mapping, proposed from the names
//! and the values, that a person corrects and confirms.

mod apply;
mod suggest;
mod target;
mod values;

pub use apply::apply;
pub use suggest::suggest;
pub use target::Target;
pub(crate) use values::{qualified, reserve};

use crate::text::fold;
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
    /// any other hides the record. With several such columns, each has its own.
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
    /// For [`Target::Visibility`]: its own values that mean "public".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub public_values: Vec<String>,
    /// Those a person saw and did not choose. They hide like any other value;
    /// but one that is in neither list is new.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed_values: Vec<String>,
}

impl Mapping {
    /// Whether nobody ever said what this value of a [`Target::Visibility`]
    /// column means.
    pub fn is_unanswered(&self, column: &Column, value: &str) -> bool {
        let mut closed = column.closed_values.iter();
        !self.opens(column, value) && !closed.any(|v| fold(v) == fold(value))
    }

    /// Whether this value of a [`Target::Visibility`] column means "public".
    /// "Oui" opens under "Publié" and closes under "Confidentiel": a list
    /// made for one column is not lent to another.
    fn opens(&self, column: &Column, value: &str) -> bool {
        let deciding = self.columns.values();
        let alone = deciding.filter(|c| c.target == Target::Visibility).count() == 1;
        let values = match column.public_values.is_empty() && alone {
            true => &self.public_values,
            false => &column.public_values,
        };
        values.iter().any(|v| fold(v) == fold(value))
    }
}

impl From<Target> for Column {
    fn from(target: Target) -> Self {
        Self {
            target,
            separator: None,
            language: None,
            unit: None,
            label: None,
            public_values: Vec::new(),
            closed_values: Vec::new(),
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
    /// It may be what says who sees each record, by its name or its values: a
    /// person answers for it, and leaving it out is an answer as well.
    #[serde(default)]
    pub asked: bool,
    /// For [`Target::Visibility`]: the values that seem to mean "public".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub public_values: Vec<String>,
    /// A few values; none for a sensitive column.
    #[serde(default)]
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub domain: Domain,
    pub columns: Vec<Suggestion>,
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
                ..s.target.into()
            },
            _ => Target::Ignore.into(),
        };
        let columns = self.columns.iter();
        Mapping {
            domain: self.domain,
            columns: columns.map(|s| (s.path.clone(), column(s))).collect(),
            ..Mapping::default()
        }
    }
}
