//! What a record holds for the staff only: taken out before anything is read.

use crate::{
    vocab,
    xml::{Element, Node},
};
use silene_model::{SensitiveKind, SourceRecord};

/// The elements a type or a label may declare sensitive.
const TYPED: &[&str] = &["type", "label", "measurementsGroup"];

/// Removes the sensitive parts of a record, and tells `out` where they stood.
pub(super) fn withhold(lido: &mut Element, out: &mut SourceRecord) {
    prune(lido, &mut String::new(), out);
}

fn prune(e: &mut Element, path: &mut String, out: &mut SourceRecord) {
    let children = std::mem::take(&mut e.children);
    for node in children {
        let Node::Element(mut child) = node else {
            e.children.push(node);
            continue;
        };
        let kept = path.len();
        if kept > 0 {
            path.push('/');
        }
        path.push_str(&child.name);
        match kind_of(&child) {
            Some(kind) if child.value().is_some() => out.withhold(kind, path.clone()),
            _ => {
                prune(&mut child, path, out);
                e.children.push(Node::Element(child));
            }
        }
        path.truncate(kept);
    }
}

fn kind_of(e: &Element) -> Option<SensitiveKind> {
    // The loan profile of LIDO (EODEM) keeps its conditions in events of its own.
    if e.name == "eventSet" && e.at(&["event", "eventType"]).is_some_and(is_loan_sheet) {
        return Some(SensitiveKind::LoanTerms);
    }
    if e.elements().next().is_none() && is_mail(&e.text()) {
        return Some(SensitiveKind::Contact);
    }
    // "@type" also names authorities and formats on these; no secret there.
    if e.name.ends_with("ID") {
        return None;
    }
    let declared = |name: &str| {
        e.attrs
            .iter()
            .filter(|a| name == a.name)
            .find_map(|a| vocab::meaning("sensitive", &a.value))
    };
    let kind = TYPED.iter().find_map(|name| declared(name))?;
    Some(match kind {
        "insurance" => SensitiveKind::Insurance,
        "price" => SensitiveKind::Price,
        "storage" => SensitiveKind::Storage,
        "loan" => SensitiveKind::LoanTerms,
        "contact" => SensitiveKind::Contact,
        _ => SensitiveKind::Other,
    })
}

fn is_loan_sheet(kind: &Element) -> bool {
    kind.elements()
        .any(|e| vocab::meaning("event", &e.text()) == Some("loan_sheet"))
}

/// The whole value is an e-mail address.
fn is_mail(text: &str) -> bool {
    let address = text.strip_prefix("mailto:").unwrap_or(text);
    address
        .split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && host.contains('.'))
        && !address.contains([' ', '/'])
}
