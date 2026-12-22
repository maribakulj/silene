# Logiciels certifiés

**Certifié** veut dire : installé par un programme sur les machines de GitHub, dans la version nommée ici, rempli, puis lu par Silene depuis la seule adresse qu'une personne taperait. Rien n'est dit des autres versions.

Passage de référence, le 22 décembre 2026 : [51103329329](https://github.com/maribakulj/silene-r/actions/runs/51103329329), sur le commit `2a21bc6`. Tous les logiciels du tableau y ont réussi, sur tous les points ci-dessous, sauf CollectionSpace, dont la construction avait échoué. Il a réussi le même jour au passage [51114382967](https://github.com/maribakulj/silene-r/actions/runs/51114382967), sur le commit `98ee140`. Ce second passage a aussi essayé les ensembles cachés : une fiche publique rangée dans un ensemble privé est publiée, et le nom de l'ensemble ne sort pas. C'est vérifié pour Omeka S, Omeka Classic, Piwigo et DSpace.

| Logiciel | Versions | Ce que Silene lit | Ce qui était caché, et l'est resté | Une fiche cachée ou supprimée disparaît | Champs comparés |
|---|---|---|---|---|---|
| Koha | 25.11.11 | OAI-PMH, MARC | une notice supprimée de l'affichage public | à la lecture suivante | auteur, date, droits |
| PMB | 8.1.1.8 | OAI-PMH, format propre à PMB | une notice dont le statut n'est pas public ; la source OAI de PMB ne la donne pas | à la lecture suivante | auteur, date |
| AtoM | 2.10.2 | OAI-PMH, Dublin Core | un brouillon, une description interdite aux visiteurs | en 24 h | les quatre |
| ArchivesSpace | 4.1.1 | OAI-PMH, EAD | un instrument de recherche, une partie et une note non publiés | à la lecture suivante | les quatre |
| CollectiveAccess | 2.0.9, 2.0.12 | son interface, avec un compte | une fiche privée, une fiche privée liée à une fiche publique | à la lecture suivante | les quatre |
| DSpace | 8.2, 9.2 | son interface publique | un document retiré | en 24 h | les quatre |
| CollectionSpace | 9.0.1 | la passerelle de son catalogue public | un objet non publié | en 24 h | les quatre |
| Omeka S | 4.1.1, 4.2.1 | son interface publique | un contenu, une collection et une valeur privés | en 24 h | les quatre |
| Omeka Classic | 3.2 | son interface publique, activée | un contenu non public | en 24 h | les quatre |
| Piwigo | 16.2.0 | son interface publique | une photo d'un album privé | à la lecture suivante | auteur, date |
| ResourceSpace | 10.6 | son interface, avec un compte et une clé | une ressource confidentielle, une autre en attente de relecture | à la lecture suivante | date |
| Phraseanet | 4.2.5 | son interface, avec un jeton | une photographie d'une collection fermée à cet utilisateur | à la lecture suivante | les quatre |
| Elasticsearch | 7.17.29, 8.15.3 | l'index, copié ou interrogé à chaque visite | les lignes que la colonne de visibilité cache | à la lecture suivante, si l'index est copié | les quatre |
| OpenSearch | 1.3.20, 2.19.8 | idem | idem | idem | les quatre |
| Solr | 9.11.0, 10.1.0 | idem | idem | idem | les quatre |

## Ce que l'essai prouve

1. Depuis l'adresse, Silene nomme le logiciel et trouve son interface, ou dit quel compte il faut.
2. Il lit les trois fiches publiques et les publie, ni plus ni moins.
3. La fiche cachée ne laisse aucune trace dans les fichiers de Silene : son titre y est cherché octet par octet.
4. Une seconde lecture retrouve les trois mêmes fiches.
5. Dans chacune, il retrouve l'auteur, la date, le numéro d'inventaire ou la cote, et les droits, chacun à sa place : ce sont « les quatre » du tableau. L'auteur de la fiche cachée n'est pas dans la base.
6. Une fiche est ensuite modifiée, une autre cachée, la troisième supprimée, dans le logiciel et par ses propres moyens. La lecture ordinaire suivante montre la modification. Les deux autres disparaissent dans le délai du tableau : ni la recherche, ni l'adresse de la fiche, ni les suggestions ne les connaissent plus, et leurs titres ne sont plus dans les fichiers de sa base. Les sauvegardes faites avant ne sont pas concernées.
7. Pendant tout l'essai, un enregistreur placé entre Silene et le logiciel garde chaque requête. Aucune ne peut écrire : ce sont des lectures, ou, pour les moteurs de recherche et CollectiveAccess, les seules adresses de recherche et de connexion.

« En 24 h » : le logiciel dit ce qui a changé, pas ce qui a disparu. Silene l'apprend en relisant tout, ce qu'il fait de lui-même au plus tard 24 heures après la dernière fois. L'essai avance l'horloge pour le vérifier. Ce délai suppose que le logiciel réponde, et une lecture toutes les six heures, réglage de départ. Pour ne pas attendre, on clique sur **Tout relire**, dans **Lecture et accès**.

PMB ne redonne pas toujours une fiche dès qu'elle change : son entrepôt OAI sert une copie, pendant la « durée du cache » de ses réglages, un jour si elle n'est pas remplie. Silene redemande donc à chaque lecture les changements du dernier jour. Une modification peut y mettre un jour et une lecture ; une fiche cachée part quand PMB refait le contenu de l'entrepôt.

AtoM fait l'adresse d'une description de son premier titre, et ne la change plus. Un titre corrigé se lit donc encore dans l'adresse que Silene donne vers AtoM.

Pour les moteurs de recherche, s'y ajoute l'interrogation directe de 240 fiches construites : totaux, filtres, tris, pages et adresse de chaque fiche, comparés à un calcul fait à part ([ADR 0002](adr/0002-recherche-directe.md)).

## Ce qu'il ne prouve pas

- Trois fiches simples ne sont pas un catalogue : ni le volume, ni la richesse des champs, ni les réglages propres à une institution ne sont essayés ainsi. Seuls le titre et les champs du tableau sont comparés.
- Les champs qui manquent au tableau ne sont pas comparés : Piwigo n'a de place ni pour un numéro ni pour les droits, et une ResourceSpace neuve n'a que la date. Dans Koha et PMB, la cote est sur l'exemplaire, que Silene ne lit pas par OAI-PMH.
- CollectionSpace est essayé construit depuis ses sources, avec Elasticsearch 7.17.29, et dans le seul profil « core ».
- Pour CollectiveAccess, les droits sont la ligne de crédit. Les personnes ne sont publiées que si leur lien avec l'objet est celui d'un auteur, d'un contributeur, d'un éditeur ou d'un imprimeur, sous les codes usuels. Tout autre lien est retenu, et Silene demande ce que veut dire le mot de l'institution : l'essai le fait avec « peintre ».
- Les images ne sont pas essayées ici.
- Pour ResourceSpace, Phraseanet, PMB et les moteurs de recherche, le logiciel ne dit pas à Silene que ses fiches sont publiques : la personne le confirme, et l'essai le fait à sa place.

## Pas encore certifiés

- **museum-digital** : aucun essai sur un logiciel installé. Sa lecture est vérifiée sur des réponses enregistrées ou construites.

## SRU

SRU est un protocole, pas un logiciel : Silene n'y reconnaît aucun nom, et rien n'est dit « certifié ». Le même essai est fait sur un vrai serveur, Zebra 2.2.7 dans la version d'Ubuntu 24.04, avec des notices MARC 21 et une notice cachée dans une autre base du même serveur. Il a réussi dans le même passage. SRU ne dit pas ce qui a changé : chaque lecture est complète.

## Tenir cette liste

Les essais sont dans `.github/workflows/qualification.yml` et `tools/qualification/`. Ils repassent chaque lundi et à chaque changement de la lecture des sources. L'assistant montre les versions de `CERTIFIED`, dans `crates/silene-sources/src/software.rs`. Un test vérifie que chacune figure dans ce tableau et parmi les essais. Une version n'y entre qu'après un passage vert.

Les archives des fournisseurs sont gardées d'un passage à l'autre : un site en panne ne cache pas un résultat. Chacune doit avoir l'empreinte inscrite dans `tools/qualification/archives.sha256`, gardée ou téléchargée. Koha, AtoM, DSpace et ResourceSpace viennent de leurs dépôts, qui doivent répondre.
