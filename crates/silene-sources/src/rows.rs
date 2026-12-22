//! Records whose fields are the institution's own: a table, an unknown
//! interface, an index. A mapping a person confirmed makes them ours.

use silene_formats::ids::identify;
use silene_formats::mapping::{Mapping, apply};
use silene_formats::table::Row;
use silene_model::{IdentifierKind, SourceRecord};
use std::cell::RefCell;

/// Enough to propose a mapping from.
pub const SAMPLE: usize = 200;

pub struct Mapper {
    mapping: Option<Mapping>,
    /// The first rows, while there is no mapping.
    seen: RefCell<Vec<Row>>,
}

impl Mapper {
    pub fn new(mapping: Option<&Mapping>) -> Self {
        Self {
            mapping: mapping.cloned(),
            seen: RefCell::default(),
        }
    }

    pub fn record(&self, row: Row) -> SourceRecord {
        if let Some(mapping) = &self.mapping {
            return apply(&row, mapping);
        }
        let record = apply(&row, &Mapping::default());
        let mut seen = self.seen.borrow_mut();
        if seen.len() < SAMPLE {
            seen.push(row);
        }
        record
    }

    /// With the key the source itself uses, unless a column holds one.
    pub fn keyed(&self, row: Row, key: &str) -> SourceRecord {
        let mut out = self.record(row);
        if out.record.id.is_empty() {
            key.clone_into(&mut out.record.id);
        }
        out
    }

    /// With the number the software itself gives, which never changes nor
    /// stands twice; the one a person typed in a field is shown as one.
    pub fn numbered(&self, row: Row, number: &str) -> SourceRecord {
        let mut out = self.record(row);
        let typed = std::mem::replace(&mut out.record.id, number.to_owned());
        let numbers = &mut out.record.identifiers;
        if !typed.is_empty() && !numbers.iter().any(|i| i.value == typed) {
            numbers.push(identify(&typed, IdentifierKind::Other));
        }
        out
    }

    pub fn unmapped(&self) -> Vec<Row> {
        self.seen.borrow().clone()
    }
}
