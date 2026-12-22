//! Finds, reads and follows the software an institution already has.

pub mod config;
pub mod connector;
pub mod detect;
pub mod failure;
mod fields;
pub mod files;
mod formats;
pub mod guard;
pub mod http;
pub mod json;
pub mod oai;
pub mod profiles;
pub mod schedule;
pub mod software;
pub mod sru;
pub mod sync;
