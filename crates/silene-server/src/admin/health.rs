//! How Silene itself is doing: the room it has and takes, the visits, the last
//! errors.

use super::{
    state::AdminState,
    view::{Page, Trouble},
};
use minijinja::{Value, context};
use silene_sources::failure::{Code, Failure};
use std::path::Path;

const MB: u64 = 1_000_000;
/// Below this, the person is told on the first page.
const LITTLE: u64 = 1000 * MB;
/// Below this, nothing is read: a reading that fills the disk would stop the
/// whole computer, not only Silene.
const TOO_LITTLE: u64 = 300 * MB;
const ERRORS: usize = 5;
const DAYS: usize = 7;

impl AdminState {
    pub(super) fn has_room(&self) -> Result<(), Failure> {
        match self.0.program.free_space() {
            Some(free) if free < TOO_LITTLE => {
                let free = format!("{} MB", free / MB);
                Err(Failure::new(Code::NoSpace, free))
            }
            _ => Ok(()),
        }
    }
}

fn size(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .map(|(path, about)| match about.is_dir() {
            true => size(&path),
            false => about.len(),
        })
        .sum()
}

impl Page {
    /// "340 MB", "1.2 GB".
    pub(super) fn weight(&self, bytes: u64) -> String {
        let tenths = (bytes + 50 * MB) / (100 * MB);
        let (unit, n) = match tenths {
            0..10 => ("mb", bytes.div_ceil(MB).to_string()),
            10..100 => ("gb", format!("{}.{}", tenths / 10, tenths % 10)),
            _ => ("gb", (tenths / 10).to_string()),
        };
        let n = n.replace('.', &self.say("size.point"));
        self.say_with(&format!("size.{unit}"), &[("size", &n)])
    }

    /// The room that is left, when there is little.
    pub(super) fn little_room(&self) -> Option<String> {
        let free = self.admin.0.program.free_space()?;
        (free < LITTLE).then(|| self.weight(free))
    }

    pub(super) fn health(&self) -> Result<Value, Trouble> {
        let program = &self.admin.0.program;
        let mut records = 0;
        for key in self.admin.sources()?.keys() {
            let state = self.admin.store().source_state(key)?;
            records += state.map_or(0, |s| s.records);
        }
        let errors = program.last_errors(ERRORS).into_iter();
        let errors: Vec<Value> = errors
            .map(|(at, text)| context!(when => self.when(at), text))
            .collect();
        let mut days = self.admin.0.public.usage()?;
        days.reverse();
        days.truncate(DAYS);
        let days: Vec<Value> = days
            .iter()
            .map(|d| {
                context! {
                    date => self.written(&d.date),
                    pages => d.pages,
                    programs => d.api + d.harvests,
                    downloads => d.downloads,
                    refused => d.refused,
                    slow => d.slow,
                }
            })
            .collect();
        Ok(context! {
            days,
            free => program.free_space().map(|free| self.weight(free)),
            records,
            size => self.weight(size(&self.admin.0.data)),
            errors,
        })
    }
}
