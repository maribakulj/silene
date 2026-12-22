-- Everything here is public, except `held`, and `state` which other modules own.

CREATE TABLE meta (key TEXT PRIMARY KEY, value ANY NOT NULL) WITHOUT ROWID;
INSERT INTO meta (key, value) VALUES ('media_key', randomblob(32));

CREATE TABLE state (
    space TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (space, key)
) WITHOUT ROWID;

CREATE TABLE sources (
    key TEXT PRIMARY KEY,
    records INTEGER NOT NULL,
    last_success INTEGER,
    cursor TEXT,
    policy_revision INTEGER NOT NULL
) WITHOUT ROWID;

-- One line per change of what is public. `at` is written last, so that no
-- harvester can have passed a date before the changes it covers are visible.
CREATE TABLE commits (no INTEGER PRIMARY KEY, at INTEGER NOT NULL);

CREATE TABLE docs (
    doc INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE,
    source TEXT NOT NULL,
    changed INTEGER NOT NULL REFERENCES commits (no),
    -- Whether the public could ever read it: only then its removal is told.
    served INTEGER NOT NULL,
    title_key TEXT,
    first_year INTEGER,
    last_year INTEGER,
    -- The levels the record names above it, the nearest first, one a line.
    above TEXT,
    -- The nearest of them that is published.
    parent TEXT
);
CREATE INDEX docs_changed ON docs (changed);
CREATE INDEX docs_title ON docs (title_key);
CREATE INDEX docs_first ON docs (first_year, last_year);
CREATE INDEX docs_last ON docs (last_year);
CREATE INDEX docs_parent ON docs (parent) WHERE parent IS NOT NULL;
CREATE INDEX docs_source ON docs (source);

-- The derived pictures each record cites (media.rs).
CREATE TABLE media (id TEXT NOT NULL, doc INTEGER NOT NULL, PRIMARY KEY (id, doc)) WITHOUT ROWID;

CREATE TABLE bodies (doc INTEGER PRIMARY KEY, json TEXT NOT NULL);

-- The records that link to others the public cannot see, with those links: read
-- when the others are published, and by nothing else. A link says there what it
-- is and the identifier it leads to, never a name.
CREATE TABLE held (doc INTEGER PRIMARY KEY, json TEXT NOT NULL);

-- Which records name which others, published or not; `target` is a digest of
-- the other's public identifier.
CREATE TABLE links (
    target INTEGER NOT NULL, doc INTEGER NOT NULL, PRIMARY KEY (target, doc)
) WITHOUT ROWID;

-- The facet values of each record, packed: counting reads this narrow table
-- from end to end instead of one row per value.
CREATE TABLE doc_facets (doc INTEGER PRIMARY KEY, terms BLOB NOT NULL);

-- Facet values, and entities (agents, places, concepts) by public identifier.
-- A term lives as long as a published record cites it.
CREATE TABLE terms (
    term INTEGER PRIMARY KEY,
    kind INTEGER NOT NULL,
    key TEXT NOT NULL,
    label TEXT NOT NULL,
    count INTEGER NOT NULL,
    UNIQUE (kind, key)
);
CREATE INDEX terms_count ON terms (kind, count DESC, label);

CREATE TABLE doc_terms (
    term INTEGER NOT NULL,
    doc INTEGER NOT NULL,
    PRIMARY KEY (term, doc)
) WITHOUT ROWID;

-- How the records write each term (iri = 0), the authority addresses they give
-- (1), and those the institution validated (2).
CREATE TABLE spellings (
    term INTEGER NOT NULL,
    iri INTEGER NOT NULL,
    text TEXT NOT NULL,
    count INTEGER NOT NULL,
    PRIMARY KEY (term, iri, text)
) WITHOUT ROWID;

-- Both hold words already folded by Silene (text.rs), and no copy of them. A
-- row is taken out by giving the same words again: a migration has to rebuild
-- them if what index.rs makes of a record changes.
-- The columns "_one" hold the singular of the words that are not in it
-- (plural.rs).
CREATE VIRTUAL TABLE words USING fts5(
    title, body, title_one, body_one, content = '',
    tokenize = "unicode61 remove_diacritics 0 categories 'L* N* M* Co'"
);
CREATE VIRTUAL TABLE term_words USING fts5(
    label, content = '', prefix = '1 2 3',
    tokenize = "unicode61 remove_diacritics 0 categories 'L* N* M* Co'"
);

-- Identifiers that were public and no longer are; kept without limit.
CREATE TABLE tombstones (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    -- JSON array of collection slugs.
    collections TEXT NOT NULL,
    changed INTEGER NOT NULL REFERENCES commits (no)
) WITHOUT ROWID;
CREATE INDEX tombstones_changed ON tombstones (changed, id);

-- A withdrawn record's words are taken out of the index at once, not at some
-- later merge.
INSERT INTO words (words, rank) VALUES ('secure-delete', 1);
INSERT INTO term_words (term_words, rank) VALUES ('secure-delete', 1);
