//! The official LIDO schemas, applied to what others wrote and to what we do.

use std::{fs, io, path::PathBuf, sync::OnceLock};
use uppsala::{Parser, XmlWriteOptions, XsdValidator};

const LIDO: &str = "http://www.lido-schema.org";
const V1_0: &str = "www.lido-schema.org/schema/v1.0/lido-v1.0.xsd";
const V1_1: &str = "www.lido-schema.org/schema/v1.1/lido-v1.1.xsd";
/// Beyond, the messages repeat themselves.
const MAX_MESSAGES: usize = 20;

macro_rules! schemas {
    ($($path:literal,)*) => {
        &[$(($path, include_str!(concat!("../../data/schemas/lido/", $path)))),*]
    };
}

/// Every schema at the path of its address, unmodified.
const SCHEMAS: &[(&str, &str)] = schemas![
    "schemas.opengis.net/gml/3.1.1/base/basicTypes.xsd",
    "schemas.opengis.net/gml/3.1.1/base/coordinateOperations.xsd",
    "schemas.opengis.net/gml/3.1.1/base/coordinateReferenceSystems.xsd",
    "schemas.opengis.net/gml/3.1.1/base/coordinateSystems.xsd",
    "schemas.opengis.net/gml/3.1.1/base/coverage.xsd",
    "schemas.opengis.net/gml/3.1.1/base/dataQuality.xsd",
    "schemas.opengis.net/gml/3.1.1/base/datums.xsd",
    "schemas.opengis.net/gml/3.1.1/base/defaultStyle.xsd",
    "schemas.opengis.net/gml/3.1.1/base/dictionary.xsd",
    "schemas.opengis.net/gml/3.1.1/base/direction.xsd",
    "schemas.opengis.net/gml/3.1.1/base/dynamicFeature.xsd",
    "schemas.opengis.net/gml/3.1.1/base/feature.xsd",
    "schemas.opengis.net/gml/3.1.1/base/geometryAggregates.xsd",
    "schemas.opengis.net/gml/3.1.1/base/geometryBasic0d1d.xsd",
    "schemas.opengis.net/gml/3.1.1/base/geometryBasic2d.xsd",
    "schemas.opengis.net/gml/3.1.1/base/geometryComplexes.xsd",
    "schemas.opengis.net/gml/3.1.1/base/geometryPrimitives.xsd",
    "schemas.opengis.net/gml/3.1.1/base/gml.xsd",
    "schemas.opengis.net/gml/3.1.1/base/gmlBase.xsd",
    "schemas.opengis.net/gml/3.1.1/base/grids.xsd",
    "schemas.opengis.net/gml/3.1.1/base/measures.xsd",
    "schemas.opengis.net/gml/3.1.1/base/observation.xsd",
    "schemas.opengis.net/gml/3.1.1/base/referenceSystems.xsd",
    "schemas.opengis.net/gml/3.1.1/base/temporal.xsd",
    "schemas.opengis.net/gml/3.1.1/base/temporalReferenceSystems.xsd",
    "schemas.opengis.net/gml/3.1.1/base/temporalTopology.xsd",
    "schemas.opengis.net/gml/3.1.1/base/topology.xsd",
    "schemas.opengis.net/gml/3.1.1/base/units.xsd",
    "schemas.opengis.net/gml/3.1.1/base/valueObjects.xsd",
    "schemas.opengis.net/gml/3.1.1/smil/smil20-language.xsd",
    "schemas.opengis.net/gml/3.1.1/smil/smil20.xsd",
    "www.lido-schema.org/schema/v1.0/lido-v1.0.xsd",
    "www.lido-schema.org/schema/v1.1/lido-v1.1.xsd",
    "www.w3.org/1999/xlink.xsd",
    "www.w3.org/2001/03/xml.xsd",
    "www.w3.org/2001/xml.xsd",
    "www.w3.org/2009/01/xml.xsd",
];

/// What the official schema says of each `lido:lido` of a document, wrapped or
/// not; empty when all are valid. The document may name its version of LIDO;
/// if not, 1.1 applies, or 1.0 where only 1.0 finds the record valid.
///
/// Meant to warn: a record that fails is still read.
pub fn validate(xml: &str) -> Vec<String> {
    static VALIDATORS: OnceLock<Result<[XsdValidator; 2], String>> = OnceLock::new();
    let [v1_0, v1_1] = match VALIDATORS.get_or_init(|| build().map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => return vec![format!("LIDO schemas: {e}")],
    };
    let records = match records(xml) {
        Ok(r) if r.is_empty() => return vec!["no lido:lido element".to_owned()],
        Ok(r) => r,
        Err(e) => return vec![e.to_string()],
    };
    let named = |schema: &str| xml.contains(schema);
    let mut out = Vec::new();
    for record in &records {
        out.extend(match (named("lido-v1.0.xsd"), named("lido-v1.1.xsd")) {
            (true, false) => check(v1_0, record),
            (false, true) => check(v1_1, record),
            _ => match check(v1_1, record) {
                errors if errors.is_empty() || check(v1_0, record).is_empty() => Vec::new(),
                errors => errors,
            },
        });
        if out.len() >= MAX_MESSAGES {
            break;
        }
    }
    out.truncate(MAX_MESSAGES);
    out
}

fn check(validator: &XsdValidator, record: &str) -> Vec<String> {
    match parser().parse(record) {
        Ok(doc) => validator
            .validate(&doc)
            .into_iter()
            .map(|e| e.message)
            .collect(),
        Err(e) => vec![e.to_string()],
    }
}

fn parser() -> Parser {
    Parser::new().with_forbid_entities(true)
}

/// Each `lido:lido`, with the namespaces its parents declare.
fn records(xml: &str) -> uppsala::XmlResult<Vec<String>> {
    let doc = parser().parse(xml)?;
    let Some(root) = doc.document_element() else {
        return Ok(Vec::new());
    };
    Ok([root]
        .into_iter()
        .chain(doc.descendants(root))
        .filter(|id| {
            doc.element_qname_parts(*id)
                .is_some_and(|(ns, _, name)| ns == Some(LIDO) && name == "lido")
        })
        .map(|id| {
            let mut out = Vec::new();
            doc.write_node_standalone_bytes(id, &XmlWriteOptions::default(), false, &mut out);
            String::from_utf8_lossy(&out).into_owned()
        })
        .collect())
}

/// The library finds the schemas a schema imports in its own directory only,
/// on disk: they go there under flat names, for the time of the reading.
fn build() -> Result<[XsdValidator; 2], Box<dyn std::error::Error>> {
    let dir = Scratch::new()?;
    for (path, schema) in SCHEMAS {
        fs::write(dir.0.join(flat(path)), flatten(path, schema))?;
    }
    let load = |path: &str| -> Result<XsdValidator, Box<dyn std::error::Error>> {
        let file = dir.0.join(flat(path));
        let schema = fs::read_to_string(&file)?;
        let schema = uppsala::parse(&schema)?;
        Ok(XsdValidator::from_schema_with_base_path(
            &schema,
            Some(&file),
        )?)
    };
    Ok([load(V1_0)?, load(V1_1)?])
}

fn flat(path: &str) -> String {
    path.replace('/', "_")
}

/// The schema with every `schemaLocation` turned into a flat name.
fn flatten(path: &str, schema: &str) -> String {
    const LOCATION: &str = "schemaLocation=\"";
    let mut parts = schema.split(LOCATION);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (location, rest) = part.split_once('"').unwrap_or((part, ""));
        let target = match location.split_once("://") {
            Some((_, address)) => address.to_owned(),
            None => {
                let mut at: Vec<_> = path.split('/').collect();
                at.pop();
                for step in location.split('/') {
                    match step {
                        "." => {}
                        ".." => drop(at.pop()),
                        step => at.push(step),
                    }
                }
                at.join("/")
            }
        };
        out.push_str(&format!("{LOCATION}{}\"{rest}", flat(&target)));
    }
    out
}

/// A new directory of ours alone, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Self> {
        let base = std::env::temp_dir();
        for n in 0..100 {
            let path = base.join(format!("silene-lido-{}-{n}", std::process::id()));
            #[cfg(not(unix))]
            let builder = fs::DirBuilder::new();
            #[cfg(unix)]
            let builder = {
                let mut builder = fs::DirBuilder::new();
                std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
                builder
            };
            match builder.create(&path) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                made => return made.map(|()| Self(path)),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
