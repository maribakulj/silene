//! What can go wrong with a source, as codes: the texts are in [`Code::text`],
//! in French and in English, and say what the person can do.

use std::fmt;

/// The languages of the operator's screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Fr,
    En,
}

macro_rules! codes {
    ($($variant:ident, $name:literal, $fr:literal, $en:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Code { $($variant),* }

        impl Code {
            pub const ALL: &'static [Code] = &[$(Code::$variant),*];

            /// The stable name, for logs, configuration and tests.
            pub fn name(self) -> &'static str {
                match self { $(Code::$variant => $name),* }
            }

            pub fn text(self, lang: Lang) -> &'static str {
                match (self, lang) {
                    $((Code::$variant, Lang::Fr) => $fr, (Code::$variant, Lang::En) => $en),*
                }
            }
        }
    };
}

codes! {
    InvalidAddress, "invalid_address",
        "Ce n’est pas une adresse web. Copiez celle de votre catalogue depuis le navigateur.",
        "This is not a web address. Copy your catalogue’s from the browser.";
    SecretInAddress, "secret_in_address",
        "L’adresse contient un mot de passe. Retirez-le : il se saisit à part et reste protégé.",
        "The address holds a password. Remove it: it is entered separately and kept safe.";
    ForbiddenAddress, "forbidden_address",
        "Cette adresse est réservée au fonctionnement des réseaux. Silene ne s’y connecte jamais.",
        "This address is reserved for the working of networks. Silene never connects to it.";
    InternalAddress, "internal_address",
        "Cette adresse mène à une machine du réseau interne. Confirmez que c’est bien votre serveur.",
        "This address leads to a machine of the internal network. Confirm that it is your server.";
    NameNotFound, "name_not_found",
        "Aucun site ne porte ce nom. Vérifiez l’adresse, ou la connexion à Internet.",
        "No site has this name. Check the address, or the Internet connection.";
    Unreachable, "unreachable",
        "Le site ne répond pas. Il est peut-être arrêté, ou un pare-feu bloque Silene.",
        "The site does not answer. It may be down, or a firewall may block Silene.";
    Timeout, "timeout",
        "Le site met trop de temps à répondre. Réessayez plus tard.",
        "The site takes too long to answer. Try again later.";
    TlsInvalid, "tls_invalid",
        "Le certificat de sécurité du site n’est pas valable. Demandez à l’informatique de le corriger, ou d’indiquer à Silene l’autorité interne qui l’a signé.",
        "The site’s security certificate is not valid. Ask your IT service to fix it, or to tell Silene which internal authority signed it.";
    InsecureCredentials, "insecure_credentials",
        "Un mot de passe ne peut pas partir vers une adresse non protégée : n’importe qui pourrait le lire en chemin.",
        "A password cannot be sent to an unprotected address: anyone could read it on the way.";
    MissingSecret, "missing_secret",
        "Le mot de passe ou la clé de cette source n’est pas enregistré.",
        "The password or key of this source is not stored.";
    AccessDenied, "access_denied",
        "Le logiciel demande un compte, ou refuse celui-ci. Demandez un accès en lecture seule.",
        "The software asks for an account, or refuses this one. Ask for read-only access.";
    BotProtection, "bot_protection",
        "Votre site refuse les programmes. Depuis le réseau de l’établissement, la lecture peut marcher ; sinon, demandez à votre hébergeur de laisser passer l’adresse de Silene.",
        "Your site turns programs away. From the institution’s own network it may work; otherwise ask your host to let Silene’s address through.";
    NotFound, "not_found",
        "Il n’y a rien à cette adresse.",
        "There is nothing at this address.";
    Moved, "moved",
        "Ce catalogue semble avoir changé d’adresse. Vérifiez que le nouveau site est bien le vôtre, puis donnez son adresse.",
        "This catalogue seems to have moved. Check that the new site is yours, then give its address.";
    RateLimited, "rate_limited",
        "Le site demande de ralentir. Silene réessaiera plus tard.",
        "The site asks to slow down. Silene will try again later.";
    ServerError, "server_error",
        "Le site a rencontré une erreur de son côté. Réessayez plus tard, puis prévenez son informatique.",
        "The site met an error on its side. Try again later, then tell its IT service.";
    TooLarge, "too_large",
        "Le fichier ou la réponse dépasse la taille permise. Silene s’est arrêté.",
        "The file or the answer is larger than allowed. Silene stopped.";
    NotUnderstood, "not_understood",
        "Le site a répondu, mais pas dans la forme attendue.",
        "The site answered, but not in the expected form.";
    ProtocolError, "protocol_error",
        "Le logiciel a refusé la demande de Silene.",
        "The software refused Silene’s request.";
    EndlessPaging, "endless_paging",
        "Le logiciel renvoie sans fin les mêmes pages. Rien n’a été changé. Prévenez son éditeur.",
        "The software keeps sending the same pages. Nothing was changed. Tell its vendor.";
    LimitReached, "limit_reached",
        "La lecture a dépassé la durée ou le nombre de pages permis. Rien n’a été retiré.",
        "The reading went past the time or number of pages allowed. Nothing was withdrawn.";
    Incomplete, "incomplete",
        "Le logiciel n’a pas donné toutes les notices qu’il annonçait. Rien n’a été retiré.",
        "The software did not give all the records it announced. Nothing was withdrawn.";
    UnsafeVersion, "unsafe_version",
        "Cette version du logiciel laisse sortir des notices que le catalogue cache. Mettez-le à jour avant de publier.",
        "This version of the software lets out records the catalogue hides. Update it before publishing.";
    PrivateServed, "private_served",
        "Le logiciel a envoyé une notice qui n’est pas publique. Silene s’est arrêté sans rien publier de cette lecture.",
        "The software sent a record that is not public. Silene stopped and published nothing of this reading.";
    NothingFound, "nothing_found",
        "Le site répond, mais Silene n’y trouve aucune interface qu’il sait lire. Un export du logiciel fera l’affaire.",
        "The site answers, but Silene finds no interface it can read there. An export from the software will do.";
    ClosedSoftware, "closed_software",
        "Ce logiciel ne s’ouvre qu’avec un accès accordé par l’éditeur ou l’informatique. Silene peut rédiger la demande.",
        "This software only opens with access granted by the vendor or the IT service. Silene can write the request.";
    InterfaceClosed, "interface_closed",
        "Le logiciel est reconnu, mais son interface pour les programmes est fermée. Son administrateur peut l’ouvrir.",
        "The software is recognised, but its interface for programs is closed. Its administrator can open it.";
    FileMissing, "file_missing",
        "Ce fichier ou ce dossier n’existe plus, ou Silene n’a pas le droit de le lire.",
        "This file or folder no longer exists, or Silene may not read it.";
    FileChanging, "file_changing",
        "Un fichier est en cours d’écriture. Silene attendra qu’il soit complet.",
        "A file is being written. Silene will wait until it is complete.";
    OutsideFolder, "outside_folder",
        "Ce fichier mène hors du dossier choisi. Silene ne le lit pas.",
        "This file leads outside the chosen folder. Silene does not read it.";
    FolderNotNamed, "folder_not_named",
        "Silene ne lit ici que les dossiers nommés par la personne qui s’occupe du serveur.",
        "Here Silene only reads the folders named by the person who looks after the server.";
    UnknownFormat, "unknown_format",
        "Silene ne reconnaît pas la forme de ce fichier.",
        "Silene does not recognise the form of this file.";
    NoKnownFormat, "no_known_format",
        "Le logiciel ne propose aucun format que Silene sait lire (LIDO, MARC, EAD, MODS, Dublin Core).",
        "The software offers no format Silene can read (LIDO, MARC, EAD, MODS, Dublin Core).";
    QueryNeeded, "query_needed",
        "Ce catalogue ne sait pas donner toutes ses notices d’un coup. Indiquez la recherche qui trouve celles à publier.",
        "This catalogue cannot give all its records at once. Give the search that finds those to publish.";
    ChooseCollection, "choose_collection",
        "Il y a plusieurs ensembles à cette adresse. Choisissez celui de votre catalogue.",
        "There are several sets at this address. Choose your catalogue’s.";
    MappingNeeded, "mapping_needed",
        "Dites d’abord à quoi correspondent les champs de cette source.",
        "First say what the fields of this source mean.";
    NotSearchable, "not_searchable",
        "Ce moteur de recherche ne peut pas laisser de côté lui-même les fiches non publiques. Choisissez plutôt d’en faire une copie dans Silene.",
        "This search engine cannot leave the non-public records out by itself. Choose instead to make a copy of it in Silene.";
    NotOffered, "not_offered",
        "Ce catalogue, interrogé en direct, ne permet pas cette recherche.",
        "This catalogue, asked directly, does not allow this search.";
    BadConfiguration, "bad_configuration",
        "Un réglage de cette source est incomplet ou contradictoire.",
        "A setting of this source is incomplete or contradictory.";
    Store, "store",
        "Silene n’a pas pu écrire sa copie locale.",
        "Silene could not write its local copy.";
    NoSpace, "no_space",
        "Il ne reste presque plus de place sur cet ordinateur. Rien n’a été changé. Libérez de la place : Silene reprendra seul.",
        "There is almost no room left on this computer. Nothing was changed. Free some room: Silene will go on by itself.";
    Shrunk, "shrunk",
        "Cette lecture ferait disparaître une grande part de ce qui est publié. Elle attend votre accord.",
        "This reading would remove much of what is published. It waits for your word.";
    NewColumn, "new_column",
        "Une colonne nouvelle dit peut-être qui peut voir une notice. Rien n’est publié avant votre réponse.",
        "A new column may say who can see a record. Nothing is published before you answer.";
    ColumnGone, "column_gone",
        "La colonne qui disait qui peut voir une notice a disparu, ou elle est vide. Rien n’a été changé.",
        "The column that said who can see a record is gone, or empty. Nothing was changed.";
    HiddenLost, "hidden_lost",
        "Des notices que vous avez cachées ne sont plus sous leur numéro. Rien n’est publié avant votre réponse.",
        "Records you have hidden are no longer under their number. Nothing is published before you answer.";
    Busy, "busy",
        "Une lecture de cette source est déjà en cours.",
        "A reading of this source is already running.";
    Cancelled, "cancelled",
        "La lecture a été arrêtée.",
        "The reading was stopped.";
}

/// A failure, with a technical detail for the expert mode. The detail names a
/// host, a path or a status; never a query string, a secret or a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct Failure {
    pub code: Code,
    pub detail: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code.name())?;
        if !self.detail.is_empty() {
            write!(f, ": {}", self.detail)?;
        }
        Ok(())
    }
}

impl Failure {
    pub fn new(code: Code, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    /// Whether trying again later, unchanged, may succeed.
    pub fn is_passing(&self) -> bool {
        matches!(
            self.code,
            Code::Unreachable
                | Code::Timeout
                | Code::NameNotFound
                | Code::RateLimited
                | Code::ServerError
                | Code::Busy
                | Code::FileChanging
                | Code::Cancelled
                | Code::Incomplete
        )
    }
}

impl From<Code> for Failure {
    fn from(code: Code) -> Self {
        Self::new(code, "")
    }
}

impl From<silene_formats::ReadError> for Failure {
    fn from(error: silene_formats::ReadError) -> Self {
        use silene_formats::ReadError;
        match error {
            ReadError::TooLarge(what) => Self::new(Code::TooLarge, what),
            other => Self::new(Code::NotUnderstood, other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_has_its_own_name_and_two_texts() {
        let names: std::collections::BTreeSet<_> = Code::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(names.len(), Code::ALL.len());
        for code in Code::ALL {
            assert_ne!(code.text(Lang::Fr), code.text(Lang::En));
            assert!(code.text(Lang::Fr).ends_with('.') && code.text(Lang::En).ends_with('.'));
        }
    }
}
