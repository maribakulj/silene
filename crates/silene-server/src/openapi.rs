//! The description of `/v1` for programs. Written by hand, held to the real
//! routes by `tests/openapi.rs`.

use crate::{
    AppState, Language, Settings,
    answer::{self, Problem},
    formats::{LINKED_ART, MANIFEST},
    linked_art::ENDPOINTS,
    params::{Params, SEARCH},
};
use axum::{
    extract::{RawQuery, State},
    http::HeaderMap,
    response::Response,
};
use serde_json::{Map, Value, json};
use silene_formats::linked_art;
use silene_store::{Facet, MAX_DEPTH};

pub(crate) async fn document(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    asked: HeaderMap,
) -> Result<Response, Problem> {
    let params = Params::read(&query.unwrap_or_default(), &["lang"])?;
    let language = match params.one("lang")? {
        // Programmers expect English; it does not follow their browser.
        None => Language::English,
        Some(code) => {
            Language::from_code(code).ok_or_else(|| Problem::parameter("lang", "`en` or `fr`."))?
        }
    };
    Ok(answer::json(&asked, &of(&state.settings(), language), None))
}

fn facet_names() -> Vec<&'static str> {
    Facet::ALL.iter().map(|f| f.name()).collect()
}

pub(crate) fn of(settings: &Settings, language: Language) -> Value {
    Describe(language).all(settings)
}

struct Describe(Language);

impl Describe {
    fn say<'a>(&self, english: &'a str, french: &'a str) -> &'a str {
        match self.0 {
            Language::English => english,
            Language::French => french,
        }
    }

    fn parameter(&self, name: &str) -> Value {
        let one = |english: &str, french: &str, schema: Value| json!({"name": name, "in": "query", "description": self.say(english, french), "schema": schema});
        let text = json!({"type": "string", "maxLength": 512});
        let year = json!({"type": "integer", "minimum": -999_999, "maximum": 999_999});
        match name {
            "q" => one(
                "Words to find anywhere in the record. All must match; case, accents, singular and plural do not count, and the records that have the words as typed come first.",
                "Mots à trouver n’importe où dans la notice. Tous doivent y être ; la casse, les accents, le singulier et le pluriel ne comptent pas, et les notices qui ont les mots tels quels viennent d’abord.",
                text,
            ),
            "title" => one(
                "Words to find in the title.",
                "Mots à trouver dans le titre.",
                text,
            ),
            "from" => one(
                "First year, negative before our era. A record matches when its dates overlap the span.",
                "Première année, négative avant notre ère. Une notice est retenue quand ses dates recoupent la période.",
                year,
            ),
            "to" => one("Last year.", "Dernière année.", year),
            "sort" => one(
                "`relevance` sorts by title when there is no text.",
                "`relevance` (pertinence) trie par titre quand il n’y a pas de texte ; `title` par titre, `oldest` et `newest` par date, `updated` par dernière modification.",
                json!({"type": "string", "enum": ["relevance", "title", "oldest", "newest", "updated"], "default": "relevance"}),
            ),
            "page" => one(
                "Page, from 1. Only the first 10,000 results can be paged; OAI-PMH and the exports give everything.",
                "Page, à partir de 1. Seuls les 10 000 premiers résultats se parcourent ; OAI-PMH et les exports donnent tout.",
                json!({"type": "integer", "minimum": 1, "maximum": MAX_DEPTH, "default": 1}),
            ),
            "page_size" => one(
                "Results in a page.",
                "Nombre de résultats par page.",
                json!({"type": "integer", "minimum": 1, "maximum": 100, "default": 20}),
            ),
            "facet_size" => one(
                "Values given for each facet.",
                "Nombre de valeurs données par facette.",
                json!({"type": "integer", "minimum": 1, "maximum": 100, "default": 20}),
            ),
            "facets" => {
                let mut out = one(
                    "Facets to count, separated by commas.",
                    "Facettes à compter, séparées par des virgules.",
                    json!({"type": "array", "items": {"type": "string", "enum": facet_names()}}),
                );
                out["style"] = "form".into();
                out["explode"] = false.into();
                out
            }
            "include" => one(
                "`record` gives the whole record of each result.",
                "`record` donne la notice entière de chaque résultat.",
                json!({"type": "string", "enum": ["record"]}),
            ),
            facet => {
                let mut out = one(
                    &format!(
                        "Keeps the records whose `{facet}` is this value, as the facets give it. Repeated: any of the values (10 at most). Different facets: all of them."
                    ),
                    &format!(
                        "Ne garde que les notices dont `{facet}` a cette valeur, telle que la donnent les facettes. Répété : l’une des valeurs (10 au plus). Facettes différentes : toutes à la fois."
                    ),
                    json!({"type": "array", "maxItems": 10, "items": {"type": "string", "maxLength": 512}}),
                );
                out["style"] = "form".into();
                out["explode"] = true.into();
                out
            }
        }
    }

    fn parameters(&self, names: &[&str]) -> Vec<Value> {
        names.iter().map(|n| self.parameter(n)).collect()
    }

    /// The errors any route may give, then its own.
    fn errors(&self, own: &[(&str, &str)]) -> Map<String, Value> {
        let common = [
            (
                "400",
                self.say(
                    "A parameter is unknown or out of bounds.",
                    "Un paramètre est inconnu ou hors limites.",
                ),
            ),
            (
                "401",
                self.say(
                    "A key is needed, or the one given is not known.",
                    "Il faut une clé, ou celle donnée n’est pas connue.",
                ),
            ),
            (
                "429",
                self.say(
                    "Too many requests: see `Retry-After`.",
                    "Trop de requêtes : voir `Retry-After`.",
                ),
            ),
            (
                "503",
                self.say(
                    "The catalogue is closed or busy: see `Retry-After`.",
                    "Le catalogue est fermé ou occupé : voir `Retry-After`.",
                ),
            ),
        ];
        let all = common.iter().chain(own).map(|(code, description)| {
            let problem = json!({
                "description": description,
                "content": {"application/problem+json": {"schema": {"$ref": "#/components/schemas/Problem"}}},
            });
            ((*code).to_owned(), problem)
        });
        all.collect()
    }

    fn path(
        &self,
        (english, french): (&str, &str),
        parameters: Vec<Value>,
        schema: &str,
        errors: &[(&str, &str)],
    ) -> Value {
        let mut responses = self.errors(errors);
        responses.insert(
            "200".to_owned(),
            json!({
                "description": self.say("Found.", "Trouvé."),
                "headers": {"ETag": {"schema": {"type": "string"}}},
                "content": {"application/json": {"schema": {"$ref": format!("#/components/schemas/{schema}")}}},
            }),
        );
        json!({"get": {"summary": self.say(english, french), "parameters": parameters, "responses": responses}})
    }

    /// A route that gives a document of another format than ours.
    fn document(
        &self,
        summary: (&str, &str),
        parameters: Vec<Value>,
        mime: &str,
        errors: &[(&str, &str)],
    ) -> Value {
        let mut out = self.path(summary, parameters, "", errors);
        out["get"]["responses"]["200"] = json!({
            "description": self.say("The document.", "Le document."),
            "content": {mime: {"schema": {"type": "string"}}},
        });
        out
    }

    fn in_path(&self, name: &str, english: &str, french: &str, only: &[&str]) -> Value {
        let mut schema = json!({"type": "string"});
        if !only.is_empty() {
            schema["enum"] = json!(only);
        }
        json!({"name": name, "in": "path", "required": true, "description": self.say(english, french), "schema": schema})
    }

    fn all(&self, settings: &Settings) -> Value {
        let of = &settings.formats;
        let forms: Vec<&str> = of.iter().map(|f| f.name).collect();
        let exports: Vec<&str> = of.iter().flat_map(|f| f.exports).map(|e| e.name).collect();
        let missing = (
            "404",
            self.say(
                "Nothing is published under this identifier.",
                "Rien n’est publié sous cet identifiant.",
            ),
        );
        let gone = (
            "410",
            self.say(
                "It was published and no longer is.",
                "La notice a été publiée et ne l’est plus.",
            ),
        );
        let search: Vec<&str> = SEARCH.into_iter().chain(["include"]).collect();
        let facets: Vec<&str> = SEARCH
            .into_iter()
            .filter(|p| !matches!(*p, "sort" | "page" | "page_size"))
            .collect();
        let paging = ["page", "page_size", "include"];
        let with = |first: Value, more: &[&str]| {
            let mut all = vec![first];
            all.extend(self.parameters(more));
            all
        };
        let record = || {
            self.in_path(
                "id",
                "The record's public identifier.",
                "L’identifiant public de la notice.",
                &[],
            )
        };
        let entity = || {
            self.in_path(
                "id",
                "The entity's identifier, as records give it.",
                "L’identifiant de l’entité, tel que le donnent les notices.",
                &[],
            )
        };
        let mut paths = json!({
            "/v1/search": self.path(("Search", "Chercher"), self.parameters(&search), "Results", &[]),
            "/v1/facets": self.path(
                ("Count the values of a search", "Compter les valeurs d’une recherche"),
                self.parameters(&facets),
                "Facets",
                &[],
            ),
            "/v1/suggest": self.path(
                (
                    "Complete what is being typed: names, terms, places, collections and titles",
                    "Compléter ce qui est tapé : noms, termes, lieux, collections et titres",
                ),
                vec![
                    json!({"name": "q", "in": "query", "required": true, "description": self.say("The first letters.", "Les premières lettres."), "schema": {"type": "string", "maxLength": 512}}),
                    json!({"name": "limit", "in": "query", "description": self.say("Suggestions given.", "Nombre de suggestions."), "schema": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10}}),
                ],
                "Suggestions",
                &[],
            ),
            "/v1/collections": self.path(("Collections and sources", "Collections et sources"), vec![], "Collections", &[]),
            "/v1/records/{id}": self.path(("A record", "Une notice"), vec![record()], "Record", &[missing, gone]),
            "/v1/records/{id}.{format}": self.document(
                ("A record in one of its forms", "Une notice dans l’une de ses formes"),
                vec![
                    record(),
                    self.in_path(
                        "format",
                        "The form wanted. A record gives in `links` those it has: LIDO is for objects and pictures, EAD for a whole fonds, IIIF for records with pictures.",
                        "La forme voulue. Une notice donne dans `links` celles qu’elle a : LIDO vaut pour les objets et les images, EAD pour un fonds entier, IIIF pour les notices qui ont des images.",
                        &forms,
                    ),
                ],
                "*/*",
                &[missing, gone],
            ),
            "/v1/records/{id}/parts": self.path(
                (
                    "The direct parts of a record, in the order of the source",
                    "Les parties directes d’une notice, dans l’ordre de la source",
                ),
                with(record(), &paging),
                "Results",
                &[missing, gone],
            ),
            "/v1/entities/{id}": self.path(
                (
                    "An agent, a place, a term, an exhibition or a collection, and the records that cite it",
                    "Une personne, un lieu, un terme, une exposition ou une collection, et les notices qui le citent",
                ),
                with(entity(), &paging),
                "Entity",
                &[missing],
            ),
            "/v1/export/{format}": self.document(
                (
                    "Every published record in one file, or the results of a search when one is asked, up to 10,000. Two downloads at most at once. A file cut short is not whole: ask again",
                    "Toutes les notices publiées en un fichier, ou les résultats d’une recherche si elle est donnée, 10 000 au plus. Deux téléchargements au plus à la fois. Un fichier coupé n’est pas entier : redemandez-le",
                ),
                vec![self.in_path(
                    "format",
                    "`jsonl` holds one JSON record a line, `nt` CIDOC CRM in N-Triples, `lido.xml` the objects and pictures, `csv` a table for a spreadsheet, which says less. EAD is given fonds by fonds, with the records.",
                    "`jsonl` contient une notice JSON par ligne, `nt` le CIDOC CRM en N-Triples, `lido.xml` les objets et les images, `csv` un tableau pour un tableur, qui en dit moins. EAD se donne fonds par fonds, avec les notices.",
                    &exports,
                )],
                "*/*",
                &[missing],
            ),
        });
        let mut add = |name: &str, path: Value| paths[name] = path;
        let iiif = "application/ld+json";
        if forms.contains(&MANIFEST) {
            add(
                "/records/{id}/manifest",
                self.document(
                    (
                        "The IIIF manifest of a record's pictures",
                        "Le manifeste IIIF des images d’une notice",
                    ),
                    vec![record()],
                    iiif,
                    &[missing, gone],
                ),
            );
            add(
                "/v1/collections/{id}/manifest",
                self.document(
                    (
                        "The IIIF manifests of a collection",
                        "Les manifestes IIIF d’une collection",
                    ),
                    vec![self.in_path(
                        "id",
                        "The collection's identifier.",
                        "L’identifiant de la collection.",
                        &[],
                    )],
                    iiif,
                    &[missing],
                ),
            );
        }
        if forms.contains(&LINKED_ART) {
            add(
                "/la/{type}/{id}",
                self.document(
                    (
                        "A Linked Art document. `/records/{id}` and `/entities/{id}` give the same to who asks for `application/ld+json`",
                        "Un document Linked Art. `/records/{id}` et `/entities/{id}` donnent le même à qui demande `application/ld+json`",
                    ),
                    vec![
                        self.in_path(
                            "type",
                            "The endpoint of Linked Art for that class of document.",
                            "Le point d’accès de Linked Art pour cette classe de document.",
                            &ENDPOINTS,
                        ),
                        self.in_path(
                            "id",
                            "The identifier of a record or of an entity.",
                            "L’identifiant d’une notice ou d’une entité.",
                            &[],
                        ),
                    ],
                    linked_art::MEDIA_TYPE,
                    &[missing, gone],
                ),
            );
        }
        json!({
            "openapi": "3.1.0",
            "info": {
                "title": settings.site.name,
                "version": "1",
                "description": self.say(
                    "Search and read the published records. Harvesting is at `/oai` (OAI-PMH 2.0).",
                    "Chercher et lire les notices publiées. Le moissonnage est à l’adresse `/oai` (OAI-PMH 2.0).",
                ),
            },
            "servers": [{"url": settings.site.base_url}],
            "security": [{}, {"key": []}, {"bearer": []}],
            "paths": paths,
            "components": {
                "securitySchemes": {
                    "key": {"type": "apiKey", "in": "header", "name": "X-Api-Key"},
                    "bearer": {"type": "http", "scheme": "bearer"},
                },
                "schemas": self.schemas(),
            },
        })
    }

    fn schemas(&self) -> Value {
        let string = json!({"type": "string"});
        let strings = json!({"type": "array", "items": {"type": "string"}});
        let maybe = json!({"type": ["string", "null"]});
        let count = json!({"type": "integer", "minimum": 0});
        let list = |of: &str| json!({"type": "array", "items": {"$ref": format!("#/components/schemas/{of}")}});
        let object = |properties: Value, optional: &[&str]| {
            let required: Vec<String> = properties
                .as_object()
                .into_iter()
                .flat_map(|p| p.keys())
                .filter(|k| !optional.contains(&k.as_str()))
                .cloned()
                .collect();
            json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
        };
        let mut results = json!({
            "total": count, "page": count, "page_size": count,
            "items": list("Summary"),
            "links": {"type": "object", "additionalProperties": string},
            "facets": {"$ref": "#/components/schemas/FacetValues"},
        });
        let page = object(results.clone(), &["facets"]);
        if let Some(p) = results.as_object_mut() {
            p.remove("facets");
            for (name, schema) in [
                ("id", &string),
                ("kind", &string),
                ("label", &string),
                ("labels", &strings),
                ("same_as", &strings),
                ("validated", &strings),
            ] {
                p.insert(name.to_owned(), schema.clone());
            }
        }
        json!({
            "Results": page,
            "Entity": object(results, &[]),
            "Summary": object(json!({
                "id": string, "url": string, "source": string, "updated": string, "title": string,
                "domain": string, "kind": string, "types": strings, "makers": strings,
                "date": maybe, "thumbnail": maybe,
                "snippet": {
                    "type": "object",
                    "description": self.say(
                        "Where the words were found. Marks are [start, end[ in characters.",
                        "Où les mots ont été trouvés. Les marques sont [début, fin[ en caractères.",
                    ),
                    "properties": {"text": string, "marks": {"type": "array", "items": {"type": "array", "items": {"type": "integer"}}}},
                    "required": ["text", "marks"],
                },
                "record": {"type": "object"},
            }), &["snippet", "record"]),
            "Record": object(json!({
                "id": string, "source": string, "updated": string, "title": string,
                "record": {"type": "object", "description": self.say(
                    "The record as published. Absent fields are empty or withheld.",
                    "La notice telle qu’elle est publiée. Un champ absent est vide ou réservé.",
                )},
                "entities": {"type": "array", "items": object(json!({"id": string, "kind": string, "label": string}), &[])},
                "links": {"type": "object"},
            }), &["links"]),
            "FacetValue": object(json!({"value": string, "label": string, "count": count}), &[]),
            "FacetValues": {"type": "object", "additionalProperties": list("FacetValue")},
            "Facets": object(json!({"total": count, "facets": {"$ref": "#/components/schemas/FacetValues"}}), &[]),
            "Suggestions": object(json!({"suggestions": {"type": "array", "items": object(
                json!({"label": string, "url": string, "facet": string, "value": string, "count": count, "record": string}),
                &["facet", "value", "count", "record"])}}), &[]),
            "Collections": object(json!({
                "collections": {"type": "array", "items": object(json!({"id": string, "label": string, "count": count, "url": string, "manifest": maybe}), &[])},
                "sources": {"type": "array", "items": object(json!({"id": string, "label": string, "count": count}), &[])},
                "direct": {"type": "array", "description": self.say(
                    "The sources asked at each visit: searched alone, by `source`.",
                    "Les sources interrogées à chaque visite : cherchées seules, par `source`.",
                ), "items": object(json!({"id": string, "label": string}), &[])},
            }), &[]),
            "Problem": {
                "type": "object",
                "properties": {"type": string, "title": string, "status": {"type": "integer"}, "detail": string, "code": string, "parameter": string, "request_id": string},
                "required": ["type", "title", "status", "detail", "code", "request_id"],
            },
        })
    }
}
