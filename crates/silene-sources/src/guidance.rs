//! What a person does in the software they have, screen by screen, so that
//! Silene can read it.
//!
//! The words are those of the software's own screens, checked in its
//! documentation or its translation files: each list says where. A software
//! without such a source here has no steps, only a letter.

use crate::detect::{Detection, State};
use crate::failure::{Code, Lang};
use crate::software::{Software, access_request, wall_letter};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub text: &'static str,
    /// The official page it was checked in.
    pub source: &'static str,
}

/// Two ways to a readable catalogue, and what to write if neither is open to
/// the person.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Guidance {
    /// Switching on what Silene reads by itself.
    pub open: Vec<Step>,
    /// Producing a file for a folder Silene watches.
    pub export: Vec<Step>,
    /// A letter to the vendor, the host or the IT service.
    pub ask: Option<String>,
}

/// `state`, when an address was looked at: a site that turns programs away
/// needs another letter, and no setting of the software changes it.
pub fn guidance(software: Option<&Software>, state: Option<State>, lang: Lang) -> Guidance {
    if state == Some(State::Nothing(Code::BotProtection)) {
        return Guidance {
            ask: Some(wall_letter(software, lang)),
            ..Guidance::default()
        };
    }
    let Some(software) = software else {
        return Guidance::default();
    };
    let of = |lists: &[List]| {
        let list = lists.iter().find(|l| l.id == software.id);
        list.map(|l| l.steps(lang)).unwrap_or_default()
    };
    Guidance {
        open: of(OPEN),
        export: of(EXPORT),
        ask: access_request(software.id, lang),
    }
}

impl Detection {
    pub fn guidance(&self, lang: Lang) -> Guidance {
        guidance(self.software, Some(self.state), lang)
    }
}

struct List {
    id: &'static str,
    source: &'static str,
    /// In French, in English.
    steps: &'static [[&'static str; 2]],
}

impl List {
    fn steps(&self, lang: Lang) -> Vec<Step> {
        let step = |texts: &[&'static str; 2]| Step {
            text: texts[lang as usize],
            source: self.source,
        };
        self.steps.iter().map(step).collect()
    }
}

const OPEN: &[List] = &[
    List {
        id: "koha",
        source: "https://koha-community.org/manual/25.11/en/html/webservicespreferences.html",
        steps: &[
            [
                "Ouvrez Plus > Administration > Préférences système, onglet « Services Web ».",
                "Open More > Administration > System preferences, \"Web services\" tab.",
            ],
            [
                "Mettez la préférence « OAI-PMH » sur « Activer ».",
                "Set the \"OAI-PMH\" preference to \"Enable\".",
            ],
            [
                "Laissez « OAI-PMH:ConfFile » vide : Koha propose alors lui-même le format marcxml, que Silene lit.",
                "Leave \"OAI-PMH:ConfFile\" empty: Koha then offers the marcxml format itself, which Silene reads.",
            ],
            [
                "Enregistrez, puis redonnez à Silene l'adresse du catalogue public.",
                "Save, then give Silene the public catalogue's address again.",
            ],
        ],
    },
    List {
        id: "pmb",
        source: "https://forge.sigb.net/projects/pmb/files",
        steps: &[
            [
                "Ouvrez Administration > Connecteurs > « Sets pour les connecteurs sortants » et choisissez « Ajouter un set », de type « Recherche multi-critères de notices ».",
                "Open Administration > Connectors > \"Sets for the outcoming connectors\" and choose \"Add a set\", of the multi-criteria record search type.",
            ],
            [
                "Dans Catalogue, faites une recherche « Multi-critères » sur le statut de notice, avec les seuls statuts visibles à l'OPAC.",
                "In Cataloguing, run a multi-criteria search on the record status, with only the statuses visible in the OPAC.",
            ],
            [
                "Sur le résultat, choisissez « Associer à un set pour connecteur externe », puis votre set.",
                "On the result, choose \"Copy to a set for the outcoming connectors\", then your set.",
            ],
            [
                "Ouvrez Administration > Connecteurs > « Connecteurs sortants » et, pour le connecteur OAI, « Ajouter une source » qui contient ce set, sans les exemplaires.",
                "Open Administration > Connectors > \"Outcoming connectors\" and, for the OAI connector, add a source that contains this set, without the items.",
            ],
            [
                "Donnez à Silene l'adresse de cette source : celle de PMB, suivie de ws/connector_out.php?source_id= et du numéro de la source.",
                "Give Silene the address of this source: PMB's, followed by ws/connector_out.php?source_id= and the source's number.",
            ],
        ],
    },
    List {
        id: "atom",
        source: "https://www.accesstomemory.org/en/docs/2.10/user-manual/import-export/oai-pmh/",
        steps: &[
            [
                "Connecté comme administrateur, ouvrez Administration > Extensions.",
                "Logged in as an administrator, open Admin > Plugins.",
            ],
            [
                "Cochez « arOaiPlugin », puis « Sauvegarder ».",
                "Tick \"arOaiPlugin\", then \"Save\".",
            ],
            [
                "Dans les paramètres, page « Entrepôt OAI », laissez « no » à la question sur la clé d'API.",
                "In Admin > Settings > OAI repository, leave \"Require API key authentication\" on \"no\".",
            ],
            [
                "Si rien ne change, l'informatique doit redémarrer le serveur web et vider le cache d'AtoM.",
                "If nothing changes, your IT service must restart the web server and clear AtoM's cache.",
            ],
        ],
    },
    List {
        id: "archivesspace",
        source: "https://docs.archivesspace.org/architecture/oai-pmh/",
        steps: &[
            [
                "Dans l'interface du personnel, menu système, ouvrez « Gérer les paramètres OAI-PMH ».",
                "In the staff interface, System menu, open \"Manage OAI-PMH Settings\".",
            ],
            [
                "Dans les paramètres OAI de votre service d'archives, vérifiez que « Récolte de l'OAI désactivée ? » n'est pas coché.",
                "In your repository's OAI settings, check that \"OAI Harvesting Disabled?\" is not ticked.",
            ],
            [
                "Demandez à l'informatique d'ouvrir ce service sur le site public : il répond au port 8082 du serveur, à l'adresse /oai. Les notices non publiées n'y sont pas.",
                "Ask your IT service to open it on the public site: it answers on the server's port 8082, at /oai. Unpublished records are not in it.",
            ],
        ],
    },
    List {
        id: "collectiveaccess",
        source: "https://github.com/collectiveaccess/providence/blob/2.0.9/app/conf/user_actions.conf",
        steps: &[
            [
                "Dans Providence, ouvrez Gérer > Contrôle d'accès > Rôles, puis « Nouveau rôle ».",
                "In Providence, open Manage > Access control > Access roles, then \"New role\".",
            ],
            [
                "Ne donnez à ce rôle que « Use GraphQL services » et la recherche des objets et des collections, sans aucun droit de modifier.",
                "Give this role only \"Use GraphQL services\" and the search of objects and collections, with no right to change anything.",
            ],
            [
                "Dans Gérer > Contrôle d'accès > Utilisateurs, créez un « Nouvel utilisateur » qui n'a que ce rôle.",
                "In Manage > Access control > User logins, create a \"New user\" that only has this role.",
            ],
            [
                "Donnez à Silene l'adresse de Providence, le nom et le mot de passe de cet utilisateur.",
                "Give Silene Providence's address, and this user's name and password.",
            ],
        ],
    },
    List {
        id: "resourcespace",
        source: "https://www.resourcespace.com/knowledge-base/api/",
        steps: &[
            [
                "Dans la gestion des utilisateurs, créez un utilisateur dans un groupe qui ne voit que les ressources à diffuser et ne peut rien modifier.",
                "In Admin > Users, create a user in a group that only sees the resources to share and cannot change anything.",
            ],
            [
                "Ouvrez la fiche de cet utilisateur et copiez sa « Clé API privée ».",
                "Open this user's page and copy its \"Private API key\".",
            ],
            [
                "Donnez à Silene le nom de l'utilisateur et cette clé.",
                "Give Silene the user's name and this key.",
            ],
        ],
    },
    List {
        id: "omeka_classic",
        source: "https://omeka.org/classic/docs/Admin/Settings/API_Settings/",
        steps: &[
            [
                "Avec un compte « Super », ouvrez Paramètres, en haut du tableau de bord, puis l'onglet « API ».",
                "With a \"Super\" account, open Settings, at the top of the dashboard, then the \"API\" tab.",
            ],
            [
                "Cochez « Activer l'API », puis « Sauvegarder les changements ».",
                "Tick \"Enable API\", then \"Save Changes\".",
            ],
        ],
    },
    List {
        id: "dspace",
        source: "https://github.com/DSpace/DSpace/blob/dspace-9.1/dspace/config/modules/oai.cfg",
        steps: &[
            [
                "Demandez à l'informatique de vérifier, dans config/modules/oai.cfg, la ligne « oai.enabled = true ».",
                "Ask your IT service to check, in config/modules/oai.cfg, the line \"oai.enabled = true\".",
            ],
            [
                "Après un changement, Tomcat doit être redémarré.",
                "After a change, Tomcat must be restarted.",
            ],
            [
                "Donnez à Silene l'adresse du serveur de DSpace, suivie de /oai/request.",
                "Give Silene the address of DSpace's server, followed by /oai/request.",
            ],
        ],
    },
    List {
        id: "museum_digital",
        source: "https://blog.museum-digital.org/2025/11/24/making-interoperability-easy/",
        steps: &[[
            "Il n'y a rien à activer : donnez à Silene l'adresse de votre portail museum-digital suivie de /oai. Seuls les objets publiés y sont.",
            "There is nothing to switch on: give Silene your museum-digital portal's address followed by /oai. Only published objects are in it.",
        ]],
    },
    List {
        id: "contentdm",
        source: "https://help.oclc.org/Metadata_Services/CONTENTdm/CONTENTdm_Administration/Server_Administration/020Harvesting",
        steps: &[
            [
                "Dans CONTENTdm Administration, ouvrez l'onglet « Server », puis « Harvesting ».",
                "In CONTENTdm Administration, open the \"Server\" tab, then \"Harvesting\".",
            ],
            [
                "Sur la ligne « OAI », choisissez « edit », puis « Yes » dans la liste, et enregistrez.",
                "On the \"OAI\" line, choose \"edit\", then \"Yes\" in the list, and save.",
            ],
            [
                "Laissez « Collections » vide : toutes les collections publiées et sans restriction sont alors proposées.",
                "Leave \"Collections\" empty: all published, unrestricted collections are then offered.",
            ],
            [
                "Donnez à Silene l'adresse du site suivie de /oai/oai.php.",
                "Give Silene the site's address followed by /oai/oai.php.",
            ],
        ],
    },
    List {
        id: "primo",
        source: "https://knowledge.ag-software.clarivate.com/alma/en-us/Product_Documentation/Integrations_with_External_Systems/Setting_Up_OAI_Integration.html",
        steps: &[
            [
                "Dans Alma, ouvrez Configuration > General > External Systems > Integration Profiles, puis « Add Integration Profile ».",
                "In Alma, open Configuration > General > External Systems > Integration Profiles, then \"Add Integration Profile\".",
            ],
            [
                "Choisissez le type « OAI Repository Definition », puis « Active », et enregistrez. Un seul profil de ce type est possible : modifiez celui qui existe.",
                "Choose the type \"OAI Repository Definition\", then \"Active\", and save. Only one profile of this type is possible: edit the one that exists.",
            ],
            [
                "Créez ensuite un profil de publication OAI pour les seules notices visibles du public.",
                "Then set up an OAI publishing profile for only the records the public can see.",
            ],
            [
                "Donnez à Silene l'adresse affichée dans « Repository Base URL ».",
                "Give Silene the address shown in \"Repository Base URL\".",
            ],
        ],
    },
];

const EXPORT: &[List] = &[
    List {
        id: "koha",
        source: "https://koha-community.org/manual/25.11/en/html/cataloging.html",
        steps: &[
            [
                "Ouvrez Plus > Catalogage, puis l'export des données du catalogue, onglet des notices bibliographiques.",
                "Open More > Cataloging > Export > Export catalog data, \"Export bibliographic records\" tab.",
            ],
            [
                "Désélectionnez les sites si vous voulez aussi les notices sans exemplaire.",
                "Clear the selected libraries if you also want the records without items.",
            ],
            [
                "Choisissez le format MARCXML, exportez, et déposez le fichier dans le dossier que Silene surveille.",
                "Choose the MARCXML file format, click \"Export bibliographic records\", and put the file in the folder Silene watches.",
            ],
        ],
    },
    List {
        id: "atom",
        source: "https://www.accesstomemory.org/en/docs/2.10/user-manual/import-export/export-xml/",
        steps: &[
            [
                "Ajoutez au presse-papier les fonds à diffuser, puis ouvrez Presse-papier > « Aller au presse-papier ».",
                "Add the fonds to share to the clipboard, then open Clipboard > \"Go to clipboard\".",
            ],
            [
                "Choisissez « Exporter », le format XML et « Inclure les descendants ».",
                "Choose \"Export\", the XML format and \"Include descendants\".",
            ],
            [
                "Ne cochez pas « Inclure les ébauches d'enregistrements ».",
                "Do not tick \"Include draft records\".",
            ],
            [
                "Quand le fichier est prêt, décompressez-le dans le dossier que Silene surveille.",
                "When the file is ready, unzip it into the folder Silene watches.",
            ],
        ],
    },
    List {
        id: "archivesspace",
        source: "https://github.com/archivesspace/archivesspace/blob/v4.1.1/frontend/config/locales/en.yml",
        steps: &[
            [
                "Ouvrez une ressource, puis Exporter > « Télécharger EAD », sans « Inclure non publié ».",
                "Open a resource, then Export > \"Download EAD\", without \"Include unpublished\".",
            ],
            [
                "Déposez le fichier de chaque ressource dans le dossier que Silene surveille.",
                "Put each resource's file in the folder Silene watches.",
            ],
        ],
    },
    List {
        id: "resourcespace",
        source: "https://www.resourcespace.com/knowledge-base/user/csv-export",
        steps: &[
            [
                "Affichez les ressources à diffuser, par une recherche ou une collection.",
                "Show the resources to share, with a search or a collection.",
            ],
            [
                "Dans le menu des actions, choisissez « Export CSV - métadonnées ».",
                "In the Actions menu, choose \"CSV Export - metadata\".",
            ],
            [
                "Déposez le fichier dans le dossier que Silene surveille : il vous demandera ce que veut dire chaque colonne.",
                "Put the file in the folder Silene watches: it will ask you what each column means.",
            ],
        ],
    },
    List {
        id: "dspace",
        source: "https://github.com/DSpace/dspace-angular/blob/dspace-9.1/src/assets/i18n/en.json5",
        steps: &[
            [
                "Connecté comme administrateur, ouvrez Exporter > Métadonnées et choisissez la communauté ou la collection à diffuser.",
                "Logged in as an administrator, open Export > Metadata and choose the community or collection to share.",
            ],
            [
                "Dans « Processus », téléchargez le fichier CSV produit et déposez-le dans le dossier que Silene surveille.",
                "In \"Processes\", download the CSV file it made and put it in the folder Silene watches.",
            ],
        ],
    },
    List {
        id: "axiell",
        source: "https://help.collections.axiell.com/en/Topics/Export.htm",
        steps: &[
            [
                "Dans Axiell Collections, cochez les notices publiables dans la liste des résultats (« Result set View »).",
                "In Axiell Collections, tick the records you may publish in the Result set View.",
            ],
            [
                "Dans la barre de cette vue, choisissez « Export », laissez « Marked », et prenez « Csv » dans la liste « Format ».",
                "In this view's toolbar, choose \"Export\", leave \"Marked\", and take \"Csv\" in the \"Format\" list.",
            ],
            [
                "Ajoutez les seuls champs à montrer au public avec « Add », puis « OK ».",
                "Add only the fields the public may see with \"Add\", then \"OK\".",
            ],
            [
                "Déposez le fichier dans le dossier que Silene surveille : il vous demandera ce que veut dire chaque colonne.",
                "Put the file in the folder Silene watches: it will ask you what each column means.",
            ],
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::software::{ALL, by_id};

    #[test]
    fn every_list_belongs_to_a_software_and_says_where_it_was_checked() {
        for lists in [OPEN, EXPORT] {
            for (n, list) in lists.iter().enumerate() {
                assert!(by_id(list.id).is_some(), "{}", list.id);
                assert!(list.source.starts_with("https://"));
                assert!(!lists[..n].iter().any(|l| l.id == list.id), "{}", list.id);
                assert!(list.steps.iter().flatten().all(|s| s.ends_with('.')));
            }
        }
    }

    #[test]
    fn every_software_has_at_least_its_letter() {
        for software in ALL {
            for lang in [Lang::Fr, Lang::En] {
                let told = guidance(Some(software), None, lang);
                assert!(told.ask.is_some_and(|l| l.contains(software.name)));
            }
        }
        assert_eq!(guidance(None, None, Lang::Fr), Guidance::default());
    }

    #[test]
    fn a_wall_is_not_answered_by_the_settings_of_the_software() {
        let wall = Some(State::Nothing(Code::BotProtection));
        for software in [None, by_id("koha")] {
            let told = guidance(software, wall, Lang::En);
            assert!(told.open.is_empty() && told.export.is_empty());
            assert!(told.ask.unwrap().contains("let this address through"));
        }
    }
}
