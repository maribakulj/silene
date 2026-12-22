//! Records whose fields are the institution's own: a table, an unknown
//! interface, an index. A mapping a person confirmed makes them ours.

use silene_formats::ids::identify;
use silene_formats::mapping::{Mapping, Target, apply};
use silene_formats::table::Row;
use silene_model::{IdentifierKind, SourceRecord};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// Enough to propose a mapping from.
pub const SAMPLE: usize = 200;

/// Of a value kept to be shown to a person.
const VALUE_CHARS: usize = 100;
/// The answers one column may have, before it is no longer one of answers.
pub const MAX_ANSWERS: usize = 30;
const MAX_STRANGE: usize = 1000;

/// What the rows hold about which the person was never asked.
#[derive(Debug, Clone, Default)]
pub struct News {
    /// The first values of the columns the mapping does not name.
    pub columns: BTreeMap<String, Vec<String>>,
    /// The values nobody answered for, in the columns that say who sees a
    /// record.
    pub values: BTreeMap<String, BTreeSet<String>>,
    /// Those of these columns no row says anything in.
    pub gone: Vec<String>,
}

pub struct Mapper {
    mapping: Option<Mapping>,
    news: RefCell<News>,
    /// The columns saying who sees a record that some row fills.
    deciding: RefCell<BTreeSet<String>>,
    /// The first rows, while there is no mapping.
    seen: RefCell<Vec<Row>>,
}

impl Mapper {
    pub fn new(mapping: Option<&Mapping>) -> Self {
        Self {
            mapping: mapping.cloned(),
            news: RefCell::default(),
            deciding: RefCell::default(),
            seen: RefCell::default(),
        }
    }

    pub fn record(&self, row: Row) -> SourceRecord {
        if let Some(mapping) = &self.mapping {
            self.compare(&row, mapping);
            return apply(&row, mapping);
        }
        let record = apply(&row, &Mapping::default());
        let mut seen = self.seen.borrow_mut();
        if seen.len() < SAMPLE {
            seen.push(row);
        }
        record
    }

    fn compare(&self, row: &Row, mapping: &Mapping) {
        let mut news = self.news.borrow_mut();
        for (path, cells) in row {
            let cells = cells.iter().map(|v| v.trim()).filter(|v| !v.is_empty());
            let short = |v: &str| v.chars().take(VALUE_CHARS).collect::<String>();
            match mapping.columns.get(path) {
                None => {
                    if news.columns.len() >= MAX_STRANGE && !news.columns.contains_key(path) {
                        continue;
                    }
                    let held = news.columns.entry(path.clone()).or_default();
                    let room = SAMPLE.saturating_sub(held.len());
                    held.extend(cells.take(room).map(short));
                }
                Some(column) if column.target == Target::Visibility => {
                    for value in cells {
                        if !self.deciding.borrow().contains(path) {
                            self.deciding.borrow_mut().insert(path.clone());
                        }
                        if mapping.is_unanswered(column, value) {
                            let held = news.values.entry(path.clone()).or_default();
                            if held.len() < MAX_ANSWERS {
                                held.insert(short(value));
                            }
                        }
                    }
                }
                Some(_) => {}
            }
        }
    }

    pub fn news(&self) -> News {
        let deciding = self.deciding.borrow();
        let columns = self.mapping.iter().flat_map(|m| &m.columns);
        let gone =
            columns.filter(|(path, c)| c.target == Target::Visibility && !deciding.contains(*path));
        News {
            gone: gone.map(|(path, _)| path.clone()).collect(),
            ..self.news.borrow().clone()
        }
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
