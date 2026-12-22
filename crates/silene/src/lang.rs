//! The language of the interface: every visible text exists in both.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Fr,
    En,
}

static CURRENT: AtomicU8 = AtomicU8::new(Lang::En as u8);

impl Lang {
    /// The language the computer is set to: French, or English for any other.
    pub fn of_system() -> Self {
        match sys_locale::get_locale() {
            Some(tag) if tag.to_lowercase().starts_with("fr") => Self::Fr,
            _ => Self::En,
        }
    }

    pub fn current() -> Self {
        if CURRENT.load(Ordering::Relaxed) == Self::Fr as u8 {
            Self::Fr
        } else {
            Self::En
        }
    }

    pub fn make_current(self) {
        CURRENT.store(self as u8, Ordering::Relaxed);
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::Fr => "fr",
            Self::En => "en",
        }
    }
}

/// `say!("texte", "text")`: the text in the current language, formatted.
#[macro_export]
macro_rules! say {
    ($fr:literal, $en:literal $(,)?) => {
        match $crate::lang::Lang::current() {
            $crate::lang::Lang::Fr => format!($fr),
            $crate::lang::Lang::En => format!($en),
        }
    };
}
