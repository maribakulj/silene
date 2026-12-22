//! Finds, reads and follows the software an institution already has.

pub mod config;
pub mod connector;
pub mod detect;
pub mod direct;
pub mod failure;
mod fields;
pub mod files;
mod formats;
pub mod guard;
pub mod guidance;
pub mod http;
pub mod json;
pub mod oai;
mod pictures;
pub mod profiles;
pub mod reconcile;
pub mod rows;
pub mod schedule;
pub mod search;
pub mod software;
pub mod sru;
pub mod sync;
