# Votre logiciel, pas à pas

*[In English](../en/guide/software.md)*

Ce que l'assistant de Silene vous dira de faire, logiciel par logiciel. Les étapes reprennent les mots de ses propres écrans, vérifiés dans sa documentation ; un logiciel mis à jour peut les avoir changés. Votre logiciel n'est pas là ? Un export en tableau Excel ou CSV convient presque toujours.

**« Le dossier que Silene surveille »** : à la question « Où est votre catalogue ? », choisissez **Un dossier de cet ordinateur** au lieu d'**Un fichier**. Silene reprend alors tout seul ce que vous y déposez. Quand Silene est sur un serveur, le choix s'appelle **Un dossier du serveur** : Silene n'y propose que les dossiers que la personne qui s'occupe du serveur lui a permis de lire, et écrit le message à lui envoyer s'il n'y en a pas encore.

## Bibliothèques

### Koha

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Ouvrez Plus > Administration > Préférences système, onglet « Services Web ».
2. Mettez la préférence « OAI-PMH » sur « Activer ».
3. Laissez « OAI-PMH:ConfFile » vide : Koha propose alors lui-même le format marcxml, que Silene lit.
4. Enregistrez, puis redonnez à Silene l'adresse du catalogue public.

[Documentation officielle](https://koha-community.org/manual/25.11/en/html/webservicespreferences.html)

Pour exporter un fichier :

1. Ouvrez Plus > Catalogage, puis l'export des données du catalogue, onglet des notices bibliographiques.
2. Désélectionnez les sites si vous voulez aussi les notices sans exemplaire.
3. Choisissez le format MARCXML, exportez, et déposez le fichier dans le dossier que Silene surveille.

[Documentation officielle](https://koha-community.org/manual/25.11/en/html/cataloging.html)

### PMB

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Ouvrez Administration > Connecteurs > « Sets pour les connecteurs sortants » et choisissez « Ajouter un set », de type « Recherche multi-critères de notices ».
2. Dans Catalogue, faites une recherche « Multi-critères » sur le statut de notice, avec les seuls statuts visibles à l'OPAC.
3. Sur le résultat, choisissez « Associer à un set pour connecteur externe », puis votre set.
4. Ouvrez Administration > Connecteurs > « Connecteurs sortants » et, pour le connecteur OAI, « Ajouter une source » qui contient ce set, sans les exemplaires.
5. Donnez à Silene l'adresse de cette source : celle de PMB, suivie de ws/connector_out.php?source_id= et du numéro de la source.

[Documentation officielle](https://forge.sigb.net/projects/pmb/files)

### Syracuse

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez l'ouverture du serveur OAI-PMH ou SRU du catalogue public, ou un export MARC régulier sans les données des lecteurs.

### Decalog

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez l'ouverture du serveur OAI-PMH ou SRU du catalogue public, ou un export MARC régulier sans les données des lecteurs.

### Orphée

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez l'ouverture du serveur OAI-PMH ou SRU du catalogue public, ou un export MARC régulier sans les données des lecteurs.

### Primo / Alma

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Dans Alma, ouvrez Configuration > General > External Systems > Integration Profiles, puis « Add Integration Profile ».
2. Choisissez le type « OAI Repository Definition », puis « Active », et enregistrez. Un seul profil de ce type est possible : modifiez celui qui existe.
3. Créez ensuite un profil de publication OAI pour les seules notices visibles du public.
4. Donnez à Silene l'adresse affichée dans « Repository Base URL ».

[Documentation officielle](https://knowledge.ag-software.clarivate.com/alma/en-us/Product_Documentation/Integrations_with_External_Systems/Setting_Up_OAI_Integration.html)

### Aspen Discovery

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Aspen montre le catalogue d'un autre logiciel (Koha, Polaris, Sierra…). Donnez à Silene l'adresse OAI-PMH de celui-là.

### WinBIAP

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez l'ouverture du serveur OAI-PMH ou SRU du catalogue public, ou un export MARC régulier sans les données des lecteurs.

## Archives

### AtoM

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Connecté comme administrateur, ouvrez Administration > Extensions.
2. Cochez « arOaiPlugin », puis « Sauvegarder ».
3. Dans les paramètres, page « Entrepôt OAI », laissez « no » à la question sur la clé d'API.
4. Si rien ne change, l'informatique doit redémarrer le serveur web et vider le cache d'AtoM.

[Documentation officielle](https://www.accesstomemory.org/en/docs/2.10/user-manual/import-export/oai-pmh/)

Pour exporter un fichier :

1. Ajoutez au presse-papier les fonds à diffuser, puis ouvrez Presse-papier > « Aller au presse-papier ».
2. Choisissez « Exporter », le format XML et « Inclure les descendants ».
3. Ne cochez pas « Inclure les ébauches d'enregistrements ».
4. Quand le fichier est prêt, décompressez-le dans le dossier que Silene surveille.

[Documentation officielle](https://www.accesstomemory.org/en/docs/2.10/user-manual/import-export/export-xml/)

### ArchivesSpace

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Dans l'interface du personnel, menu système, ouvrez « Gérer les paramètres OAI-PMH ».
2. Dans les paramètres OAI de votre service d'archives, vérifiez que « Récolte de l'OAI désactivée ? » n'est pas coché.
3. Demandez à l'informatique d'ouvrir ce service sur le site public : il répond au port 8082 du serveur, à l'adresse /oai. Les notices non publiées n'y sont pas.

[Documentation officielle](https://docs.archivesspace.org/architecture/oai-pmh/)

Pour exporter un fichier :

1. Ouvrez une ressource, puis Exporter > « Télécharger EAD », sans « Inclure non publié ».
2. Déposez le fichier de chaque ressource dans le dossier que Silene surveille.

[Documentation officielle](https://github.com/archivesspace/archivesspace/blob/v4.1.1/frontend/config/locales/en.yml)

### Ligeo

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez l'ouverture du serveur OAI-PMH du portail, ou un export EAD des instruments de recherche publiés.

### Mnesys

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez l'ouverture du serveur OAI-PMH du portail, ou un export EAD des instruments de recherche publiés.

### Arkothèque

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez l'ouverture du serveur OAI-PMH du portail, ou un export EAD des instruments de recherche publiés.

## Musées

### CollectionSpace

Silene le lit directement, à l'adresse de votre catalogue public.

Donnez l'adresse de la passerelle publique de CollectionSpace (…/gateway/nom).

### museum-digital

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Il n'y a rien à activer : donnez à Silene l'adresse de votre portail museum-digital suivie de /oai. Seuls les objets publiés y sont.

[Documentation officielle](https://blog.museum-digital.org/2025/11/24/making-interoperability-easy/)

### MuseumPlus

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez un export LIDO des fiches publiées, déposé régulièrement dans un dossier que Silene surveille, ou un accès OAI-PMH en LIDO.

### TMS / eMuseum

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Dans eMuseum, l'administrateur peut activer la sortie JSON des œuvres publiées. Sinon, demandez un export LIDO depuis TMS.

### EMu (Axiell)

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

EMu ouvre un serveur OAI-PMH avec ses services web IMu : demandez son installation à Axiell ou à votre service informatique, puis donnez son adresse à Silene.

### Micromusée

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Dans votre logiciel, faites un export complet vers Joconde, puis donnez à Silene le dossier obtenu, images comprises. Pour une mise à jour sans rien faire, demandez à l'éditeur un accès OAI-PMH, en LIDO si possible.

### Webmuseo

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Dans votre logiciel, faites un export complet vers Joconde, puis donnez à Silene le dossier obtenu, images comprises. Pour une mise à jour sans rien faire, demandez à l'éditeur un accès OAI-PMH, en LIDO si possible.

### Flora musées

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Flora sait ouvrir un serveur OAI-PMH : demandez à l'éditeur de l'activer. En attendant, faites un export complet vers Joconde et donnez à Silene le dossier obtenu, images comprises.

### S-Museum (SKINsoft)

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Dans votre logiciel, faites un export complet vers Joconde, puis donnez à Silene le dossier obtenu, images comprises. Pour une mise à jour sans rien faire, demandez à l'éditeur un accès OAI-PMH, en LIDO si possible.

### Actimuseo

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Dans votre logiciel, faites un export complet vers Joconde, puis donnez à Silene le dossier obtenu, images comprises. Pour une mise à jour sans rien faire, demandez à l'éditeur un accès OAI-PMH, en LIDO si possible.

### Supremia (AIDEL)

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Dans votre logiciel, faites un export complet vers Joconde, puis donnez à Silene le dossier obtenu, images comprises. Pour une mise à jour sans rien faire, demandez à l'éditeur un accès OAI-PMH, en LIDO si possible.

### Modus Museum (AVENVEO)

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Dans votre logiciel, faites un export complet vers Joconde, puis donnez à Silene le dossier obtenu, images comprises. Pour une mise à jour sans rien faire, demandez à l'éditeur un accès OAI-PMH, en LIDO si possible.

### Navigart

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez un export LIDO des fiches publiées, déposé régulièrement dans un dossier que Silene surveille, ou un accès OAI-PMH en LIDO.

### GColl (Videomuseum)

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez un export LIDO des fiches publiées, déposé régulièrement dans un dossier que Silene surveille, ou un accès OAI-PMH en LIDO.

### Armadillo muse

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez un export LIDO des fiches publiées, déposé régulièrement dans un dossier que Silene surveille, ou un accès OAI-PMH en LIDO.

## Photothèques

### Piwigo

Silene le lit directement, à l'adresse de votre catalogue public.

Rendez publics les albums à montrer : Silene lit ce que voit un visiteur sans compte.

### ResourceSpace

Silene le lit directement, avec un compte ou une clé que vous créez pour lui.

Pour que Silene puisse le lire :

1. Dans la gestion des utilisateurs, créez un utilisateur dans un groupe qui ne voit que les ressources à diffuser et ne peut rien modifier.
2. Ouvrez la fiche de cet utilisateur et copiez sa « Clé API privée ».
3. Donnez à Silene le nom de l'utilisateur et cette clé.

[Documentation officielle](https://www.resourcespace.com/knowledge-base/api/)

Pour exporter un fichier :

1. Affichez les ressources à diffuser, par une recherche ou une collection.
2. Dans le menu des actions, choisissez « Export CSV - métadonnées ».
3. Déposez le fichier dans le dossier que Silene surveille : il vous demandera ce que veut dire chaque colonne.

[Documentation officielle](https://www.resourcespace.com/knowledge-base/user/csv-export)

### Phraseanet

Silene le lit directement, avec un compte ou une clé que vous créez pour lui.

Dans Phraseanet, créez un utilisateur limité aux collections à diffuser, puis une application d'API à son nom, et donnez son jeton à Silene.

### Ajaris

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez à l'éditeur un accès en lecture aux notices publiques (OAI-PMH de préférence). En attendant, un export dans un dossier que Silene surveille suffit.

### Keepeek

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez à l'éditeur un accès en lecture aux notices publiques (OAI-PMH de préférence). En attendant, un export dans un dossier que Silene surveille suffit.

## Tous les métiers

### CollectiveAccess

Silene le lit directement, avec un compte ou une clé que vous créez pour lui.

Pour que Silene puisse le lire :

1. Dans Providence, ouvrez Gérer > Contrôle d'accès > Rôles, puis « Nouveau rôle ».
2. Ne donnez à ce rôle que « Use GraphQL services » et la recherche des objets et des collections, sans aucun droit de modifier.
3. Dans Gérer > Contrôle d'accès > Utilisateurs, créez un « Nouvel utilisateur » qui n'a que ce rôle.
4. Donnez à Silene l'adresse de Providence, le nom et le mot de passe de cet utilisateur.

[Documentation officielle](https://github.com/collectiveaccess/providence/blob/2.0.9/app/conf/user_actions.conf)

### Omeka S

Silene le lit directement, à l'adresse de votre catalogue public.

Faites ouvrir l'adresse /api du site, que certains hébergeurs bloquent.

### Omeka Classic

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Avec un compte « Super », ouvrez Paramètres, en haut du tableau de bord, puis l'onglet « API ».
2. Cochez « Activer l'API », puis « Sauvegarder les changements ».

[Documentation officielle](https://omeka.org/classic/docs/Admin/Settings/API_Settings/)

### DSpace

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Demandez à l'informatique de vérifier, dans config/modules/oai.cfg, la ligne « oai.enabled = true ».
2. Après un changement, Tomcat doit être redémarré.
3. Donnez à Silene l'adresse du serveur de DSpace, suivie de /oai/request.

[Documentation officielle](https://github.com/DSpace/DSpace/blob/dspace-9.1/dspace/config/modules/oai.cfg)

Pour exporter un fichier :

1. Connecté comme administrateur, ouvrez Exporter > Métadonnées et choisissez la communauté ou la collection à diffuser.
2. Dans « Processus », téléchargez le fichier CSV produit et déposez-le dans le dossier que Silene surveille.

[Documentation officielle](https://github.com/DSpace/dspace-angular/blob/dspace-9.1/src/assets/i18n/en.json5)

### Axiell Collections / Adlib

Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.

Demandez à Axiell l'adresse du serveur OAI-PMH (oai.ashx) ou de l'API publique (wwwopac.ashx) de votre catalogue.

Pour exporter un fichier :

1. Dans Axiell Collections, cochez les notices publiables dans la liste des résultats (« Result set View »).
2. Dans la barre de cette vue, choisissez « Export », laissez « Marked », et prenez « Csv » dans la liste « Format ».
3. Ajoutez les seuls champs à montrer au public avec « Add », puis « OK ».
4. Déposez le fichier dans le dossier que Silene surveille : il vous demandera ce que veut dire chaque colonne.

[Documentation officielle](https://help.collections.axiell.com/en/Topics/Export.htm)

### CONTENTdm

Silene le lit directement, à l'adresse de votre catalogue public.

Pour que Silene puisse le lire :

1. Dans CONTENTdm Administration, ouvrez l'onglet « Server », puis « Harvesting ».
2. Sur la ligne « OAI », choisissez « edit », puis « Yes » dans la liste, et enregistrez.
3. Laissez « Collections » vide : toutes les collections publiées et sans restriction sont alors proposées.
4. Donnez à Silene l'adresse du site suivie de /oai/oai.php.

[Documentation officielle](https://help.oclc.org/Metadata_Services/CONTENTdm/CONTENTdm_Administration/Server_Administration/020Harvesting)

### Elasticsearch

Silene le lit directement, à l'adresse de votre catalogue public.

Donnez à Silene une adresse qu'il peut joindre et, si le moteur est protégé, une clé limitée à la lecture de l'index du catalogue.

### OpenSearch

Silene le lit directement, à l'adresse de votre catalogue public.

Donnez à Silene une adresse qu'il peut joindre et, si le moteur est protégé, une clé limitée à la lecture de l'index du catalogue.

### Solr

Silene le lit directement, à l'adresse de votre catalogue public.

Donnez à Silene une adresse qu'il peut joindre et, si le moteur est protégé, une clé limitée à la lecture de l'index du catalogue.
