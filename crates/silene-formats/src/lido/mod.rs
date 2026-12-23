//! LIDO, the museums' exchange format: 1.0, 1.1 and the French LIDO-MC
//! profile of 1.1.

/// An address of the LIDO Terminology.
macro_rules! lido {
    ($code:literal) => {
        concat!("http://terminology.lido-schema.org/", $code)
    };
}

mod actor;
mod event;
mod read;
mod sensitive;
mod validate;
mod values;
mod walk;
mod write;

pub use read::{from_xml, read};
pub use validate::validate;
pub(crate) use write::role_word;
pub use write::{wrap, write};
