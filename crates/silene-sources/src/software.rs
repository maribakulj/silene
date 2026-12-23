//! The software institutions have: how to recognise each, and which way leads
//! into it.

use crate::config::Kind;
use crate::failure::Lang;
use silene_model::Domain;

/// What an account is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Account {
    Password,
    /// A key alone.
    Key,
    /// A key and the name of the user it belongs to.
    UserAndKey,
}

/// How Silene gets in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Its public interface.
    Open(Kind),
    /// Its interface, with an account the institution creates itself.
    WithAccount(Kind, Account),
    /// No interface Silene knows: an export, or an access the vendor opens.
    Closed,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Software {
    /// Stable, for configuration and reports.
    pub id: &'static str,
    pub name: &'static str,
    /// The trade it was made for, when it is only one.
    pub domain: Option<Domain>,
    pub way: Way,
    /// Any of these, in lower case, in the address, the cookies or the page.
    marks: &'static [&'static str],
    /// Where a page's address leaves that of the installation.
    pub inside: &'static [&'static str],
    /// What to do so that Silene can read it: in French, in English.
    advice: [&'static str; 2],
    /// What to ask for in writing.
    rights: [&'static str; 2],
}

/// Installed and read from end to end on GitHub, in these versions and no
/// other: docs/certification.md says by which run, and what it proves.
const CERTIFIED: [(&str, &[&str]); 15] = [
    ("koha", &["25.11.11"]),
    ("pmb", &["8.1.1.8"]),
    ("atom", &["2.10.2"]),
    ("archivesspace", &["4.1.1"]),
    ("collectiveaccess", &["2.0.9", "2.0.12"]),
    ("collectionspace", &["9.0.1"]),
    ("dspace", &["8.2", "9.2"]),
    ("omeka_s", &["4.1.1", "4.2.1"]),
    ("omeka_classic", &["3.2"]),
    ("piwigo", &["16.2.0"]),
    ("resourcespace", &["10.6"]),
    ("phraseanet", &["4.2.5"]),
    ("elasticsearch", &["7.17.29", "8.15.3"]),
    ("opensearch", &["1.3.20", "2.19.8"]),
    ("solr", &["9.11.0", "10.1.0"]),
];

impl Software {
    /// The versions it is certified in: none for most.
    pub fn certified(&self) -> &'static [&'static str] {
        let found = CERTIFIED.iter().find(|(id, _)| *id == self.id);
        found.map_or(&[], |(_, versions)| versions)
    }

    pub fn advice(&self, lang: Lang) -> &'static str {
        self.advice[lang as usize]
    }

    pub fn kind(&self) -> Option<Kind> {
        match self.way {
            Way::Open(kind) | Way::WithAccount(kind, _) => Some(kind),
            Way::Closed => None,
        }
    }
}

const LIBRARY: Option<Domain> = Some(Domain::Library);
const ARCHIVE: Option<Domain> = Some(Domain::Archive);
const MUSEUM: Option<Domain> = Some(Domain::Museum);
const PHOTO: Option<Domain> = Some(Domain::Photo);

const OAI_RIGHTS: [&str; 2] = [
    "l'activation du serveur OAI-PMH, limité aux notices déjà visibles par le public",
    "the OAI-PMH server to be enabled, limited to the records the public can already see",
];
const VENDOR: [&str; 2] = [
    "Demandez à l'éditeur un accès en lecture aux notices publiques (OAI-PMH de préférence). En attendant, un export dans un dossier que Silene surveille suffit.",
    "Ask the vendor for read access to the public records (OAI-PMH if possible). Meanwhile, an export to a folder Silene watches is enough.",
];
const LIDO: [&str; 2] = [
    "Demandez un export LIDO des fiches publiées, déposé régulièrement dans un dossier que Silene surveille, ou un accès OAI-PMH en LIDO.",
    "Ask for a LIDO export of the published records, dropped regularly into a folder Silene watches, or for OAI-PMH access in LIDO.",
];
const LIDO_RIGHTS: [&str; 2] = [
    "un accès OAI-PMH en LIDO aux seules fiches publiées, ou à défaut un export LIDO régulier de ces fiches",
    "OAI-PMH access in LIDO to the published records only, or failing that a regular LIDO export of them",
];
/// Its export to Joconde is validated by the French ministry of culture.
const JOCONDE: [&str; 2] = [
    "Dans votre logiciel, faites un export complet vers Joconde, puis donnez à Silene le dossier obtenu, images comprises. Pour une mise à jour sans rien faire, demandez à l'éditeur un accès OAI-PMH, en LIDO si possible.",
    "In your software, make a full export to Joconde, then give Silene the resulting folder, pictures included. To be kept up to date without doing anything, ask the vendor for OAI-PMH access, in LIDO if possible.",
];
const JOCONDE_RIGHTS: [&str; 2] = [
    "un accès OAI-PMH aux seules fiches publiées, en LIDO si possible, ou à défaut un export régulier vers Joconde de ces fiches, déposé dans un dossier",
    "OAI-PMH access to the published records only, in LIDO if possible, or failing that a regular export of them in the Joconde format, dropped into a folder",
];
const MARC: [&str; 2] = [
    "Demandez l'ouverture du serveur OAI-PMH ou SRU du catalogue public, ou un export MARC régulier sans les données des lecteurs.",
    "Ask for the public catalogue's OAI-PMH or SRU server to be opened, or for a regular MARC export without patron data.",
];
const MARC_RIGHTS: [&str; 2] = [
    "un accès en lecture au serveur OAI-PMH ou SRU du catalogue public, ou à défaut un export MARC (UNIMARC ou MARC 21) régulier, sans aucune donnée de lecteur",
    "read access to the public catalogue's OAI-PMH or SRU server, or failing that a regular MARC export (UNIMARC or MARC 21), without any patron data",
];
const EAD: [&str; 2] = [
    "Demandez l'ouverture du serveur OAI-PMH du portail, ou un export EAD des instruments de recherche publiés.",
    "Ask for the portal's OAI-PMH server to be opened, or for an EAD export of the published finding aids.",
];
const EAD_RIGHTS: [&str; 2] = [
    "un accès OAI-PMH aux seuls instruments de recherche publiés, en EAD si possible, ou à défaut leur export EAD régulier",
    "OAI-PMH access to the published finding aids only, in EAD if possible, or failing that a regular EAD export of them",
];

/// They have no page to know them by: their own answer tells.
const fn index(id: &'static str, name: &'static str, kind: Kind) -> Software {
    Software {
        id,
        name,
        domain: None,
        way: Way::Open(kind),
        marks: &[],
        inside: &[],
        advice: [
            "Donnez à Silene une adresse qu'il peut joindre et, si le moteur est protégé, une clé limitée à la lecture de l'index du catalogue.",
            "Give Silene an address it can reach and, if the engine is protected, a key limited to reading the catalogue's index.",
        ],
        rights: [
            "l'adresse du moteur et une clé limitée à la lecture du seul index du catalogue public",
            "the address of the engine and a key limited to reading the public catalogue's index only",
        ],
    }
}

/// The first one a page shows is taken: the most telling marks come first.
pub static ALL: &[Software] = &[
    Software {
        id: "koha",
        name: "Koha",
        domain: LIBRARY,
        way: Way::Open(Kind::Koha),
        marks: &["content=\"koha", "/cgi-bin/koha/"],
        inside: &["/cgi-bin/"],
        advice: [
            "Dans l'administration de Koha, activez la préférence « OAI-PMH », sans fichier de configuration : le format marcxml est alors proposé.",
            "In Koha's administration, enable the \"OAI-PMH\" preference, without a configuration file: the marcxml format is then offered.",
        ],
        rights: OAI_RIGHTS,
    },
    Software {
        id: "pmb",
        name: "PMB",
        domain: LIBRARY,
        way: Way::Open(Kind::Pmb),
        marks: &["/opac_css/", "pmbopac-", "phpmybibli-opacdb"],
        inside: &["/opac_css", "/ws/"],
        advice: [
            "Dans l'administration de PMB, créez un connecteur sortant OAI avec les notices à publier, puis donnez son adresse à Silene.",
            "In PMB's administration, create an OAI outgoing connector with the records to publish, then give Silene its address.",
        ],
        rights: [
            "la création d'un connecteur sortant OAI-PMH, limité aux notices visibles à l'OPAC et sans donnée de lecteur",
            "an outgoing OAI-PMH connector to be created, limited to the records shown in the public catalogue and without patron data",
        ],
    },
    Software {
        id: "atom",
        name: "AtoM",
        domain: ARCHIVE,
        way: Way::Open(Kind::Atom),
        marks: &[
            "atom_challenge",
            "informationobject/browse",
            "accesstomemory.org",
            "/plugins/ardominion",
            "/plugins/sfdominion",
            "atom_authenticated=",
        ],
        inside: &["/index.php", "/;", "/informationobject"],
        advice: [
            "Dans AtoM, activez le module arOaiPlugin et, dans les réglages OAI, laissez l'accès sans clé.",
            "In AtoM, enable the arOaiPlugin plugin and, in the OAI settings, leave access without a key.",
        ],
        rights: OAI_RIGHTS,
    },
    Software {
        id: "archivesspace",
        name: "ArchivesSpace",
        domain: ARCHIVE,
        way: Way::Open(Kind::Archivesspace),
        marks: &[
            "_archivesspace-public_session",
            "archivesspace public interface",
        ],
        inside: &["/repositories", "/oai"],
        advice: [
            "Faites ouvrir le service OAI-PMH d'ArchivesSpace (port 8082, adresse /oai) sur le site public.",
            "Have ArchivesSpace's OAI-PMH service (port 8082, path /oai) opened on the public site.",
        ],
        rights: OAI_RIGHTS,
    },
    Software {
        id: "collectionspace",
        name: "CollectionSpace",
        domain: MUSEUM,
        way: Way::Open(Kind::Collectionspace),
        marks: &[
            "cspacepublicbrowser",
            "cspace-ui",
            "cspaceui",
            "cspace-public",
        ],
        inside: &["/gateway/", "/cspace/"],
        advice: [
            "Donnez l'adresse de la passerelle publique de CollectionSpace (…/gateway/nom).",
            "Give the address of CollectionSpace's public gateway (…/gateway/name).",
        ],
        rights: [
            "l'ouverture de la passerelle publique de CollectionSpace, limitée aux fiches publiées",
            "CollectionSpace's public gateway to be opened, limited to published records",
        ],
    },
    Software {
        id: "collectiveaccess",
        name: "CollectiveAccess",
        domain: None,
        way: Way::WithAccount(Kind::Collectiveaccess, Account::Password),
        marks: &[
            "ca_collectiveaccess_ui_locale",
            "/pawtucket",
            "collectiveaccess=",
            "collectiveaccess logo",
        ],
        inside: &["/index.php", "/service.php", "/Detail", "/Browse", "/Front"],
        advice: [
            "Dans Providence, créez un utilisateur dont le rôle ne permet que la lecture par les services web, puis donnez l'adresse de Providence et ce compte.",
            "In Providence, create a user whose role only allows reading through the web services, then give Providence's address and this account.",
        ],
        rights: [
            "un compte dont le rôle ne permet que la recherche et la lecture par les services web, limité aux fiches accessibles au public",
            "an account whose role only allows searching and reading through the web services, limited to records accessible to the public",
        ],
    },
    Software {
        id: "museum_digital",
        name: "museum-digital",
        domain: MUSEUM,
        way: Way::Open(Kind::MuseumDigital),
        marks: &[
            ".museum-digital.de",
            ".museum-digital.org",
            "museum-digital:",
        ],
        inside: &["/institution", "/object", "/json", "/oai", "/collection"],
        advice: LIDO,
        rights: LIDO_RIGHTS,
    },
    Software {
        id: "piwigo",
        name: "Piwigo",
        domain: PHOTO,
        way: Way::Open(Kind::Piwigo),
        marks: &["content=\"piwigo", "pwg_id="],
        inside: &["/index", "/picture", "/ws.php"],
        advice: [
            "Rendez publics les albums à montrer : Silene lit ce que voit un visiteur sans compte.",
            "Make the albums to show public: Silene reads what a visitor without an account sees.",
        ],
        rights: [
            "l'ouverture au public des albums à diffuser, et de l'adresse ws.php",
            "the albums to share, and the ws.php address, to be opened to the public",
        ],
    },
    Software {
        id: "resourcespace",
        name: "ResourceSpace",
        domain: PHOTO,
        way: Way::WithAccount(Kind::Resourcespace, Account::UserAndKey),
        marks: &["resourcespace"],
        inside: &["/pages/", "/api", "/login.php"],
        advice: [
            "Créez dans ResourceSpace un utilisateur d'un groupe sans droit d'écriture, limité aux ressources à diffuser, et donnez à Silene son nom et sa clé d'API.",
            "In ResourceSpace, create a user in a group without any right to write, limited to the resources to share, and give Silene its name and API key.",
        ],
        rights: [
            "un utilisateur sans droit d'écriture, limité aux ressources à diffuser, et sa clé d'API",
            "a user without any right to write, limited to the resources to share, and its API key",
        ],
    },
    Software {
        id: "phraseanet",
        name: "Phraseanet",
        domain: PHOTO,
        way: Way::WithAccount(Kind::Phraseanet, Account::Key),
        marks: &["phraseanet"],
        inside: &["/login", "/prod", "/api"],
        advice: [
            "Dans Phraseanet, créez un utilisateur limité aux collections à diffuser, puis une application d'API à son nom, et donnez son jeton à Silene.",
            "In Phraseanet, create a user limited to the collections to share, then an API application in its name, and give Silene its token.",
        ],
        rights: [
            "un utilisateur limité à la consultation des collections à diffuser, et un jeton d'API à son nom",
            "a user limited to viewing the collections to share, and an API token in its name",
        ],
    },
    Software {
        id: "omeka_s",
        name: "Omeka S",
        domain: None,
        way: Way::Open(Kind::OmekaS),
        marks: &["content=\"omeka s", "/application/asset/", "omeka-s"],
        inside: &["/s/", "/api", "/admin"],
        advice: [
            "Faites ouvrir l'adresse /api du site, que certains hébergeurs bloquent.",
            "Have the site's /api address opened: some hosts block it.",
        ],
        rights: [
            "l'ouverture en lecture de l'adresse /api, sans clé, qui ne donne que les contenus publics",
            "read access to the /api address, without a key, which only gives public content",
        ],
    },
    Software {
        id: "omeka_classic",
        name: "Omeka Classic",
        domain: None,
        way: Way::Open(Kind::OmekaClassic),
        marks: &[
            "content=\"omeka",
            "/application/views/scripts/",
            "omeka.jquery",
        ],
        inside: &["/items", "/collections", "/exhibits", "/admin", "/api"],
        advice: [
            "Dans les réglages d'Omeka Classic, activez l'API (onglet API), ou installez le greffon OAI-PMH Repository.",
            "In Omeka Classic's settings, enable the API (API tab), or install the OAI-PMH Repository plugin.",
        ],
        rights: [
            "l'activation de l'API en lecture, sans clé, qui ne donne que les contenus publics",
            "the read API to be enabled, without a key, which only gives public content",
        ],
    },
    Software {
        id: "dspace",
        name: "DSpace",
        domain: None,
        way: Way::Open(Kind::Dspace),
        marks: &[
            "content=\"dspace",
            // The page of its server, beside the public site.
            "(customized for dspace)",
            "<ds-app",
            "dspace-angular",
            "/xmlui/",
            "/jspui/",
        ],
        inside: &[
            "/handle",
            "/home",
            "/items",
            "/xmlui",
            "/jspui",
            "/server",
            "/browse",
            "/collections",
            "/communities",
        ],
        advice: [
            "Faites ouvrir l'adresse /server/api de DSpace, ou son serveur OAI-PMH (/server/oai/request ; /oai/request avant la version 7).",
            "Have DSpace's /server/api address opened, or its OAI-PMH server (/server/oai/request; /oai/request before version 7).",
        ],
        rights: OAI_RIGHTS,
    },
    // Closed, or opened by the vendor.
    Software {
        id: "museumplus",
        name: "MuseumPlus",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["emuseumplus", "zetcom", "museumplus"],
        inside: &["/eMP"],
        advice: LIDO,
        rights: [
            "un compte en lecture seule sur les services web de MuseumPlus, limité aux fiches publiées, ou un export LIDO régulier de ces fiches",
            "a read-only account on MuseumPlus's web services, limited to the published records, or a regular LIDO export of them",
        ],
    },
    Software {
        id: "emuseum",
        name: "TMS / eMuseum",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &[".emuseum.com", "emuseumcore", "emuseum/grid", "– emuseum<"],
        inside: &["/objects", "/collections", "/people", "/search"],
        advice: [
            "Dans eMuseum, l'administrateur peut activer la sortie JSON des œuvres publiées. Sinon, demandez un export LIDO depuis TMS.",
            "In eMuseum, the administrator can enable the JSON output of the published objects. Otherwise, ask for a LIDO export from TMS.",
        ],
        rights: [
            "l'activation de la sortie JSON d'eMuseum pour les œuvres publiées, ou un export LIDO régulier depuis TMS",
            "eMuseum's JSON output to be enabled for the published objects, or a regular LIDO export from TMS",
        ],
    },
    Software {
        id: "emu",
        name: "EMu (Axiell)",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["emuweb"],
        inside: &[],
        advice: [
            "EMu ouvre un serveur OAI-PMH avec ses services web IMu : demandez son installation à Axiell ou à votre service informatique, puis donnez son adresse à Silene.",
            "EMu opens an OAI-PMH server with its IMu web services: ask Axiell or your IT service to install it, then give Silene its address.",
        ],
        rights: OAI_RIGHTS,
    },
    Software {
        id: "axiell",
        name: "Axiell Collections / Adlib",
        domain: None,
        way: Way::Closed,
        marks: &[
            "/ais6/",
            "/ais5/",
            "adlibhosting.com",
            "axiellcollections.cloud",
            "wwwopac.ashx",
            "axiell",
        ],
        inside: &["/ais6", "/ais5", "/webapi", "/results", "/search"],
        advice: [
            "Demandez à Axiell l'adresse du serveur OAI-PMH (oai.ashx) ou de l'API publique (wwwopac.ashx) de votre catalogue.",
            "Ask Axiell for the address of your catalogue's OAI-PMH server (oai.ashx) or public API (wwwopac.ashx).",
        ],
        rights: [
            "l'adresse et l'accès en lecture au serveur OAI-PMH (oai.ashx) ou à l'API (wwwopac.ashx), limités aux notices publiées",
            "the address of, and read access to, the OAI-PMH server (oai.ashx) or the API (wwwopac.ashx), limited to published records",
        ],
    },
    Software {
        id: "micromusee",
        name: "Micromusée",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["micromusee", "micromusée", "mobydoc"],
        inside: &[],
        advice: JOCONDE,
        rights: JOCONDE_RIGHTS,
    },
    Software {
        id: "webmuseo",
        name: "Webmuseo",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["aw-thirds.js", "webmuseo", "opacweb"],
        inside: &["/fr/", "/en/"],
        advice: JOCONDE,
        rights: JOCONDE_RIGHTS,
    },
    Software {
        id: "flora",
        name: "Flora musées",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["/flora/ark:"],
        inside: &[],
        advice: [
            "Flora sait ouvrir un serveur OAI-PMH : demandez à l'éditeur de l'activer. En attendant, faites un export complet vers Joconde et donnez à Silene le dossier obtenu, images comprises.",
            "Flora can open an OAI-PMH server: ask the vendor to enable it. Meanwhile, make a full export to Joconde and give Silene the resulting folder, pictures included.",
        ],
        rights: JOCONDE_RIGHTS,
    },
    Software {
        id: "skinsoft",
        name: "S-Museum (SKINsoft)",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["skin-web.org", "skinsoft", "skin_web-stimulus"],
        inside: &["/fr", "/en"],
        advice: JOCONDE,
        rights: JOCONDE_RIGHTS,
    },
    Software {
        id: "actimuseo",
        name: "Actimuseo",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["actimuseo"],
        inside: &[],
        advice: JOCONDE,
        rights: JOCONDE_RIGHTS,
    },
    Software {
        id: "supremia",
        name: "Supremia (AIDEL)",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["supremia", "plugins-aidel", "autocomplete.aidel"],
        inside: &[],
        advice: JOCONDE,
        rights: JOCONDE_RIGHTS,
    },
    Software {
        id: "modus_museum",
        name: "Modus Museum (AVENVEO)",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["modus museum", "avenveo"],
        inside: &[],
        advice: JOCONDE,
        rights: JOCONDE_RIGHTS,
    },
    Software {
        id: "navigart",
        name: "Navigart",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["navigart"],
        inside: &[],
        advice: LIDO,
        rights: LIDO_RIGHTS,
    },
    Software {
        id: "gcoll",
        name: "GColl (Videomuseum)",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &["videomuseum.fr"],
        inside: &[],
        advice: LIDO,
        rights: LIDO_RIGHTS,
    },
    Software {
        id: "armadillo",
        name: "Armadillo muse",
        domain: MUSEUM,
        way: Way::Closed,
        marks: &[],
        inside: &[],
        advice: LIDO,
        rights: LIDO_RIGHTS,
    },
    Software {
        id: "syracuse",
        name: "Syracuse",
        domain: LIBRARY,
        way: Way::Closed,
        marks: &[".syracuse.cloud", "archimed", "syracuse"],
        inside: &["/Default", "/default"],
        advice: MARC,
        rights: MARC_RIGHTS,
    },
    Software {
        id: "decalog",
        name: "Decalog",
        domain: LIBRARY,
        way: Way::Closed,
        marks: &["decalog", "e-paprika"],
        inside: &[],
        advice: MARC,
        rights: MARC_RIGHTS,
    },
    Software {
        id: "orphee",
        name: "Orphée",
        domain: LIBRARY,
        way: Way::Closed,
        marks: &["c3rb", "orphee.net", "orpheeweb"],
        inside: &[],
        advice: MARC,
        rights: MARC_RIGHTS,
    },
    Software {
        id: "ligeo",
        name: "Ligeo",
        domain: ARCHIVE,
        way: Way::Closed,
        marks: &["ligeo"],
        inside: &[],
        advice: EAD,
        rights: EAD_RIGHTS,
    },
    Software {
        id: "mnesys",
        name: "Mnesys",
        domain: ARCHIVE,
        way: Way::Closed,
        marks: &["mnesys", "naoned"],
        inside: &[],
        advice: EAD,
        rights: EAD_RIGHTS,
    },
    Software {
        id: "arkotheque",
        name: "Arkothèque",
        domain: ARCHIVE,
        way: Way::Closed,
        marks: &["arkotheque", "arkothèque"],
        inside: &["/arkotheque"],
        advice: EAD,
        rights: EAD_RIGHTS,
    },
    Software {
        id: "ajaris",
        name: "Ajaris",
        domain: PHOTO,
        way: Way::Closed,
        marks: &["ajaris", "orkis"],
        inside: &[],
        advice: VENDOR,
        rights: [
            "un accès en lecture à l'API d'Ajaris, limité aux documents publiés, ou un export régulier de leurs fiches et des liens de leurs images",
            "read access to the Ajaris API, limited to published documents, or a regular export of their records and image links",
        ],
    },
    Software {
        id: "keepeek",
        name: "Keepeek",
        domain: PHOTO,
        way: Way::Closed,
        marks: &["keepeek"],
        inside: &[],
        advice: VENDOR,
        rights: [
            "un compte d'API en lecture seule, limité aux médias publiés, ou un export régulier de leurs fiches et des liens de leurs images",
            "a read-only API account, limited to published media, or a regular export of their records and image links",
        ],
    },
    Software {
        id: "contentdm",
        name: "CONTENTdm",
        domain: None,
        way: Way::Closed,
        marks: &["contentdm"],
        inside: &["/digital", "/cdm"],
        advice: [
            "Dans l'administration de CONTENTdm, activez le serveur OAI-PMH (/oai/oai.php) pour les collections publiques.",
            "In CONTENTdm's administration, enable the OAI-PMH server (/oai/oai.php) for the public collections.",
        ],
        rights: OAI_RIGHTS,
    },
    Software {
        id: "primo",
        name: "Primo / Alma",
        domain: LIBRARY,
        way: Way::Closed,
        marks: &[
            "primoexploreroot",
            "exlibrisgroup.com",
            "/primo-explore/",
            "/primo_library/",
        ],
        inside: &["/discovery", "/nde", "/primo-explore", "/primo_library"],
        advice: [
            "Dans Alma, créez un profil d'intégration SRU ou OAI-PMH ouvert à l'adresse de Silene, et donnez-en l'adresse (…/view/sru/INSTITUTION).",
            "In Alma, create an SRU or OAI-PMH integration profile open to Silene's address, and give its address (…/view/sru/INSTITUTION).",
        ],
        rights: [
            "un profil d'intégration SRU ou OAI-PMH en lecture dans Alma, limité aux notices visibles dans Primo",
            "a read-only SRU or OAI-PMH integration profile in Alma, limited to the records shown in Primo",
        ],
    },
    Software {
        id: "aspen",
        name: "Aspen Discovery",
        domain: LIBRARY,
        way: Way::Closed,
        marks: &["aspen_session", "aspen discovery"],
        inside: &["/search", "/union"],
        advice: [
            "Aspen montre le catalogue d'un autre logiciel (Koha, Polaris, Sierra…). Donnez à Silene l'adresse OAI-PMH de celui-là.",
            "Aspen shows the catalogue of another software (Koha, Polaris, Sierra…). Give Silene the OAI-PMH address of that one.",
        ],
        rights: OAI_RIGHTS,
    },
    index("elasticsearch", "Elasticsearch", Kind::Elasticsearch),
    index("opensearch", "OpenSearch", Kind::Opensearch),
    index("solr", "Solr", Kind::Solr),
    Software {
        id: "winbiap",
        name: "WinBIAP",
        domain: LIBRARY,
        way: Way::Closed,
        marks: &["winbiap"],
        inside: &[],
        advice: MARC,
        rights: MARC_RIGHTS,
    },
];

pub fn by_id(id: &str) -> Option<&'static Software> {
    ALL.iter().find(|s| s.id == id)
}

pub fn of_kind(kind: Kind) -> Option<&'static Software> {
    ALL.iter().find(|s| s.kind() == Some(kind))
}

/// The software `seen` shows: an address, cookies and a page, in lower case.
/// With the mark that told.
pub fn recognise(seen: &str) -> Option<(&'static Software, &'static str)> {
    ALL.iter()
        .find_map(|s| Some((s, *s.marks.iter().find(|m| seen.contains(**m))?)))
}

/// A letter to the vendor or the IT service, asking for what Silene needs to
/// read a software and nothing more. The person completes it.
pub fn access_request(id: &str, lang: Lang) -> Option<String> {
    let software = by_id(id)?;
    let (name, rights) = (software.name, software.rights[lang as usize]);
    Some(match lang {
        Lang::Fr => format!(
            "Objet : accès en lecture à notre catalogue {name}\n\n\
             Bonjour,\n\n\
             Nous mettons à disposition du public notre catalogue avec Silene, un logiciel libre qui en tient une copie de consultation. \
             Silene lit seulement : il n'écrit jamais dans {name}.\n\n\
             Nous vous demandons, pour {name} :\n\
             - {rights} ;\n\
             - aucun droit d'écriture, de suppression ou d'administration ;\n\
             - aucun accès aux données des lecteurs, des donateurs ou du personnel, ni aux notices non publiées, aux prix, aux valeurs d'assurance ou aux emplacements ;\n\
             - l'adresse à utiliser, en HTTPS ;\n\
             - si le site est protégé contre les robots, une exception pour l'adresse du serveur de Silene.\n\n\
             Silene espace ses demandes et ne relit ensuite que ce qui a changé. Dites-nous si une plage horaire vous convient mieux.\n\n\
             Si un compte ou une clé est nécessaire, merci de ne pas l'envoyer par courriel en clair.\n\n\
             Cordialement,\n"
        ),
        Lang::En => format!(
            "Subject: read access to our {name} catalogue\n\n\
             Hello,\n\n\
             We are opening our catalogue to the public with Silene, free software that keeps a copy for consultation. \
             Silene only reads: it never writes to {name}.\n\n\
             For {name}, we ask for:\n\
             - {rights};\n\
             - no right to write, delete or administer;\n\
             - no access to data about patrons, donors or staff, nor to unpublished records, prices, insurance values or storage locations;\n\
             - the address to use, over HTTPS;\n\
             - if the site is protected against robots, an exception for the address of Silene's server.\n\n\
             Silene spaces out its requests, and afterwards only reads what has changed. Tell us if some hours suit you better.\n\n\
             If an account or a key is needed, please do not send it in a plain e-mail.\n\n\
             Regards,\n"
        ),
    })
}

/// To the host or the IT service of a site that turns programs away.
pub fn wall_letter(software: Option<&Software>, lang: Lang) -> String {
    let name = software.map(|s| format!(" {}", s.name)).unwrap_or_default();
    match lang {
        Lang::Fr => format!(
            "Objet : laisser Silene lire notre catalogue{name}\n\n\
             Bonjour,\n\n\
             Nous mettons à disposition du public notre catalogue{name} avec Silene, un logiciel libre qui en tient une copie de consultation. \
             La protection de notre site contre les robots l'arrête, alors qu'il agit à notre demande.\n\n\
             Nous vous demandons de laisser passer, pour la lecture seulement, les demandes qui viennent de cette adresse :\n\
             - [adresse du serveur de Silene]\n\n\
             Il se présente sous le nom « Silene » et espace ses demandes. La protection reste en place pour tous les autres.\n\n\
             Cordialement,\n"
        ),
        Lang::En => format!(
            "Subject: let Silene read our{name} catalogue\n\n\
             Hello,\n\n\
             We are opening our{name} catalogue to the public with Silene, free software that keeps a copy for consultation. \
             Our site's protection against robots stops it, although it acts at our request.\n\n\
             Please let this address through, for reading only:\n\
             - [address of Silene's server]\n\n\
             It introduces itself as \"Silene\" and spaces out its requests. The protection stays in place for everyone else.\n\n\
             Regards,\n"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn the_table_is_sound() {
        let ids: BTreeSet<_> = ALL.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), ALL.len());
        for software in ALL {
            for mark in software.marks {
                assert_eq!(*mark, mark.to_lowercase(), "{}", software.id);
            }
            for lang in [Lang::Fr, Lang::En] {
                assert!(software.advice(lang).ends_with('.'), "{}", software.id);
                let letter = access_request(software.id, lang).unwrap();
                assert!(letter.contains(software.name) && !letter.contains("  "));
            }
            assert_ne!(software.advice[0], software.advice[1]);
            assert_ne!(software.rights[0], software.rights[1]);
        }
        assert!(access_request("unknown", Lang::Fr).is_none());
    }

    /// Nothing is called certified that is not tried, nor without a line in
    /// the public list.
    #[test]
    fn what_is_certified_is_tried() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let file = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
        let trials = file(".github/workflows/qualification.yml");
        let list = file("docs/certification.md");
        let table: Vec<&str> = list.lines().filter(|l| l.starts_with("| ")).collect();
        for (id, versions) in CERTIFIED {
            let software = by_id(id).unwrap();
            let name = format!("| {} |", software.name);
            let line = table.iter().find(|l| l.starts_with(&name));
            let line = line.unwrap_or_else(|| panic!("{name}"));
            assert_eq!(software.certified(), versions);
            assert_eq!(line.split('|').nth(2).unwrap().trim(), versions.join(", "));
            for version in versions {
                let names = |l: &str| l.split([' ', ',']).any(|w| w == *version);
                let tried = trials.lines().any(|l| l.contains(id) && names(l));
                assert!(tried, "{id} {version}");
            }
        }
    }

    #[test]
    fn two_museum_portals_are_not_confused() {
        let id = |page: &str| recognise(page).map(|(s, _)| s.id);
        assert_eq!(
            id("https://x.example/emp/emuseumplus?service"),
            Some("museumplus")
        );
        assert_eq!(id("https://x.emuseum.com/collections"), Some("emuseum"));
        // As the public catalogues of three museums of France show them.
        let flora = "<img src=\"https://x.example/flora/ark:/56776/004119364/doc/276970\"";
        assert_eq!(id(flora), Some("flora"));
        let skinsoft = "<img src=\"/bundles/skinsoftskinweb/sw-icons/lock.svg\"";
        assert_eq!(id(skinsoft), Some("skinsoft"));
        let aidel = "<script src=\"/browse.php?frameworks/jquery/plugins-aidel/select2.min.js\"";
        assert_eq!(id(aidel), Some("supremia"));
        assert_eq!(id("<html>a site about nothing, and its flora"), None);
    }
}
