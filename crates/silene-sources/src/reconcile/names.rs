//! How a name and a life in the catalogue agree with those of an authority.

use serde::{Deserialize, Serialize};
use silene_model::{Certainty, DateSpan};
use silene_store::fold;

/// How two names agree, the weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameFit {
    /// One holds the other: "Rembrandt", "Rembrandt van Rijn".
    Part,
    /// One letter apart in a long word: "Duerer", "Dürer".
    Near,
    /// "J. M. W. Turner", "Joseph Mallord William Turner".
    Initials,
    /// The same words, in whatever order.
    Same,
}

/// A name without what catalogues add to it: "(1802-1885)", "[peintre]",
/// ", 1471-1528". What was taken off comes second.
pub(super) fn bare(name: &str) -> (String, String) {
    // "1471", "18..", "145?"; the numbers of "20th Century Fox" and of
    // "Atelier 17" belong to the name.
    let year = |at: usize| {
        let digits = name[at..].bytes().take_while(u8::is_ascii_digit).count();
        let hidden = name[at + digits..].bytes();
        digits + hidden.take_while(|b| matches!(b, b'.' | b'?')).count() >= 3
            && !name[..at].ends_with(|c: char| c.is_ascii_digit())
    };
    let cut = name
        .char_indices()
        .find(|(at, c)| {
            *at > 0 && (matches!(c, '(' | '[' | '<' | '|') || c.is_ascii_digit() && year(*at))
        })
        .map_or(name.len(), |(at, _)| at);
    let (kept, rest) = name.split_at(cut);
    let kept = kept.trim().trim_end_matches([',', ';', ':']).trim_end();
    (kept.to_owned(), rest.to_owned())
}

pub(super) fn words(name: &str) -> Vec<String> {
    let folded = fold(name);
    let words = folded.split(' ').filter(|w| !w.is_empty());
    words.map(str::to_owned).collect()
}

/// `None` when nothing ties them.
pub(super) fn fit(a: &[String], b: &[String]) -> Option<NameFit> {
    let (mut a, mut b) = (a.to_vec(), b.to_vec());
    let common = take_common(&mut a, &mut b);
    if a.is_empty() && b.is_empty() {
        return (!common.is_empty()).then_some(NameFit::Same);
    }
    let long = |w: &String| w.chars().count() > 1;
    if common.iter().any(long) && initials(&a, &b) {
        return Some(NameFit::Initials);
    }
    if let ([a], [b]) = (&a[..], &b[..]) {
        let length = a.chars().count().min(b.chars().count());
        if length >= 5 && distance_one(a, b) {
            return Some(NameFit::Near);
        }
    }
    let held = a.is_empty() || b.is_empty();
    let enough = common.len() >= 2 || common.iter().any(|w| w.chars().count() >= 4);
    (held && enough).then_some(NameFit::Part)
}

fn take_common(a: &mut Vec<String>, b: &mut Vec<String>) -> Vec<String> {
    let mut common = Vec::new();
    a.retain(|word| match b.iter().position(|w| w == word) {
        Some(at) => {
            common.push(b.swap_remove(at));
            false
        }
        None => true,
    });
    common
}

/// Whether each word left on one side is the initial of one on the other.
fn initials(a: &[String], b: &[String]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut b = b.to_vec();
    a.iter().all(|word| {
        let at = b.iter().position(|other| {
            let short = |w: &str| w.chars().count() == 1;
            (short(word) && other.starts_with(word.as_str()))
                || (short(other) && word.starts_with(other.as_str()))
        });
        at.map(|at| b.swap_remove(at)).is_some()
    })
}

/// One letter added, taken or changed.
fn distance_one(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (ra, rb) = (&a[start..], &b[start..]);
    let end = ra
        .iter()
        .rev()
        .zip(rb.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    ra.len().max(rb.len()) - end <= 1
}

/// The years within which something happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Years {
    pub from: i32,
    pub to: i32,
    /// "vers", "?": the years are near, not sure.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub about: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agreement {
    /// Too far apart for the same life.
    Contradicts,
    /// Compatible, no more: a decade, a "circa", a year or two apart.
    Near,
    /// The same year.
    Exact,
}

impl Years {
    pub fn year(year: i32) -> Self {
        Self {
            from: year,
            to: year,
            about: false,
        }
    }

    pub(super) fn of(date: &DateSpan) -> Option<Self> {
        let (from, to) = (date.begin, date.end);
        let one_bound = from.is_none() || to.is_none();
        let (from, to) = (from.or(to)?.year, to.or(from)?.year);
        Some(Self {
            from: from.min(to),
            to: from.max(to),
            // "Before 1900" is not 1900.
            about: date.approximate || one_bound || date.certainty == Certainty::Uncertain,
        })
    }

    /// The years between them; 0 when they meet.
    pub(super) fn gap(self, other: Self) -> i32 {
        (self.from - other.to).max(other.from - self.to).max(0)
    }

    pub(super) fn agrees(self, other: Self) -> Agreement {
        let gap = self.gap(other);
        let about = self.about || other.about;
        let narrow = |y: Self| y.to - y.from <= 1;
        match gap {
            0 if !about && narrow(self) && narrow(other) => Agreement::Exact,
            0..=2 => Agreement::Near,
            3..=10 if about => Agreement::Near,
            _ => Agreement::Contradicts,
        }
    }
}

impl std::fmt::Display for Years {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let about = if self.about { "~" } else { "" };
        match self.from == self.to {
            true => write!(f, "{about}{}", self.from),
            false => write!(f, "{about}{}/{}", self.from, self.to),
        }
    }
}

/// Birth and death, as authorities write them inside a sentence:
/// "1802-1885", "(1951-....)", "1778?-1860", "ca. 1606–1669".
pub(super) fn life(text: &str) -> (Option<Years>, Option<Years>) {
    let chars: Vec<char> = text.chars().collect();
    let year = |at: usize| -> Option<(Option<Years>, usize)> {
        let four = chars.get(at..at + 4)?;
        let next = chars.get(at + 4);
        if next.is_some_and(char::is_ascii_digit) {
            return None;
        }
        let digits: String = four.iter().take_while(|c| c.is_ascii_digit()).collect();
        let dots = &four[digits.len()..];
        if !dots.iter().all(|c| matches!(c, '.' | 'X' | '?')) {
            return None;
        }
        let doubt = next == Some(&'?');
        let known = digits.parse::<i32>().ok().filter(|_| digits.len() >= 2);
        let wide = 10i32.pow(4 - digits.len() as u32);
        let years = known.map(|n| Years {
            from: n * wide,
            to: n * wide + wide - 1,
            about: doubt || wide > 1,
        });
        Some((years, at + 4 + usize::from(doubt)))
    };
    for at in 0..chars.len() {
        if at > 0 && chars[at - 1].is_alphanumeric() {
            continue;
        }
        let Some((born, mut end)) = year(at) else {
            continue;
        };
        while chars.get(end) == Some(&' ') {
            end += 1;
        }
        if !matches!(chars.get(end), Some('-' | '–' | '—')) {
            continue;
        }
        end += 1;
        while chars.get(end) == Some(&' ') {
            end += 1;
        }
        let died = year(end).and_then(|(died, _)| died);
        let before: String = chars[at.saturating_sub(5)..at].iter().collect();
        let about = ["ca.", "c.", "ca", "vers", "um"]
            .iter()
            .any(|w| before.trim_end().ends_with(w));
        let soften = |y: Years| Years {
            about: y.about || about,
            ..y
        };
        return (born.map(soften), died.map(soften));
    }
    (None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_agree_as_catalogues_write_them() {
        let of = |a: &str, b: &str| fit(&words(&bare(a).0), &words(&bare(b).0));
        for (a, b, want) in [
            (
                "Victor Hugo",
                "Hugo, Victor (1802-1885)",
                Some(NameFit::Same),
            ),
            ("Dürer, Albrecht", "ALBRECHT DURER", Some(NameFit::Same)),
            (
                "Albrecht Duerer",
                "Dürer, Albrecht, 1471-1528",
                Some(NameFit::Near),
            ),
            (
                "J. M. W. Turner",
                "Turner, Joseph Mallord William",
                Some(NameFit::Initials),
            ),
            ("Rembrandt", "Rembrandt van Rijn", Some(NameFit::Part)),
            ("20th century-Fox", "20th Century Fox", Some(NameFit::Same)),
            ("Atelier 17", "Atelier 17 (1927-1955)", Some(NameFit::Same)),
            ("Atelier 17", "Atelier", Some(NameFit::Part)),
            (
                "Hieronymus Bosch",
                "Bosch, Hieronymus, 145?-1516",
                Some(NameFit::Same),
            ),
            (
                "Moret, Ernest",
                "Moret, Ernest 19..-....",
                Some(NameFit::Same),
            ),
            ("Jean Martin", "Jean Martinet", None),
            ("Jean Martin", "Jacques Martin", None),
            ("J. Martin", "Jacques Martin", Some(NameFit::Initials)),
            ("Li, Na", "Li, Bo", None),
            ("A. B.", "Anna Berg", None),
            ("", "", None),
        ] {
            assert_eq!(of(a, b), want, "{a} / {b}");
            assert_eq!(of(b, a), want, "{b} / {a}");
        }
    }

    #[test]
    fn lives_are_read_in_sentences() {
        let of = |t: &str| {
            let (born, died) = life(t);
            let show = |y: Option<Years>| y.map(|y| y.to_string()).unwrap_or_default();
            format!("{} | {}", show(born), show(died))
        };
        for (text, want) in [
            ("Hugo, Victor (1802-1885)", "1802 | 1885"),
            ("Dutch painter, printmaker, 1606-1669", "1606 | 1669"),
            ("Víctor (1951-....)", "1951 | "),
            ("Salsa, 19..-...., artiste", "~1900/1999 | "),
            ("Rembrandt Peale, 1778?-1860", "~1778 | 1860"),
            ("peintre (vers 1450–1516)", "~1450 | ~1516"),
            ("active 1802, catalogue 12345-12346", " | "),
        ] {
            assert_eq!(of(text), want, "{text}");
        }
    }

    #[test]
    fn dates_contradict_only_when_they_must() {
        let y = Years::year;
        let near = |from, to| Years {
            from,
            to,
            about: true,
        };
        assert_eq!(y(1606).agrees(y(1606)), Agreement::Exact);
        assert_eq!(y(1606).agrees(y(1608)), Agreement::Near);
        assert_eq!(y(1606).agrees(y(1609)), Agreement::Contradicts);
        assert_eq!(near(1600, 1600).agrees(y(1609)), Agreement::Near);
        assert_eq!(near(1600, 1600).agrees(y(1600)), Agreement::Near);
        assert_eq!(near(1900, 1999).agrees(y(1885)), Agreement::Contradicts);
    }
}
