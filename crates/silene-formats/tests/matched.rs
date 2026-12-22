//! The links an institution validated, in the formats that are XML or RDF.
#![allow(clippy::unwrap_used)]

mod common;

use common::{MATCHED, matched, published, site};
use silene_formats::{crm, lido};

#[test]
fn validated_links_are_in_every_format() {
    for (p, before) in matched().iter().zip(published()) {
        let xml = lido::write(p, &site());
        assert_eq!(lido::validate(&xml), Vec::<String>::new());
        let rdf = crm::ntriples(p, &site());
        for text in [&xml, &rdf] {
            let cites = p.id != "test_bare";
            assert_eq!(
                MATCHED.iter().any(|iri| text.contains(iri)),
                cites,
                "{}",
                p.id
            );
        }
        let without = lido::write(&before, &site()) + &crm::ntriples(&before, &site());
        assert!(!MATCHED.iter().any(|iri| without.contains(iri)));
    }
}
